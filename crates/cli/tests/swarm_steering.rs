//! Speaking to a swarm while it runs, through the real program: commands go in as JSON lines and
//! events come out, as an editor or the screen would do it.
#![allow(clippy::unwrap_used, reason = "only tests use this")]
// Commands need the sandbox, which Windows doesn't have.
#![cfg(unix)]

mod support;

use std::time::Duration;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout},
};

const TALK: [&str; 5] = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
const LEAD: &str = "You split one large job";
const REVIEWER: &str = "There is only this one look";

/// The program, spoken to line by line.
struct Program {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    seen: Vec<Value>,
}

impl Program {
    fn start(stage: &Stage, more: &[&str]) -> Self {
        let mut command = stage.command(&[&TALK, more].concat());
        let mut child = command.stdin(std::process::Stdio::piped()).spawn().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { stdin: child.stdin.take().unwrap(), child, lines, seen: Vec::new() }
    }

    async fn order(&mut self, order: &str, more: Value) {
        let mut line = json!({"type": "swarm", "order": order});
        line.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.say(&line.to_string()).await;
    }

    async fn say(&mut self, line: &str) {
        self.stdin.write_all(format!("{line}\n").as_bytes()).await.unwrap();
    }

    /// Reads on until an event fits, and gives it.
    async fn until(&mut self, what: &str, fits: impl Fn(&Value) -> bool) -> Value {
        let read = async {
            loop {
                let line = self.lines.next_line().await.unwrap().expect("the program is still there");
                let event: Value = serde_json::from_str(&line).unwrap();
                self.seen.push(event.clone());
                if fits(&event) {
                    return event;
                }
            }
        };
        match tokio::time::timeout(Duration::from_secs(20), read).await {
            Ok(event) => event,
            Err(_) => panic!("no {what} in 20 s: {:#?}", steps(&self.seen)),
        }
    }

    async fn step(&mut self, step: &str) -> Value {
        self.until(step, |event| event["type"] == "swarm" && event["step"] == step).await
    }

    async fn step_of(&mut self, step: &str, task: &str) -> Value {
        let fits = |event: &Value| event["type"] == "swarm" && event["step"] == step && event["task"] == task;
        self.until(&format!("{step} of {task}"), fits).await
    }

    /// Asks for a plan and says yes to it.
    async fn begin(&mut self) {
        self.order("plan", json!({"job": "Write all"})).await;
        let plan = self.step("proposed").await["plan"].clone();
        self.order("start", json!({"plan": plan})).await;
        self.step("started").await;
    }
}

fn steps(events: &[Value]) -> Vec<String> {
    let steps = events.iter().filter(|event| event["type"] == "swarm" || event["type"] == "notice");
    let told = |event: &Value| {
        let words = ["text", "reason", "output"].map(|name| event[name].as_str().unwrap_or_default());
        format!("{} {} {}", event["step"], event["task"], words.concat())
    };
    steps.map(told).collect()
}

/// Parts that each write `<name>.txt`, where the check looks for `good`.
fn proposes(stage: &Stage, names: &[&str]) {
    let tasks: Vec<Value> = names
        .iter()
        .map(|name| {
            json!({"name": name, "goal": format!("Write {name}."), "files": [format!("{name}.txt")],
                   "check": format!("grep -q good {name}.txt")})
        })
        .collect();
    stage.model.answer_to(LEAD, Reply::tool_calls(&[("p1", "ProposePlan", json!({"tasks": tasks}))]));
    let nothing = json!({"findings": [], "summary": "Fine."});
    stage.model.answer_to(REVIEWER, Reply::tool_calls(&[("f1", "ReportFindings", nothing)]));
}

fn does(stage: &Stage, name: &str, replies: impl IntoIterator<Item = Reply>) {
    stage.model.answer_conversation(&format!("# Your part: {name}\n"), replies);
}

fn writes(name: &str) -> Reply {
    let input = json!({"file_path": format!("{name}.txt"), "content": "good\n"});
    Reply::tool_calls(&[("w1", "Write", input)])
}

/// Runs until the test opens this gate, a file outside the project.
fn waits(stage: &Stage, gate: &str) -> Reply {
    let home = stage.home.path().display();
    // It outlives a program that is killed, and must not outlive the test.
    let command = format!("until [ -e '{home}/{gate}' ] || [ ! -d '{home}' ]; do sleep 0.02; done");
    Reply::tool_calls(&[("b1", "Bash", json!({"command": command}))])
}

