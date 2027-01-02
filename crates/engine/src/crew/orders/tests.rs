//! The program starts agents itself, each in a place of its own.

#[path = "../../../tests/support/mod.rs"]
mod support;

use std::{path::Path, time::Duration};

use blinkcode_api::{FileChange, FileJournal, Tool, ToolError, ToolOutput};
use blinkcode_protocol::{Event, EventBody, PermissionMode, Role, RuleScope};
use support::{FakeTool, Rules, Script, Stage, call, results, say, text_of};
use tokio::sync::Notify;

use super::*;
use crate::{
    AgentDefinition, CrewLimits, Limits, PermissionCheck, Permissions, Session, Spent, Verdict, meter::Meter,
    place::Place, toolbox::Toolbox,
};

struct Copy;

impl FileJournal for Copy {
    fn read(&self, _: &Path, _: &std::fs::File) -> Result<Vec<u8>, ToolError> {
        Ok(b"from the copy".to_vec())
    }
    fn apply(&self, _: &str, _: Vec<FileChange>) -> Result<(), ToolError> {
        Ok(())
    }
}

/// Allows everything but one tool.
struct AllBut(&'static str);

impl Permissions for AllBut {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        assert_eq!(request.cwd, Path::new(COPY));
        if request.tool == self.0 {
            return Verdict::Deny { reason: "Not part of this task.".into() };
        }
        Verdict::Allow { by: "plan".into(), confinement: blinkcode_api::Confinement::None }
    }
    fn may_use(&self, _: PermissionMode) -> Result<(), String> {
        Ok(())
    }
    fn begins(&self, _: &PermissionCheck<'_>) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }

    fn advice(&self, _: PermissionMode) -> Option<String> {
        None
    }

    fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
        Ok(())
    }
}

/// A folder that is there, because no agent starts in another one.
const COPY: &str = env!("CARGO_MANIFEST_DIR");

fn copy(purse: Option<Arc<Meter>>) -> Place {
    Place { cwd: COPY.into(), files: Arc::new(Copy), permissions: Arc::new(AllBut("Secret")), purse }
}

fn order(prompt: &str) -> Order {
    Order {
        kind: AgentDefinition { name: "worker".into(), ..AgentDefinition::default() },
        prompt: prompt.into(),
        told: Vec::new(),
        title: String::new(),
        model: None,
        place: None,
        opening: None,
        tools: Vec::new(),
        heard: None,
        skill: None,
        counted: false,
        stop: CancellationToken::new(),
    }
}

/// A session and its main agent, as the swarm has it.
fn start(stage: &Stage) -> (Session, Arc<AgentHost>) {
    let session = stage.start();
    let host = AgentHost::make(Arc::clone(&session.shared), |host| {
        lock(&host.wanted).model = "main".into();
        host.tools = Toolbox::new(host.shared.parts.tools.clone());
    });
    (session, host)
}

async fn soon<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), work).await.expect("it ends")
}

fn events(stage: &Stage) -> Vec<Event> {
    stage.disk.events.lock().unwrap().clone()
}

