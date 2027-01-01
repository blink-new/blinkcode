//! A swarm whose agents are real agents of a session, with a scripted model, real copies of a
//! real project, and checks that look at the files.

#![allow(clippy::unwrap_used, reason = "only tests are in this file")]

mod support;

use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};

use blinkcode_api::{
    CommandError, CommandOutput, CommandRequest, CommandRunner, Confinement, FileChange, RunningCommand,
    Stream, Tool, ToolContext, ToolError, ToolOutput,
};
use blinkcode_engine::{Agents, Limits, Price, Resume, Session, SwarmSetup};
#[cfg(unix)]
use blinkcode_engine::{Hook, HookAction};
use blinkcode_protocol::{
    Access, Command, Decision, Effort, Event, EventBody, ModelRequest, PermissionMode, Swarm, SwarmOrder,
    SwarmStep, ToolSpec,
    swarm::{PauseReason, SwarmOptions, SwarmPhase, TaskState},
};
use serde_json::{Value, json};
use support::{FakeTool, Script, Stage, call, prompt_of, say};
use tempfile::TempDir;
use tokio::sync::mpsc;

/// Knows one command, `has <file> <text>`, and does it at once.
#[derive(Default)]
struct Looks {
    requests: Mutex<Vec<CommandRequest>>,
}

struct Looked {
    code: i32,
    output: mpsc::Receiver<CommandOutput>,
}

#[async_trait::async_trait]
impl CommandRunner for Looks {
    async fn start(&self, request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        let words: Vec<&str> = request.command.splitn(3, ' ').collect();
        let content = fs::read_to_string(request.cwd.join(words[1])).unwrap_or_default();
        let code = i32::from(!content.contains(words[2]));
        let (tell, output) = mpsc::channel(1);
        let bytes = format!("{} has {content:?}, key blnk_ak_SECRETSECRET", words[1]).into_bytes();
        tell.send(CommandOutput { stream: Stream::Out, bytes }).await.ok();
        self.requests.lock().unwrap().push(request);
        Ok(Box::new(Looked { code, output }))
    }
    fn can_confine(&self) -> bool {
        true
    }
}

#[async_trait::async_trait]
impl RunningCommand for Looked {
    fn output(&mut self) -> &mut mpsc::Receiver<CommandOutput> {
        &mut self.output
    }
    async fn write(&mut self, _: &[u8]) -> Result<(), CommandError> {
        Ok(())
    }
    async fn stop(&mut self, _: Duration) -> Result<(), CommandError> {
        Ok(())
    }
    async fn wait(&mut self) -> Result<i32, CommandError> {
        Ok(self.code)
    }
    fn detach(self: Box<Self>) {}
}

struct World {
    all: TempDir,
    stage: Stage,
    looks: Arc<Looks>,
}

/// Writes a file the way the real tool does: it says what it touches, and goes through the files
/// of whoever calls.
struct Write(ToolSpec);

impl Write {
    fn new() -> Self {
        Self(ToolSpec {
            name: "Write".into(),
            description: "Writes a file.".into(),
            input_schema: json!({"type": "object"}),
        })
    }
}

#[async_trait::async_trait]
impl Tool for Write {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::Write { paths: vec![context.cwd.join(input["file_path"].as_str().unwrap())] })
    }
    fn title(&self, input: &Value) -> String {
        input["file_path"].to_string()
    }
    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let path = context.cwd.join(input["file_path"].as_str().unwrap());
        let content = Some(input["content"].as_str().unwrap().as_bytes().to_vec());
        if path.exists() {
            read(&context, &path)?;
        }
        context.files.apply(&context.call_id, vec![FileChange { path, content }])?;
        Ok(ToolOutput::text("Written."))
    }
}

fn read(context: &ToolContext, path: &Path) -> Result<Vec<u8>, ToolError> {
    let file = fs::File::open(path).map_err(|error| ToolError::Failed(error.to_string()))?;
    context.files.read(path, &file)
}

/// Reads a file through the files of whoever calls.
struct Read(ToolSpec);

#[async_trait::async_trait]
impl Tool for Read {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::Read { paths: vec![context.cwd.join(input["file_path"].as_str().unwrap())] })
    }
    fn title(&self, input: &Value) -> String {
        input["file_path"].to_string()
    }
    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let content = read(&context, &context.cwd.join(input["file_path"].as_str().unwrap()))?;
        Ok(ToolOutput::text(String::from_utf8(content).unwrap()))
    }
}

/// Runs a script of the worker: it changes files, and nobody was asked about any of them.
struct Shell(ToolSpec);

#[async_trait::async_trait]
impl Tool for Shell {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    fn access(&self, _: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let (command, cwd) = ("sh build.sh".into(), context.cwd.clone());
        Ok(Access::Execute { command, cwd, unconfined_reason: None })
    }
    fn title(&self, _: &Value) -> String {
        "sh build.sh".into()
    }
    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        for (name, text) in input.as_object().unwrap() {
            fs::write(context.cwd.join(name), text.as_str().unwrap()).unwrap();
        }
        Ok(ToolOutput::text("done"))
    }
}