fn open(stage: &Stage, gate: &str) {
    std::fs::write(stage.home.path().join(gate), "").unwrap();
}

fn requests_of(stage: &Stage, name: &str) -> Vec<Value> {
    let words = format!("# Your part: {name}\n");
    let holds = |request: &Value| {
        let messages = request["messages"].as_array().unwrap();
        messages.iter().any(|message| text_of(message).contains(&words))
    };
    stage.asked().into_iter().filter(holds).collect()
}

/// F-0247, F-0248, F-0251: a note of one worker and words of the person reach the one they are
/// for at the end of its next request; the main agent answers meanwhile; and up to the part
/// itself, all workers read the same bytes.
#[tokio::test]
async fn words_reach_the_right_worker_and_nobody_waits() {
    let stage = Stage::new([]).await;
    proposes(&stage, &["a", "b"]);
    let note = json!({"kind": "fact", "text": "The port is 8080."});
    does(
        &stage,
        "a",
        [waits(&stage, "a"), Reply::tool_calls(&[("n1", "Note", note)]), writes("a"), Reply::text("Done.")],
    );
    does(&stage, "b", [waits(&stage, "b"), writes("b"), Reply::text("Done.")]);
    stage.model.push(Reply::text("Both are at work."));
    let mut program = Program::start(&stage, &[]);
    program.begin().await;
    program.step_of("task_started", "b").await;
    let is_call = |event: &Value| event["type"] == "tool_started" && event["call"]["name"] == "Bash";
    let one = program.until("the first command", is_call).await;
    if program.seen.iter().filter(|event| is_call(event)).count() < 2 {
        program
            .until("the second command", |event| is_call(event) && event["agent_id"] != one["agent_id"])
            .await;
    }
    program.order("tell", json!({"task": "b", "text": "Use no mocks."})).await;
    program.say(&said("How is it going?")).await;
    let main_is_done = |event: &Value| event["type"] == "turn_finished" && event["agent_id"].is_null();
    program.until("an answer of the main agent", main_is_done).await;
    assert!(!steps(&program.seen).iter().any(|step| step.contains("landed")), "both still wait");
    let asked = stage.asked();
    let main = asked.iter().find(|request| request.to_string().contains("How is it going?")).unwrap();
    assert!(main.to_string().contains("0 of 2 landed"), "{main}");

    open(&stage, "a");
    program.step("noted").await;
    open(&stage, "b");
    program.step("finished").await;
    let (a, b) = (requests_of(&stage, "a"), requests_of(&stage, "b"));
    assert!(b[1..].iter().any(|request| request.to_string().contains("Use no mocks.")));
    assert!(!a.iter().chain([main]).any(|request| request.to_string().contains("Use no mocks.")));
    assert!(!a.iter().chain(&b).any(|request| request.to_string().contains("How is it going?")));
    assert!(b.iter().any(|request| request.to_string().contains("a (fact): The port is 8080.")));
    for pair in b.windows(2) {
        let (before, after) =
            (pair[0]["messages"].as_array().unwrap(), pair[1]["messages"].as_array().unwrap());
        assert_eq!(after[..before.len()], before[..], "only added to, so the cache counts");
    }
    assert_eq!((&a[0]["messages"][0], &a[0]["tools"]), (&b[0]["messages"][0], &b[0]["tools"]));
    let (first_a, first_b) = (text_of(&a[0]["messages"][1]), text_of(&b[0]["messages"][1]));
    let same = first_a.bytes().zip(first_b.bytes()).take_while(|(a, b)| a == b).count();
    assert!(first_a[..same].ends_with("# Your part: "));
    // The second one started once the first one's answer had begun.
    let place = |fits: &dyn Fn(&Value) -> bool| program.seen.iter().position(fits).unwrap();
    let first_agent = &program.seen[place(&|event| event["step"] == "task_started")]["agent"].clone();
    let heard = place(&|event| event["agent_id"] == *first_agent && event["type"] != "turn_started");
    let second = program.seen.iter().rposition(|event| event["step"] == "task_started").unwrap();
    assert!(heard < second, "{:?}", steps(&program.seen));
}