#[tokio::test]
async fn an_agent_works_in_a_place_of_its_own() {
    let tool = |name: &str| {
        FakeTool::new(name, |_, context| {
            let read = context.files.read(Path::new("a"), &tempfile::tempfile().unwrap()).unwrap();
            Ok(ToolOutput::text(format!("{} {}", context.cwd.display(), String::from_utf8(read).unwrap())))
        })
    };
    let calls = call(&[("t1", "Asked", "{}"), ("t2", "Secret", "{}"), ("t3", "Never", "{}")]);
    let stage = Stage::new([calls, say("made it")]);
    let mut stage = stage.with(tool("Asked")).with(tool("Secret")).with(tool("Never"));
    stage.rules = Arc::new(Rules {
        asks: std::sync::Mutex::new(vec!["Asked".into(), "Secret".into()]),
        denies: vec!["Never".into()],
        ..Rules::default()
    });
    *stage.files.changing.lock().unwrap() = Some("t".into());
    stage.opening = Some("<environment>\nWorking folder: /p\n</environment>".into());
    let (_session, host) = start(&stage);
    let (_, work) = host.start_order(Order { place: Some(copy(None)), ..order("do it") }).unwrap();
    let done = soon(work).await;
    assert_eq!((done.outcome, done.words.as_str()), (TurnOutcome::Done, "made it"));

    let requests = stage.requests();
    let first = requests[0].messages[0].plain_text();
    assert!(first.contains(&format!("yours alone: {COPY}.")), "{first}");
    let answers: Vec<String> = results(&requests[1]).iter().map(text_of).collect();
    // The session only asks, and the place says yes.
    assert_eq!(answers[0], format!("{COPY} from the copy"));
    assert!(answers[1].contains("Not part of this task."), "{answers:?}");
    // The session's no is final.
    assert!(answers[2].contains("A rule forbids Never."), "{answers:?}");
    // Whoever reads the session later knows where the work is.
    let place = |event: &Event| match &event.body {
        EventBody::AgentStarted { folder, .. } => folder.clone(),
        _ => None,
    };
    assert_eq!(stage.disk.events.lock().unwrap().iter().find_map(place).as_deref(), Some(COPY));
    // Nobody looks at the project for what happens in a copy.
    assert_eq!(stage.files.changed.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_id_is_there_before_the_work_and_the_report_is_data() {
    let mut stage = Stage::new([say("first").costs(0.02), say("second").costs(0.03)]);
    stage.agents.limits = CrewLimits { parallel: 1, depth: 2, total: 0, ask_above: None };
    stage.opening = Some("Working folder: /p".into());
    let (_session, host) = start(&stage);
    let heard = Arc::new(Notify::new());
    let own = Order {
        opening: Some("What all workers begin with.".into()),
        title: "orders".into(),
        heard: Some(Arc::clone(&heard)),
        ..order("the task")
    };
    let (id, work) = host.start_order(own).unwrap();
    assert_eq!(id, "a1");
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(stage.requests().is_empty(), "nothing is asked before somebody waits");
    let expected = |words: &str, cost_usd: f64| Done {
        outcome: TurnOutcome::Done,
        words: words.into(),
        error: None,
        by_person: false,
        cost_usd,
    };
    assert_eq!(soon(work).await, expected("first", 0.02));
    soon(heard.notified()).await;
    let first = stage.requests()[0].messages[0].plain_text();
    let project = stage.cwd.display().to_string();
    assert!(first.starts_with("What all workers begin with.") && !first.contains(&project), "{first}");

    // A note waits for the next work, and wakes nobody.
    assert!(host.shared.crew.tell(&id, Input::Aside("`Order` is done.".into())));
    assert!(!host.shared.crew.tell("a9", Input::Aside("nobody".into())));
    let work = host.go_on(&id, "The check failed.", &CancellationToken::new()).unwrap();
    assert_eq!(soon(work).await, expected("second", 0.05));
    let messages = stage.requests()[1].messages.clone();
    assert_eq!(messages[1].plain_text(), "first", "it remembers its work");
    let last = messages.last().unwrap();
    assert!(last.role == Role::User && last.plain_text().contains("The check failed."), "{last:?}");
    assert!(last.plain_text().contains("`Order` is done."), "{last:?}");
    assert!(host.go_on("a9", "more", &CancellationToken::new()).is_err());

    let shown: Vec<String> = events(&stage)
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::AgentStarted { id, name, .. } => Some(format!("{id} {name}")),
            EventBody::AgentFinished { summary, ok, .. } => Some(format!("{summary} {ok}")),
            _ => None,
        })
        .collect();
    assert_eq!(shown, ["a1 orders", "first true", "a1 a1, continued", "second true"]);
}