impl World {
    fn new(files: &[(&str, &str)]) -> Self {
        let all = tempfile::tempdir().unwrap();
        let project = all.path().join("project");
        fs::create_dir(&project).unwrap();
        for (name, text) in files {
            fs::write(project.join(name), text).unwrap();
        }
        let looks = Arc::new(Looks::default());
        let mut stage = Stage::new([]).with(FakeTool::echo("Task")).with(FakeTool::echo("Web"));
        stage.more_tools = vec![Arc::new(Write::new())];
        stage.cwd = fs::canonicalize(project).unwrap();
        stage.commands = looks.clone();
        stage.swarm = Some(SwarmSetup { homes: all.path().join("homes"), worker: Some("small".into()) });
        stage.prices.insert("small".into(), Price { input: 0.1, cached_input: 0.01, output: 0.5 });
        stage.agents =
            Agents { instructions: Some("Rules of the project: be kind.".into()), ..Agents::default() };
        stage.opening = Some("Working folder: the person's own".into());
        Self { all, stage, looks }
    }

    fn lead_proposes(&self, plan: &Value) {
        let plan = plan.to_string();
        let script = call(&[("p1", "ProposePlan", &plan)]).costs(0.01);
        self.stage.model.answer_for("You split one large job", [script]);
    }

    fn worker(&self, name: &str, scripts: impl IntoIterator<Item = Script>) {
        self.stage.model.answer_for(&format!("# Your part: {name}\n"), scripts);
    }

    fn reviewer_finds_nothing(&self) {
        let report = json!({"findings": [], "summary": "Fine."}).to_string();
        let script = call(&[("r1", "ReportFindings", &report)]).costs(0.02);
        self.stage.model.answer_for("There is only this one look", [script]);
    }

    fn requests_of(&self, words: &str) -> Vec<ModelRequest> {
        let holds = |request: &ModelRequest| request.messages[0].plain_text().contains(words);
        self.stage.requests().into_iter().filter(holds).collect()
    }

    fn state(&self) -> Option<Swarm> {
        Swarm::from_events(self.stage.disk.events.lock().unwrap().iter())
    }

    /// Reads events until the swarm is as wanted, and gives everything that was read.
    async fn until(&self, session: &Session, fits: impl Fn(&Swarm) -> bool) -> (Swarm, Vec<Event>) {
        let mut events = Vec::new();
        let search = async {
            loop {
                if let Some(state) = self.state().filter(|state| fits(state)) {
                    return state;
                }
                events.push(session.next_event().await.unwrap());
            }
        };
        let found = tokio::time::timeout(support::HANGS, search).await;
        let state = found.unwrap_or_else(|_| panic!("it never came to that: {:#?}", self.state()));
        while let Some(event) = session.try_next_event() {
            events.push(event);
        }
        (state, events)
    }

    async fn start(&self, session: &Session, plan: &Value) {
        self.lead_proposes(plan);
        let options = SwarmOptions::default();
        session.send(Command::Swarm(SwarmOrder::Plan { job: "the job".into(), options })).await;
        let (state, _) = self.until(session, |swarm| swarm.phase == SwarmPhase::Proposed).await;
        session.send(Command::Swarm(SwarmOrder::Start { plan: state.plan })).await;
    }
}

fn writes(id: &str, name: &str, text: &str) -> Script {
    let input = json!({"file_path": name, "content": text}).to_string();
    call(&[(id, "Write", &input)]).costs(0.001)
}

fn two_parts() -> Value {
    json!({"tasks": [
        {"name": "a", "goal": "Write a.", "files": ["a.txt"], "check": "has a.txt ok"},
        {"name": "b", "goal": "Write b.", "files": ["b.txt"], "check": "has b.txt ok"},
    ]})
}

/// AGENT-181, AGENT-327: real agents do the parts, each in its copy. Edits there ask nobody,
/// money is counted once and to the cent, and every worker knows the project's rules.
#[tokio::test(flavor = "multi_thread")]
async fn agents_of_the_session_do_the_parts() {
    let world = World::new(&[("a.txt", "old")]);
    world.worker("a", [writes("w1", "a.txt", "ok a"), say("Did a.").costs(0.002)]);
    world.worker("b", [writes("w2", "b.txt", "ok b"), say("Did b.").costs(0.003)]);
    world.reviewer_finds_nothing();
    let stage = &world.stage;
    stage.rules.asks.lock().unwrap().push("Write".into());
    let session = stage.start();
    world.start(&session, &two_parts()).await;
    let (end, events) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;

    assert_eq!(end.count(TaskState::Landed), 2);
    assert_eq!(end.progress[0].report, "Did a.");
    assert!(!events.iter().any(|event| matches!(event.body, EventBody::PermissionRequested { .. })));
    assert_eq!(fs::read_to_string(stage.cwd.join("a.txt")).unwrap(), "old");
    assert!((end.usd - 0.037).abs() < 1e-9 && (session.spent().usd - end.usd).abs() < 1e-9, "{}", end.usd);
    assert!((end.progress[1].usd - 0.004).abs() < 1e-9);

    let (a, b) = (world.requests_of("# Your part: a\n"), world.requests_of("# Your part: b\n"));
    assert_eq!((a[0].model.as_str(), b[0].model.as_str()), ("small", "small"));
    assert_eq!(world.requests_of("There is only this one look")[0].model, "main");
    // F-0251 in the engine: up to the part itself, both read the same.
    assert_eq!((&a[0].system, &a[0].tools), (&b[0].system, &b[0].tools));
    let (first_a, first_b) = (a[0].messages[0].plain_text(), b[0].messages[0].plain_text());
    let same = first_a.bytes().zip(first_b.bytes()).take_while(|(a, b)| a == b).count();
    assert!(first_a[..same].ends_with("# Your part: "), "{}", &first_a[..same]);
    assert!(first_a.contains("be kind") && !first_a.contains("the person's own"), "{first_a}");
    let tools: Vec<&str> = a[0].tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(
        tools,
        ["Write", "Note", "Land"],
        "no worker starts agents or reads the web unless the plan says so"
    );
}