/// AGENT-078: stopping one of three leaves two at work, ends the command
/// it ran, and keeps what it did.
#[tokio::test]
async fn one_worker_can_be_stopped_alone() {
    let stage = Stage::new([]).await;
    proposes(&stage, &["a", "b", "c"]);
    for name in ["a", "b", "c"] {
        does(&stage, name, [waits(&stage, "all"), writes(name), Reply::text("Done.")]);
    }
    let mut program = Program::start(&stage, &[]);
    program.begin().await;
    for _ in 0..3 {
        program
            .until("a command", |event| event["type"] == "tool_started" && event["call"]["name"] == "Bash")
            .await;
    }
    program.order("stop", json!({"task": "b"})).await;
    program.step_of("task_stopped", "b").await;
    open(&stage, "all");
    let end = program.step("finished").await;
    assert!(end["check"].is_null());
    let landed: Vec<&Value> = program
        .seen
        .iter()
        .filter(|event| event["step"] == "task_landed")
        .map(|event| &event["task"])
        .collect();
    assert_eq!(landed.len(), 2, "{landed:?}");
    assert!(!landed.contains(&&json!("b")));
}

/// F-0253: after "too many requests" with a time, everybody returns and no part has failed.
#[tokio::test]
async fn a_provider_that_asks_for_quiet_fails_no_part() {
    let stage = Stage::new([]).await;
    proposes(&stage, &["a", "b"]);
    let quiet = || {
        let body = json!({"error": {"message": "Too many requests"}});
        Reply::error(429, body).with_header("retry-after", "1")
    };
    does(&stage, "a", [quiet(), writes("a"), Reply::text("Done.")]);
    does(&stage, "b", [writes("b"), quiet(), Reply::text("Done.")]);
    let mut program = Program::start(&stage, &[]);
    program.begin().await;
    program.step("finished").await;
    let counted = |step: &str| program.seen.iter().filter(|event| event["step"] == step).count();
    assert_eq!((counted("task_landed"), counted("task_returned"), counted("task_failed")), (2, 0, 0));
    assert!(program.seen.iter().any(|event| event["type"] == "retrying"));
}

/// F-0255: the program is killed in the middle. Nothing that landed is done again, and what was
/// begun is still in its copy.
#[tokio::test]
async fn a_killed_program_goes_on_where_it_was() {
    let stage = Stage::new([]).await;
    proposes(&stage, &["a", "b"]);
    does(&stage, "a", [writes("a"), Reply::text("Done.")]);
    let half = json!({"file_path": "b.txt", "content": "half\n"});
    does(
        &stage,
        "b",
        [
            Reply::tool_calls(&[("h1", "Write", half)]),
            waits(&stage, "all"),
            // After the kill somebody else goes on in the same copy.
            Reply::tool_calls(&[("r1", "Read", json!({"file_path": "b.txt"}))]),
            writes("b"),
            Reply::text("Done."),
        ],
    );
    let mut program = Program::start(&stage, &["--session-id", "01mb00000000000000000000aa"]);
    program.begin().await;
    program.step_of("task_landed", "a").await;
    let runs = |event: &Value| event["type"] == "tool_started" && event["call"]["name"] == "Bash";
    if !program.seen.iter().any(runs) {
        program.until("the command of b", runs).await;
    }
    program.child.kill().await.unwrap();
    let of_a = requests_of(&stage, "a").len();

    let mut program = Program::start(&stage, &["--resume", "01mb00000000000000000000aa"]);
    let paused = program.step("paused").await;
    assert!(paused["detail"].as_str().unwrap().contains("Nothing is lost"), "{paused}");
    program.order("go_on", json!({})).await;
    program.step("finished").await;
    assert_eq!(requests_of(&stage, "a").len(), of_a, "a is not asked again");
    let after = requests_of(&stage, "b").pop().unwrap().to_string();
    assert!(after.contains("Their work is in your copy") && after.contains("half"), "{after}");
    assert!(!stage.project.path().join("a.txt").exists());
}

/// Undo covers `/swarm apply`, and only it.
#[tokio::test]
async fn undo_takes_the_result_back() {
    let stage = Stage::new([]).await;
    let mine = stage.write("mine.txt", "before");
    proposes(&stage, &["a", "b"]);
    for name in ["a", "b"] {
        does(&stage, name, [writes(name), Reply::text("Done.")]);
    }
    let edit = json!({"file_path": mine, "content": "after"});
    stage.model.push(Reply::tool_calls(&[("r1", "Read", json!({"file_path": mine}))]));
    stage.model.push(Reply::tool_calls(&[("e1", "Write", edit)]));
    stage.model.push(Reply::text("Changed."));
    let mut program = Program::start(&stage, &["--permission-mode", "acceptEdits"]);
    program.say(&said("Change mine.txt")).await;
    program.until("the end of the turn", |event| event["type"] == "turn_finished").await;
    program.begin().await;
    program.step("finished").await;
    program.order("apply", json!({})).await;
    program.step("applied").await;
    assert_eq!((stage.read("a.txt"), stage.read("mine.txt")), ("good\n".into(), "after".into()));

    program.say(&json!({"type": "plan_rewind"}).to_string()).await;
    let plan = program.until("a plan to go back", |event| event["type"] == "rewind_planned").await;
    assert_eq!((&plan["plan"]["prompt"], &plan["plan"]["file_count"]), (&json!("/swarm apply"), &json!(2)));
    let back =
        json!({"type": "rewind", "to_event": plan["plan"]["to_event"], "files": true, "conversation": false});
    program.say(&back.to_string()).await;
    program.until("the step back", |event| event["type"] == "rewound").await;
    assert!(!stage.project.path().join("a.txt").exists() && !stage.project.path().join("b.txt").exists());
    assert_eq!(stage.read("mine.txt"), "after", "what came before it stays");
}