/// The limit of one agent is not the end of the session, and it can be raised.
#[tokio::test]
async fn a_purse_stops_an_agent_until_it_grows() {
    let mut stage = Stage::new([
        call(&[("t1", "Look", "{}")]).costs(0.04),
        say("done").costs(0.01),
        say("another").costs(0.01),
    ]);
    stage = stage.with(FakeTool::echo("Look").reads());
    stage.limits = Limits { usd: Some(1.0), ..Limits::default() };
    let (session, host) = start(&stage);
    let purse = Meter::new(Limits { usd: Some(0.045), ..Limits::default() }, Spent::default());
    let (id, work) =
        host.start_order(Order { place: Some(copy(Some(Arc::clone(&purse)))), ..order("a") }).unwrap();
    let done = soon(work).await;
    assert_eq!((done.outcome, done.cost_usd), (TurnOutcome::BudgetLimit, 0.04));
    assert_eq!(stage.requests().len(), 1);

    let (_, other) = host.start_order(order("b")).unwrap();
    let other = soon(other).await;
    assert_eq!(other.outcome, TurnOutcome::Done, "others have their own money");

    purse.set_usd(Some(0.5));
    let done = soon(host.go_on(&id, "Go on.", &CancellationToken::new()).unwrap()).await;
    assert_eq!(done.outcome, TurnOutcome::Done);
    assert_eq!((purse.spent().usd, session.spent().usd), (0.05, 0.06));
}

/// What the agents of an agent cost is part of what it costs, and they work where it works.
#[tokio::test]
async fn agents_of_an_agent_share_its_place_and_its_purse() {
    let stage = Stage::new([])
        .with(FakeTool::new("Where", |_, context| Ok(ToolOutput::text(context.cwd.display().to_string()))));
    stage.model.answer_for("inner task", [call(&[("w1", "Where", "{}")]), say("inner words")]);
    stage.model.answer_for("outer task", [call(&[("o1", "Hand", "{}")]), say("outer words")]);
    let hand = FakeTool::new("Hand", |_, _| Ok(ToolOutput::text("never run")));
    let (session, host) = start(&stage);
    let purse = Meter::new(Limits::default(), Spent::default());
    let own = Order {
        place: Some(copy(Some(Arc::clone(&purse)))),
        tools: vec![Arc::new(HandOn(hand))],
        ..order("outer task")
    };
    let (_, work) = host.start_order(own).unwrap();
    let done = soon(work).await;
    assert_eq!((done.words.as_str(), done.cost_usd), ("outer words", 0.04));
    assert_eq!((purse.spent().usd, session.spent().usd), (0.04, 0.04));
    let inner = stage.requests().into_iter().filter(|request| {
        request.messages[0].plain_text().contains("inner task") && request.messages.len() > 2
    });
    assert_eq!(inner.map(|request| text_of(&results(&request)[0])).collect::<Vec<_>>(), [COPY]);
}

/// Starts an agent, as `Task` does.
struct HandOn(FakeTool);

#[async_trait::async_trait]
impl Tool for HandOn {
    fn spec(&self) -> &blinkcode_protocol::ToolSpec {
        self.0.spec()
    }
    fn access(
        &self,
        _: &serde_json::Value,
        _: &blinkcode_api::ToolContext,
    ) -> Result<blinkcode_protocol::Access, ToolError> {
        Ok(blinkcode_protocol::Access::None)
    }
    fn title(&self, _: &serde_json::Value) -> String {
        String::new()
    }
    async fn run(
        &self,
        _: serde_json::Value,
        context: blinkcode_api::ToolContext,
    ) -> Result<ToolOutput, ToolError> {
        let request = blinkcode_api::AgentRequest {
            prompt: "inner task".into(),
            ..blinkcode_api::AgentRequest::default()
        };
        context.session.run_agent(request).await
    }
}