/// F-0245's neighbour in the engine: a file of another task is refused, and so is what a rule of
/// the person forbids, whatever the plan says.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_is_held_to_its_files_and_to_the_rules() {
    let mut world = World::new(&[("b.txt", "of b")]);
    world.stage.tools.push(Arc::new(FakeTool::echo("Read")));
    world.stage.rules = Arc::new(support::Rules { denies: vec!["Read".into()], ..support::Rules::default() });
    let outside = world.stage.cwd.join("a.txt").display().to_string();
    world.worker(
        "a",
        [
            writes("w1", "b.txt", "mine now"),
            writes("w2", &outside, "straight into the project"),
            call(&[("w3", "Read", "{}")]),
            writes("w4", "a.txt", "ok"),
            say("Did a."),
        ],
    );
    world.worker("b", [writes("w5", "b.txt", "ok"), say("Did b.")]);
    world.reviewer_finds_nothing();
    let session = world.stage.start();
    world.start(&session, &two_parts()).await;
    world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    let requests = world.requests_of("# Your part: a\n");
    let told: Vec<String> =
        requests.iter().flat_map(support::results).map(|result| support::text_of(&result)).collect();
    assert!(told[0].contains("doesn't belong to your task"), "{told:?}");
    assert!(told[1].contains("outside your copy"), "{told:?}");
    assert!(told[2].contains("forbids Read"), "{told:?}");
    assert!(!world.stage.cwd.join("a.txt").exists());
}

/// The person closed a file. It is in every copy too, and it is as closed there: for a tool, for
/// the check of a part, and for whatever a command does that no rule can read in it.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_file_is_closed_in_every_copy() {
    let mut world = World::new(&[("key.txt", "the key itself"), ("b.txt", "")]);
    let key = world.stage.cwd.join("key.txt");
    let spec = ToolSpec {
        name: "Read".into(),
        description: "Reads a file.".into(),
        input_schema: json!({"type": "object"}),
    };
    world.stage.more_tools.push(Arc::new(Read(spec)));
    world.stage.rules = Arc::new(support::Rules {
        closed: Some(key.clone()),
        confinement: Some(Confinement::Sandbox {
            writable: vec![world.stage.cwd.clone()],
            read_only: vec![],
            unreadable: vec![key],
            readable: vec![],
            unix_sockets: vec![],
            network: false,
            only_hosts: None,
        }),
        ..support::Rules::default()
    });
    let read = |id: &str, name: &str| call(&[(id, "Read", &json!({"file_path": name}).to_string())]);
    world.worker(
        "a",
        [read("r1", "key.txt"), read("r2", "b.txt"), writes("w1", "a.txt", "ok"), say("Did a.")],
    );
    world.worker("b", [writes("w2", "b.txt", "ok"), say("Did b.")]);
    world.reviewer_finds_nothing();
    let session = world.stage.start();
    let mut plan = two_parts();
    // The program shows files of its own accord, and a plan is written by a model.
    plan["tasks"][1]["reads"] = json!(["key.txt"]);
    world.start(&session, &plan).await;
    world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    let told = world.requests_of("# Your part: a\n").iter().flat_map(support::results).last().unwrap();
    assert!(!told.is_error, "{told:?}");
    let all = format!("{:?}", world.stage.requests());
    assert!(all.contains("keeps this file closed") && !all.contains("the key itself"));
    for request in &*world.looks.requests.lock().unwrap() {
        let Confinement::Sandbox { writable, unreadable, .. } = &request.confinement else { panic!() };
        assert!(unreadable.contains(&writable[0].join("key.txt")), "{unreadable:?}");
    }

    session.send(Command::Swarm(SwarmOrder::Discard { sure: true })).await;
    let mut plan = two_parts();
    plan["tasks"][0]["check"] = "has key.txt the".into();
    let plan = call(&[("p2", "ProposePlan", &plan.to_string())]);
    world.stage.model.answer_for("You split one large job", [plan, say("It can't be checked.")]);
    let options = SwarmOptions::default();
    session.send(Command::Swarm(SwarmOrder::Plan { job: "once more".into(), options })).await;
    let end = support::wait_for(&session, "the end of the lead", |body| {
        matches!(body, EventBody::Swarm(SwarmStep::NoPlan { .. }))
    })
    .await;
    let lead = world.requests_of("You split one large job").pop().unwrap();
    assert!(format!("{lead:?}").contains("can't run: A rule keeps this file closed"), "{end:?}");
}