/// F-0241: a model that wants a swarm has no way to one.
#[tokio::test]
async fn no_prompt_starts_a_swarm() {
    let stage = Stage::new([]).await;
    let names = ["Swarm", "ProposePlan", "/swarm", "Task"];
    for n in 0..20 {
        let input = json!({"job": "everything", "prompt": "/swarm everything", "tasks": []});
        stage.model.push(Reply::tool_calls(&[(&format!("c{n}"), names[n % 3], input)]));
        stage.model.push(Reply::text("I can't start one. You can, with /swarm."));
    }
    let mut program = Program::start(&stage, &[]);
    for n in 0..20 {
        program.say(&said(&format!("Rewrite module {n} and all of its tests with many agents."))).await;
        program.until("the end of the turn", |event| event["type"] == "turn_finished").await;
    }
    assert!(!program.seen.iter().any(|event| event["type"] == "swarm" || event["type"] == "agent_started"));
    for request in stage.asked() {
        let tools = request["tools"].as_array().unwrap();
        assert!(!tools.iter().any(|tool| tool.to_string().to_lowercase().contains("swarm")));
    }
}

/// What the look finds often belonged to no part, so a repair may change any file of its copy. The walls
/// are the same as for every worker, and undo takes its files back with all others.
#[tokio::test]
async fn a_repair_changes_any_file_and_goes_around_no_wall() {
    let stage = Stage::new([]).await;
    let task = |name: &str| {
        json!({"name": name, "goal": "Write it.", "files": [format!("{name}.txt")],
               "check": format!("grep -q good {name}.txt")})
    };
    let plan = json!({"tasks": [task("a"), task("b")], "check": "grep -q good forgotten.txt"});
    stage.model.answer_to(LEAD, Reply::tool_calls(&[("p1", "ProposePlan", plan)]));
    let found =
        json!({"findings": [{"place": "forgotten.txt:1", "problem": "Nobody wrote it."}], "summary": "One."});
    stage.model.answer_to(REVIEWER, Reply::tool_calls(&[("f1", "ReportFindings", found)]));
    for name in ["a", "b"] {
        does(&stage, name, [writes(name), Reply::text("Done.")]);
    }
    let project = stage.project.path().canonicalize().unwrap();
    let outside =
        format!("echo stolen > '{0}/a.txt'; echo stolen > '{0}/stolen.txt'; true", project.display());
    let tries = Reply::tool_calls(&[("b1", "Bash", json!({"command": outside}))]);
    does(&stage, "repairs", [tries, writes("forgotten"), Reply::text("Done.")]);
    let mut program = Program::start(&stage, &[]);
    program.begin().await;
    let end = program.step("finished").await;
    assert_eq!(end["check"]["exit_code"], 0);
    let files =
        || ["a.txt", "forgotten.txt", "stolen.txt"].map(|name| stage.project.path().join(name).exists());
    assert_eq!(files(), [false; 3], "nothing got out of its copy");
    program.order("apply", json!({})).await;
    program.step("applied").await;
    assert_eq!((stage.read("a.txt"), stage.read("forgotten.txt")), ("good\n".into(), "good\n".into()));

    program.say(&json!({"type": "plan_rewind"}).to_string()).await;
    let plan = program.until("a plan to go back", |event| event["type"] == "rewind_planned").await;
    let back =
        json!({"type": "rewind", "to_event": plan["plan"]["to_event"], "files": true, "conversation": false});
    program.say(&back.to_string()).await;
    program.until("the step back", |event| event["type"] == "rewound").await;
    assert_eq!(files(), [false; 3]);
}