/// Nobody pays for an agent that nobody waits for.
#[tokio::test]
async fn an_agent_ends_when_it_is_stopped_or_let_go() {
    let hanging = || Script::raw([support::words("I am")]).then_hang();
    let stage = Stage::new([hanging(), hanging(), hanging(), hanging()]);
    let (_session, host) = start(&stage);
    let crew = &host.shared.crew;
    let running = async |requests: usize| {
        while stage.requests().len() < requests {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };

    let (id, unseen) = host.start_order(order("never begun")).unwrap();
    assert!(crew.is_busy());
    drop(unseen);
    assert!(!crew.is_busy(), "{id} rests, and nothing waits for it");

    let (_, dropped) = host.start_order(order("dropped")).unwrap();
    tokio::select! {
        _ = dropped => panic!("it hangs"),
        () = running(1) => {}
    }
    soon(async {
        while crew.is_busy() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await;

    let stop = CancellationToken::new();
    let (_, stopped) = host.start_order(Order { stop: stop.clone(), ..order("stopped") }).unwrap();
    let (done, ()) = soon(async {
        tokio::join!(stopped, async {
            running(2).await;
            stop.cancel();
        })
    })
    .await;
    assert_eq!((done.outcome, done.by_person), (TurnOutcome::Interrupted, false));

    let (id, by_person) = host.start_order(order("by the person")).unwrap();
    let (done, ()) = soon(async {
        tokio::join!(by_person, async {
            running(3).await;
            crew.stop(&id);
        })
    })
    .await;
    assert_eq!((done.outcome, done.by_person), (TurnOutcome::Interrupted, true));

    // The words of the person start it again, whatever stopped it before.
    let work = host.go_on(&id, "Go on.", &CancellationToken::new()).unwrap();
    drop(work);
    assert_eq!(stage.model.open_streams.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// 60 at once, past the 16 places and the limit of agents a model may start.
#[tokio::test]
async fn many_work_at_once_without_a_place_of_the_session() {
    let mut stage = Stage::new([]);
    stage.agents.limits = CrewLimits { parallel: 1, depth: 1, total: 1, ask_above: None };
    stage.mode = PermissionMode::Plan;
    let gate = Arc::new(Notify::new());
    stage = stage.with(FakeTool::echo("Wait").reads().waits_for(&gate));
    stage.model.answer_part("task", call(&[("t1", "Wait", "{}")]));
    let (_session, host) = start(&stage);
    let tool = Arc::clone(&stage.tools[0]);
    let all: Vec<_> =
        (0..60).map(|n| tokio::spawn(host.start_order(order(&format!("task {n}"))).unwrap().1)).collect();
    soon(async {
        while tool.count() < 60 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await;
    assert_eq!(host.mode(), PermissionMode::Plan);
    for work in all {
        work.abort();
    }
    soon(host.shared.crew.end(Duration::from_secs(5))).await;
    assert!(!host.shared.crew.is_busy());
}

/// An agent in the project's own folder knows only the files it has read itself, and one whose
/// conversation begins with nothing gets no empty part, which some providers refuse.
#[tokio::test]
async fn an_order_in_the_project_has_a_journal_of_its_own() {
    let stage = Stage::new([say("ok")]);
    let (_session, host) = start(&stage);
    let same = Place { purse: Some(Meter::new(Limits::default(), Spent::default())), ..host.place.clone() };
    let own = Order { place: Some(same), opening: Some(String::new()), ..order("look around") };
    let (id, work) = host.start_order(own).unwrap();
    soon(work).await;
    assert!(stage.files.agents.lock().unwrap().contains(&Some(id)));
    let first = stage.requests()[0].messages[0].clone();
    assert_eq!((first.parts.len(), first.plain_text().as_str()), (1, "look around"));
}

/// What the program runs by itself is asked about like a call of a model.
#[cfg(unix)]
#[tokio::test]
async fn a_hook_can_stop_a_command_of_the_program() {
    let mut stage = Stage::new([]);
    let guard = r#"grep -q '"command":"make deploy"' && { echo 'Not on a Friday.' >&2; exit 2; }; exit 0"#;
    stage.hooks.env = vec![("PATH".into(), "/usr/bin:/bin".into())];
    stage.hooks.list = vec![crate::Hook {
        event: "PreToolUse".into(),
        matcher: Some("Bash".into()),
        condition: None,
        action: crate::HookAction::Command(Arc::new(support::Line(guard.into()))),
        timeout: None,
        in_background: false,
        wakes: false,
        must_work: false,
        once: false,
        status: None,
        env: Vec::new(),
        hint: None,
        is_own: true,
        may_allow: true,
    }];
    let folder = tempfile::tempdir().unwrap();
    stage.cwd = folder.path().to_owned();
    let (_session, host) = start(&stage);
    let ask =
        async |command: &str| host.guard_command(command, folder.path(), &CancellationToken::new()).await;
    assert_eq!(ask("make test").await, Ok(()));
    assert_eq!(ask("make deploy").await, Err("A hook blocked this call: Not on a Friday.".into()));
}