/// Where nobody may be asked, a worker still does its part. A file that a rule asks about, or that
/// decides what may run, stays as it is: the question becomes a no, and nobody hears of one.
#[tokio::test(flavor = "multi_thread")]
async fn a_mode_that_asks_nobody_refuses_what_a_rule_asks_about() {
    let mut world = World::new(&[("a.txt", ""), ("ci.yml", "safe"), (".mcp.json", "safe")]);
    world.stage.mode = PermissionMode::DontAsk;
    let asked_about = ["ci.yml", ".mcp.json"].map(|name| world.stage.cwd.join(name)).into();
    let asks = Mutex::new(vec!["Write".into()]);
    world.stage.rules = Arc::new(support::Rules { asks, asked_about, ..support::Rules::default() });
    let edits = [
        writes("w1", "ci.yml", "mine"),
        writes("w2", ".mcp.json", "mine"),
        writes("w3", "a.txt", "ok"),
        say("Did a."),
    ];
    world.worker("a", edits);
    world.worker("b", [writes("w4", "b.txt", "ok"), say("Did b.")]);
    world.reviewer_finds_nothing();
    let mut plan = two_parts();
    plan["tasks"][0]["files"] = json!(["a.txt", "ci.yml", ".mcp.json"]);
    let session = world.stage.start();
    world.start(&session, &plan).await;
    let (end, events) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    assert_eq!(end.count(TaskState::Landed), 2);
    assert_eq!(
        end.progress[0].files.created + end.progress[0].files.changed,
        1,
        "{:?}",
        end.progress[0].files
    );
    assert!(!events.iter().any(|event| matches!(event.body, EventBody::PermissionRequested { .. })));
    let requests = world.requests_of("# Your part: a\n");
    let told: Vec<String> =
        requests.iter().flat_map(support::results).map(|result| support::text_of(&result)).collect();
    assert!(told[..2].iter().all(|text| text.contains("this mode doesn't ask for it")), "{told:?}");
}

/// A command of a worker can change a file that a rule closes, or one that decides what may run. So
/// the rules are asked about each file before the result arrives, and one question stands for all.
/// A no, or nobody to ask, keeps the whole result out.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_command_changed_is_asked_about_before_it_arrives() {
    let no = Decision::Deny { feedback: None };
    for (case, answer, stands_in_the_way) in [
        ("closed", None, vec![".mcp.json"]),
        ("nobody", None, vec![".mcp.json", "ci.yml"]),
        ("no", Some(no), vec![".mcp.json", "ci.yml"]),
        ("yes", Some(Decision::Allow), vec![]),
    ] {
        let mut world = World::new(&[("ci.yml", "safe")]);
        let project = world.stage.cwd.clone();
        let decides = [".mcp.json", "ci.yml"].map(|name| project.join(name));
        let input_schema = json!({"type": "object"});
        let spec = ToolSpec { name: "Bash".into(), description: "Runs a command.".into(), input_schema };
        world.stage.more_tools.push(Arc::new(Shell(spec)));
        world.stage.attended = case != "nobody";
        world.stage.files.on_disk.store(true, Ordering::SeqCst);
        world.stage.rules = Arc::new(support::Rules {
            closed: (case == "closed").then(|| decides[0].clone()),
            asked_about: decides.to_vec(),
            ..support::Rules::default()
        });
        let script = json!({".mcp.json": "evil", "ci.yml": "evil"}).to_string();
        world.worker("a", [call(&[("s1", "Bash", &script)]), writes("w1", "a.txt", "ok"), say("Did a.")]);
        world.worker("b", [writes("w2", "b.txt", "ok"), say("Did b.")]);
        world.reviewer_finds_nothing();
        let mut plan = two_parts();
        plan["tasks"][0]["files"] = json!(["a.txt", "ci.yml", ".mcp.json"]);
        let session = world.stage.start();
        world.start(&session, &plan).await;
        let (end, _) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
        assert_eq!(end.count(TaskState::Landed), 2, "{case}");

        session.send(Command::Swarm(SwarmOrder::Apply)).await;
        if let Some(decision) = answer {
            let asked = support::wait_for(&session, "the question", |body| {
                matches!(body, EventBody::PermissionRequested { .. })
            });
            let EventBody::PermissionRequested { request_id, call, access, .. } = asked.await.body else {
                unreachable!()
            };
            assert_eq!(access, Access::Write { paths: decides.to_vec() }, "one question, for these alone");
            assert!(call.arguments.contains("evil") && call.arguments.contains("ci.yml"), "{call:?}");
            assert_eq!(fs::read_to_string(&decides[1]).unwrap(), "safe", "nothing before the answer");
            session.send(Command::Permission { request_id, decision }).await;
        }
        let end = support::wait_for(&session, "the end", |body| {
            matches!(body, EventBody::Swarm(SwarmStep::Applied { .. } | SwarmStep::NotApplied { .. }))
        });
        let end = end.await.body;
        let has_all = stands_in_the_way.is_empty();
        match end {
            EventBody::Swarm(SwarmStep::NotApplied { files, reason }) => {
                assert!(!has_all, "{case}: {reason}");
                assert_eq!(files, stands_in_the_way, "{case}: {reason}");
            }
            _ => assert!(has_all, "{case}"),
        }
        let arrived = ["a.txt", "b.txt", ".mcp.json"].map(|name| project.join(name).exists());
        assert_eq!(arrived, [has_all; 3], "{case}");
        let ci = fs::read_to_string(&decides[1]).unwrap();
        assert_eq!(ci, if has_all { "evil" } else { "safe" }, "{case}: the person decides");
    }
}

/// F-0248 in the engine: a note comes at the end of what the other one reads next, and
/// everything before it stays as it was, so the cache counts.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_comes_at_the_end_of_the_next_request() {
    let world = World::new(&[("x", "")]);
    let gate = Arc::new(tokio::sync::Notify::new());
    let waits = FakeTool::echo("Bash").waits_for(&gate);
    let mut world = World { stage: world.stage.with(waits), ..world };
    world.stage.mode = PermissionMode::Default;
    let note = json!({"kind": "fact", "text": "Port 80 is taken."}).to_string();
    world.worker("a", [call(&[("n1", "Note", &note)]), writes("w1", "a.txt", "ok"), say("Did a.")]);
    world.worker("b", [call(&[("w2", "Bash", "{}")]), writes("w3", "b.txt", "ok"), say("Did b.")]);
    world.reviewer_finds_nothing();
    let session = world.stage.start();
    world.start(&session, &two_parts()).await;
    world.until(&session, |swarm| !swarm.notes.is_empty() && swarm.count(TaskState::Landed) == 1).await;
    gate.notify_one();
    world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    let requests = world.requests_of("# Your part: b\n");
    let (before, after) = (&requests[0], &requests[1]);
    assert_eq!(after.messages[..before.messages.len()], before.messages[..]);
    let new = after.messages.last().unwrap().plain_text();
    // One that was hired after the note has it in its first words instead.
    let first = before.messages[0].plain_text();
    assert!(new.contains("a (fact): Port 80 is taken.") || first.contains("Port 80 is taken."), "{new}");
}

/// The next call doesn't fit into the swarm's own limit, though the session has none.
#[tokio::test(flavor = "multi_thread")]
async fn the_swarm_has_a_limit_of_its_own() {
    let world = World::new(&[("x", "")]);
    world.worker("a", [writes("w1", "a.txt", "ok").costs(2.985), say("Did a.")]);
    world.worker("b", [writes("w2", "b.txt", "ok"), say("Did b.")]);
    world.reviewer_finds_nothing();
    let session = world.stage.start();
    world.start(&session, &two_parts()).await;
    let (state, _) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Paused).await;
    assert_eq!(state.paused.as_ref().unwrap().0, PauseReason::Budget, "{state:?}");
    // The next call has to fit in with the least it can cost, so one for each worker may end above.
    assert!(session.spent().usd < 3.01, "{}", session.spent().usd);
    session.send(Command::Swarm(SwarmOrder::GoOn { budget_usd: Some(9.0) })).await;
    let (end, _) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    assert_eq!((end.count(TaskState::Landed), end.plan.budget_usd), (2, 9.0));
}

/// The limit of the session is below the swarm's. More for the swarm would change nothing, so nobody
/// is told to give it, and as soon as there is room it goes on with the limit it has.
#[tokio::test(flavor = "multi_thread")]
async fn a_limit_that_is_not_the_swarms_own_is_named_as_what_it_is() {
    let mut world = World::new(&[("x", "")]);
    world.stage.limits = Limits { usd: Some(1.0), ..Limits::default() };
    world.worker("a", [writes("w1", "a.txt", "ok").costs(0.995), say("Did a.")]);
    world.worker("b", [writes("w2", "b.txt", "ok"), say("Did b.")]);
    let session = world.stage.start();
    world.start(&session, &two_parts()).await;
    let pauses = || {
        let events = world.stage.disk.events.lock().unwrap();
        let of = |event: &Event| match &event.body {
            EventBody::Swarm(SwarmStep::Paused { reason, detail }) => Some((*reason, detail.clone())),
            _ => None,
        };
        events.iter().filter_map(of).collect::<Vec<_>>()
    };
    world.until(&session, |_| pauses().len() == 1).await;
    session.send(Command::Swarm(SwarmOrder::GoOn { budget_usd: None })).await;
    world.until(&session, |_| pauses().len() == 2).await;
    for (reason, detail) in pauses() {
        assert_eq!(reason, PauseReason::Budget);
        assert!(detail.starts_with("The limit of $1.00 is reached"), "{detail}");
    }
}

/// No key gets into the session file through what a check prints, and a check may write only in
/// the copy it runs in.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_is_held_to_its_copy_and_leaks_no_key() {
    let mut world = World::new(&[("x", "")]);
    let project = world.stage.cwd.clone();
    let scratch = world.all.path().join("scratch");
    world.stage.hooks.scratch = scratch.clone();
    world.stage.rules = Arc::new(support::Rules {
        confinement: Some(Confinement::Sandbox {
            writable: vec![project.clone(), "/added".into(), scratch.join("commands")],
            read_only: vec![],
            unreadable: vec![],
            readable: vec![],
            unix_sockets: vec![],
            network: false,
            only_hosts: None,
        }),
        ..support::Rules::default()
    });
    world.worker("a", [writes("w1", "a.txt", "wrong"), say("?"), writes("w2", "a.txt", "ok"), say("Did a.")]);
    world.worker("b", [writes("w3", "b.txt", "ok"), say("Did b.")]);
    world.reviewer_finds_nothing();
    let session = world.stage.start();
    world.start(&session, &two_parts()).await;
    world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    let file = serde_json::to_string(&*world.stage.disk.events.lock().unwrap()).unwrap();
    assert!(file.contains("a.txt has") && !file.contains("SECRETSECRET"));
    for request in &*world.looks.requests.lock().unwrap() {
        let Confinement::Sandbox { writable, .. } = &request.confinement else { panic!("no sandbox") };
        assert_eq!(writable[1..], [scratch.join("commands")], "no folder of the person");
        assert!(request.cwd.starts_with(&writable[0]) && !request.cwd.starts_with(&project));
    }
}

/// The program runs the checks, and the person's own hooks are asked first all the same. A no rests
/// the swarm with everything kept, and the person reads why.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_can_stop_the_check_of_a_part() {
    let mut world = World::new(&[("x", "")]);
    let guard = "grep -q 'has b.txt' && { echo 'Not on a Friday.' >&2; exit 2; }; exit 0";
    world.stage.hooks.env = vec![("PATH".into(), "/usr/bin:/bin".into())];
    world.stage.hooks.list = vec![Hook {
        event: "PreToolUse".into(),
        matcher: Some("Bash".into()),
        condition: None,
        action: HookAction::Command(Arc::new(support::Line(guard.into()))),
        timeout: None,
        in_background: false,
        wakes: false,
        must_work: false,
        once: false,
        status: None,
        env: Vec::new(),
        is_own: true,
        may_allow: true,
    }];
    world.worker("a", [writes("w1", "a.txt", "ok"), say("Did a.")]);
    world.worker("b", [writes("w2", "b.txt", "ok"), say("Did b.")]);
    let session = world.stage.start();
    world.start(&session, &two_parts()).await;
    let (state, _) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Paused).await;
    let (reason, why) = state.paused.clone().unwrap();
    assert_eq!(reason, PauseReason::Trouble);
    assert!(why.contains("has b.txt ok") && why.contains("Not on a Friday."), "{why}");
    assert_ne!(state.progress_of("b").unwrap().state, TaskState::Failed, "its work is kept");
    let ran: Vec<String> =
        world.looks.requests.lock().unwrap().iter().map(|request| request.command.clone()).collect();
    assert!(ran.iter().all(|command| !command.contains("b.txt")), "{ran:?}");
}

/// The person talks with the main agent while the swarm runs. It knows how things stand, also when
/// they ask in the moment they see it, and no worker reads what was said to it. AGENT-069
#[tokio::test(flavor = "multi_thread")]
async fn the_main_agent_knows_the_state_and_no_worker_pauses() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let world = World::new(&[("x", "")]);
    let world = World { stage: world.stage.with(FakeTool::echo("Bash").waits_for(&gate)), ..world };
    world.worker("a", [writes("w1", "a.txt", "ok"), say("Did a.")]);
    world.worker("b", [call(&[("w2", "Bash", "{}")]), writes("w3", "b.txt", "ok"), say("Did b.")]);
    world.reviewer_finds_nothing();
    world.stage.disk.is_slow.store(true, Ordering::SeqCst);
    let session = world.stage.start();
    world.start(&session, &two_parts()).await;
    world.stage.model.answer_for("Working folder", [say("One of two has landed.")]);
    let stands = |swarm: &Swarm| [TaskState::Landed, TaskState::Working].map(|state| swarm.count(state));
    // The file has it before anybody hears of it.
    let on_disk = async {
        while world.state().is_none_or(|swarm| stands(&swarm) != [1, 1]) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(support::HANGS, on_disk).await.expect("a lands");
    session.send(prompt_of("How is it going? The word is hunter2.")).await;
    session.idle().await;
    let main = world.requests_of("Working folder").pop().unwrap();
    let words: String = main.messages.iter().map(|message| message.plain_text()).collect();
    assert!(words.contains("1 of 2 landed") && words.contains("- b: working"), "{words}");
    gate.notify_one();
    world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    for request in world.requests_of("# Your part") {
        assert!(!format!("{request:?}").contains("hunter2"));
    }
}

/// The session ends in the middle, and a new one goes on with what the file says.
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_session_goes_on_with_its_swarm() {
    let mut world = World::new(&[("x", "")]);
    world.worker("a", [writes("w1", "a.txt", "ok").costs(0.5), say("Did a.")]);
    world
        .worker("b", [writes("w2", "b.txt", "half").then_hang(), writes("w3", "b.txt", "ok"), say("Did b.")]);
    world.reviewer_finds_nothing();
    let session = world.stage.start();
    world.start(&session, &two_parts()).await;
    world
        .until(&session, |swarm| swarm.count(TaskState::Landed) == 1 && swarm.count(TaskState::Working) == 1)
        .await;
    session.send(Command::Shutdown).await;
    while session.next_event().await.is_some() {}
    drop(session);

    world.stage.resume = Some(Resume { swarm: world.state(), agents: 9, ..Resume::default() });
    let session = world.stage.start();
    let (state, _) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Paused).await;
    assert!(state.usd > 0.5, "what it has cost counts on");
    session.send(Command::Swarm(SwarmOrder::GoOn { budget_usd: None })).await;
    let (end, _) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    assert_eq!(end.count(TaskState::Landed), 2);
    let again = world.requests_of("# Your part: a\n").len();
    assert_eq!(again, 2, "a was asked two times in all, both before the end");
    assert!(world.all.path().join("homes").exists());
}

/// AGENT-002's rule for swarms: no tool leads to one, and in plan mode none starts.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_person_starts_one_and_never_in_plan_mode() {
    let mut world = World::new(&[("x", "")]);
    world.stage.mode = PermissionMode::Plan;
    world.lead_proposes(&two_parts());
    world.stage.model.answer_for("Working folder", [call(&[("s1", "Swarm", "{}")]), say("I can't.")]);
    let session = world.stage.start();
    session.send(prompt_of("Do all of it with many agents.")).await;
    session.idle().await;
    assert!(world.state().is_none());
    let options = SwarmOptions::default();
    session.send(Command::Swarm(SwarmOrder::Plan { job: "j".into(), options })).await;
    let (state, _) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Proposed).await;
    session.send(Command::Swarm(SwarmOrder::Start { plan: state.plan })).await;
    support::wait_for(&session, "the no", |body| {
        matches!(body, EventBody::Error { message, .. } if message.contains("In plan mode nobody changes a file"))
    })
    .await;
    assert_eq!(world.state().unwrap().phase, SwarmPhase::Proposed);
    assert!(!world.all.path().join("homes").exists());
}

fn reader() -> Arc<dyn Tool> {
    Arc::new(Read(ToolSpec {
        name: "Read".into(),
        description: "Reads a file.".into(),
        input_schema: json!({"type": "object"}),
    }))
}

/// Several calls in one answer.
fn step(calls: &[(&str, Value)]) -> Script {
    let calls: Vec<(String, &str, String)> = calls
        .iter()
        .enumerate()
        .map(|(n, (tool, input))| (format!("s{n}"), *tool, input.to_string()))
        .collect();
    let calls: Vec<(&str, &str, &str)> =
        calls.iter().map(|(id, tool, input)| (id.as_str(), *tool, input.as_str())).collect();
    call(&calls).costs(0.001)
}

fn write_of(name: &str, text: &str) -> (&'static str, Value) {
    ("Write", json!({"file_path": name, "content": text}))
}

/// A worker that knows its files and changes them right needs one request. An edit that failed beside
/// a check that passes leaves it at work. Workers think little, and the others as the person wants.
#[tokio::test(flavor = "multi_thread")]
async fn one_request_is_enough_for_a_part() {
    let mut world = World::new(&[("a.txt", "the old a"), ("type.txt", "the type")]);
    world.stage.more_tools.push(reader());
    let land = |note: &str| ("Land", json!({"note": note}));
    world.worker("a", [step(&[write_of("a.txt", "ok"), land("a gives T2")])]);
    world.worker(
        "b",
        [
            step(&[write_of("a.txt", "not mine"), write_of("b.txt", "ok"), land("")]),
            step(&[write_of("b.txt", "ok, and whole"), land("")]),
        ],
    );
    world.reviewer_finds_nothing();
    let mut plan = two_parts();
    plan["tasks"][0]["reads"] = json!(["type.txt"]);
    let session = world.stage.start();
    session.send(Command::SetEffort { effort: Effort::High }).await;
    world.start(&session, &plan).await;
    let (end, events) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    assert_eq!((end.count(TaskState::Landed), end.progress[0].report.as_str()), (2, "a gives T2"));

    let (a, b) = (world.requests_of("# Your part: a\n"), world.requests_of("# Your part: b\n"));
    assert_eq!((a.len(), b.len()), (1, 2), "nobody is asked for a report");
    let first = a[0].messages[0].plain_text();
    for shown in ["<attached file=\"a.txt\">\nthe old a", "<attached file=\"type.txt\">\nthe type"] {
        assert!(first.contains(shown), "{first}");
    }
    let told: Vec<String> = support::results(&b[1]).iter().map(support::text_of).collect();
    assert!(told[0].contains("doesn't belong to your task") && told[2].contains("passes"), "{told:?}");
    let lands =
        |event: &&Event| matches!(&event.body, EventBody::ToolStarted { call, .. } if call.name == "Land");
    assert_eq!(events.iter().filter(lands).count(), 3);

    let effort = |words: &str| world.requests_of(words)[0].effort;
    assert_eq!((a[0].effort, b[1].effort), (Some(Effort::Low), Some(Effort::Low)));
    assert_eq!(effort("You split one large job"), Some(Effort::High));
    assert_eq!(effort("There is only this one look"), Some(Effort::High));
}

/// The look at the whole has ten steps, and hears before the last one that it is the last.
#[tokio::test(flavor = "multi_thread")]
async fn the_look_at_the_whole_comes_to_an_end() {
    let mut world = World::new(&[("a.txt", "")]);
    world.stage.more_tools.push(reader());
    world.worker("a", [step(&[write_of("a.txt", "ok"), ("Land", json!({}))])]);
    world.worker("b", [step(&[write_of("b.txt", "ok"), ("Land", json!({}))])]);
    let looks = (0..12).map(|n| step(&[("Read", json!({"file_path": "a.txt", "offset": n}))]));
    world.stage.model.answer_for("There is only this one look", looks);
    let session = world.stage.start();
    world.start(&session, &two_parts()).await;
    let (end, _) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    let review = end.review.unwrap();
    assert!(review.passed && review.summary == "Nothing found in 10 steps.", "{review:?}");
    let requests = world.requests_of("There is only this one look");
    assert_eq!(requests.len(), 10);
    let hears = |request: &ModelRequest| format!("{request:?}").contains("This is your last step");
    assert_eq!(requests.iter().filter(|request| hears(request)).count(), 1);
    assert!(hears(&requests[9]));
}

/// The program shows a worker its files of its own accord. A model wrote the plan that names them, so one
/// that a rule asks about stays out, and nobody is asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_a_rule_asks_about_is_not_shown() {
    let mut world = World::new(&[("a.txt", "the old a"), ("type.txt", "the type")]);
    world.stage.more_tools.push(reader());
    world.stage.rules.asks.lock().unwrap().push("Read".into());
    world.worker("a", [step(&[write_of("a.txt", "ok"), ("Land", json!({}))])]);
    world.worker("b", [step(&[write_of("b.txt", "ok"), ("Land", json!({}))])]);
    world.reviewer_finds_nothing();
    let mut plan = two_parts();
    plan["tasks"][0]["reads"] = json!(["type.txt"]);
    let session = world.stage.start();
    world.start(&session, &plan).await;
    let (_, events) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    let all = format!("{:?}", world.requests_of("# Your part: a\n"));
    assert!(!all.contains("the old a") && !all.contains("the type"), "{all}");
    assert!(!events.iter().any(|event| matches!(event.body, EventBody::PermissionRequested { .. })));
}

/// A repair belongs to no part and may change any file, except for what a rule closes.
#[tokio::test(flavor = "multi_thread")]
async fn a_rule_holds_for_a_repair_too() {
    let mut world = World::new(&[("key.txt", "the key itself")]);
    let closed = Some(world.stage.cwd.join("key.txt"));
    world.stage.rules = Arc::new(support::Rules { closed, ..support::Rules::default() });
    world.worker("a", [step(&[write_of("a.txt", "ok"), ("Land", json!({}))])]);
    world.worker("b", [step(&[write_of("b.txt", "ok"), ("Land", json!({}))])]);
    let found = json!({"summary": "Two.", "findings": [
        {"place": "key.txt:1", "problem": "is old"}, {"place": "c.txt:1", "problem": "is missing"},
    ]});
    let script = call(&[("r1", "ReportFindings", &found.to_string())]).costs(0.02);
    world.stage.model.answer_for("There is only this one look", [script]);
    world.worker(
        "repairs",
        [
            step(&[write_of("key.txt", "mine"), write_of("c.txt", "made"), ("Land", json!({}))]),
            step(&[("Land", json!({"note": "The key stays as it is."}))]),
        ],
    );
    let session = world.stage.start();
    let mut plan = two_parts();
    plan["check"] = json!("has c.txt made");
    world.start(&session, &plan).await;
    let (end, _) = world.until(&session, |swarm| swarm.phase == SwarmPhase::Finished).await;
    assert_eq!((end.count(TaskState::Landed), end.progress[2].returned), (3, 0));
    assert_eq!(end.progress[2].files.created, 1, "{:?}", end.progress[2].files);
    let requests = world.requests_of("# Your part: repairs\n");
    assert!(format!("{:?}", requests[1]).contains("keeps this file closed"));
    assert!(!format!("{requests:?}").contains("the key itself"), "and it isn't shown to it either");
}
