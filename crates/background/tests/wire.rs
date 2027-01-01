//! Both ends of the wire, over a real socket. The tests ask a second process to connect, because
//! nothing that a session started may come in, and here the test itself is the session.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use blinkcode_background::{Audience, Behind, Connection, Guest, Heard, Neighbor, ask, door::Door, serve};
use blinkcode_protocol::{
    Access, Command, Decision, Event, EventBody, Message, Opened, PermissionMode, PlanAnswer, Role,
    RuleScope, ToolCall,
};
use tokio::{io::AsyncWriteExt, time::timeout};

const HANGS: Duration = Duration::from_secs(60);

/// A session that is only what it recorded and what it was told.
#[derive(Default)]
struct Record {
    events: Mutex<Vec<Event>>,
    heard: Mutex<Vec<(Command, u32)>>,
    guests: Mutex<Vec<String>>,
    /// Ends as soon as it was taken back.
    ends: Mutex<Option<Arc<Audience>>>,
}

struct Stage {
    record: Arc<Record>,
    audience: Arc<Audience>,
    path: PathBuf,
    _serving: tokio::task::JoinHandle<()>,
    _folder: tempfile::TempDir,
}

impl Behind for Record {
    fn opened(&self) -> Opened {
        Opened {
            session: String::new(),
            id: "0198-a".into(),
            model: "m".into(),
            effort: None,
            permission_mode: PermissionMode::Default,
            modes: Vec::new(),
            tools: vec!["Read".into()],
            notes: vec![],
            waiting: vec![],
        }
    }

    fn may_spend(&self) -> f64 {
        7.5
    }

    fn recorded(&self, after: u64, upto: u64) -> Result<Vec<Event>, String> {
        let events = self.events.lock().unwrap();
        if events.iter().any(|event| matches!(&event.body, EventBody::Notice { text } if text == "broken")) {
            return Err("the disk is gone".into());
        }
        Ok(events.iter().filter(|event| event.seq > after && event.seq <= upto).cloned().collect())
    }

    fn hear(&self, command: Command, from: &Guest) {
        self.heard.lock().unwrap().push((command, from.process));
    }

    fn end(&self, guest: &Guest) {
        self.guests.lock().unwrap().push(format!("end {}", guest.process));
    }

    fn take_back(&self, _: &Guest, answer: blinkcode_background::Answer) {
        answer(Ok(serde_json::json!({"id": "0198-a"})));
        if let Some(audience) = self.ends.lock().unwrap().take() {
            audience.end();
        }
        self.guests.lock().unwrap().push("taken".into());
    }

    fn came(&self, guest: &Guest) {
        self.guests.lock().unwrap().push(format!("came {}", guest.process));
    }

    fn went(&self, guest: &Guest) {
        self.guests.lock().unwrap().push(format!("went {}", guest.process));
    }
}

impl Stage {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("run/a");
        let (record, audience) = (Arc::new(Record::default()), Arc::new(Audience::default()));
        let door = Door::open(&path).await.unwrap();
        let serving = tokio::spawn(serve(door, Arc::clone(&audience), record.clone()));
        Self { record, audience, path, _serving: serving, _folder: folder }
    }

    fn tell(&self, seq: u64, body: EventBody) {
        let event = Event { seq, at: seq, agent_id: None, body };
        if event.body.is_recorded() {
            self.record.events.lock().unwrap().push(event.clone());
        }
        self.audience.tell(&event);
    }

    async fn join(&self, after: u64) -> Connection {
        let joined = timeout(HANGS, Connection::join(&self.path, "0198-a", after)).await.unwrap();
        joined.unwrap().expect("somebody is there").expect("we may come in")
    }

    /// Waits until the session was told so many things.
    async fn heard(&self, times: usize) -> Vec<Command> {
        let look = async {
            while self.record.heard.lock().unwrap().len() < times {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        };
        timeout(HANGS, look).await.expect("it was told");
        self.record.heard.lock().unwrap().iter().map(|(command, _)| command.clone()).collect()
    }
}

fn note(n: u64) -> EventBody {
    EventBody::Notice { text: format!("note {n}") }
}

fn text(text: &str) -> EventBody {
    EventBody::TextDelta { text: text.into() }
}

fn asked(request_id: &str, rule: &str) -> EventBody {
    EventBody::PermissionRequested {
        request_id: request_id.into(),
        call: ToolCall { id: "c".into(), name: "Bash".into(), arguments: "{}".into() },
        access: Access::None,
        reason: "why".into(),
        suggested_rule: Some(rule.into()),
        destructive: false,
        by_mode: false,
    }
}

async fn event(connection: &mut Connection) -> Event {
    match timeout(HANGS, connection.next()).await.expect("something comes") {
        Some(Heard::Event(event)) => *event,
        other => panic!("no event, but {other:?}"),
    }
}

async fn refusal(connection: &mut Connection) -> String {
    loop {
        match timeout(HANGS, connection.next()).await.expect("something comes") {
            Some(Heard::Refused(why)) => return why,
            Some(Heard::Event(_)) => {}
            other => panic!("no refusal, but {other:?}"),
        }
    }
}

/// F-0262: whoever joins sees what was recorded, what is on its way, and all that comes, each once.
#[tokio::test]
async fn whoever_joins_in_the_middle_misses_nothing() {
    let stage = Stage::new().await;
    (1..=5).for_each(|n| stage.tell(n, note(n)));
    stage.tell(5, text("Hel"));
    stage.tell(5, text("lo"));
    let mut late = stage.join(3).await;
    assert_eq!((late.opened.id.as_str(), late.opened.model.as_str()), ("0198-a", "m"));
    for body in [note(4), note(5), text("Hello")] {
        assert_eq!(event(&mut late).await.body, body);
    }
    stage.tell(5, text(" you"));
    let message = Message { role: Role::Assistant, parts: vec![] };
    stage.tell(6, EventBody::MessageAdded { message });
    assert_eq!(event(&mut late).await.body, text(" you"));
    assert_eq!(event(&mut late).await.seq, 6);

    // A second one doesn't disturb the first, and is told of its own.
    let mut second = stage.join(6).await;
    stage.tell(7, note(7));
    assert_eq!((event(&mut late).await.seq, event(&mut second).await.seq), (7, 7));
    let me = std::process::id();
    let said = Command::Prompt { parts: vec![] };
    second.send(said.clone());
    stage.heard(1).await;
    assert_eq!(*stage.record.heard.lock().unwrap(), [(said, me)], "the system says who it was");

    // One goes, and the session and the other go on. The end is told as an end.
    drop(second);
    let gone = async {
        while stage.record.guests.lock().unwrap().len() < 3 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    timeout(HANGS, gone).await.unwrap();
    assert_eq!(
        *stage.record.guests.lock().unwrap(),
        [format!("came {me}"), format!("came {me}"), format!("went {me}")]
    );
    stage.tell(8, note(8));
    stage.audience.end();
    assert_eq!(event(&mut late).await.seq, 8);
    assert!(matches!(timeout(HANGS, late.next()).await.unwrap(), Some(Heard::Over)));
}

/// An answer counts for the question it names and for no other, and nobody outside changes what
/// the session may do.
#[tokio::test]
async fn an_answer_names_its_question_and_changes_no_settings() {
    let stage = Stage::new().await;
    stage.tell(1, asked("1", "Bash(ls)"));
    let mut guest = stage.join(0).await;
    assert_eq!(event(&mut guest).await.seq, 1);
    let always = |rule: &str, scope| Command::Permission {
        request_id: "1".into(),
        decision: Decision::AllowAlways { rule: rule.into(), scope },
    };
    let yes =
        |request_id: &str| Command::Permission { request_id: request_id.into(), decision: Decision::Allow };
    let refused = [
        (yes("2"), "any more"),
        (always("Bash", RuleScope::Session), "while it runs in the background"),
        (always("Bash(ls)", RuleScope::User), "while it runs in the background"),
        (Command::SetPermissionMode { mode: PermissionMode::AcceptEdits }, "while it runs in the background"),
        (Command::SetModel { model: "x".into() }, "while it runs in the background"),
        (Command::Answer { request_id: "7".into(), answers: vec![] }, "any more"),
        (Command::Shutdown, "while it runs in the background"),
    ];
    for (command, words) in refused {
        guest.send(command.clone());
        let why = refusal(&mut guest).await;
        assert!(why.contains(words), "{command:?}: {why}");
    }
    guest.send(always("Bash(ls)", RuleScope::Session));
    assert_eq!(stage.heard(1).await, [always("Bash(ls)", RuleScope::Session)]);

    // It was answered. A second yes is for nothing.
    stage.tell(
        2,
        EventBody::PermissionResolved { request_id: "1".into(), allowed: true, by: "person".into() },
    );
    guest.send(yes("1"));
    assert!(refusal(&mut guest).await.contains("any more"));

    stage.tell(3, EventBody::PlanProposed { request_id: "3".into(), plan: "all".into() });
    let approve = |mode| Command::AnswerPlan {
        request_id: "3".into(),
        answer: PlanAnswer::Approve { mode, plan: None },
    };
    for mode in [PermissionMode::Bypass, PermissionMode::Auto, PermissionMode::DontAsk, PermissionMode::Plan]
    {
        guest.send(approve(mode));
        assert!(refusal(&mut guest).await.contains("while it runs in the background"), "{mode:?}");
    }
    // Whoever leaves says neither yes nor no. The question stays for the others.
    let other = stage.join(3).await;
    drop(other);
    guest.send(approve(PermissionMode::AcceptEdits));
    assert_eq!(stage.heard(2).await[1], approve(PermissionMode::AcceptEdits));
    // To look at what it did changes nothing. To take it back does.
    let looks = [Command::CountRewinds { prompts: vec![1] }, Command::DiffTurn { from: 1, until: None }];
    looks.iter().for_each(|look| guest.send(look.clone()));
    assert_eq!(stage.heard(4).await[2..], looks);
    guest.send(Command::PlanRewind { to_event: Some(1) });
    assert!(refusal(&mut guest).await.contains("while it runs in the background"));
}

/// A past that can't be read is said, and is no empty past. One that hangs doesn't hold up anybody.
#[tokio::test]
async fn whoever_joins_hears_when_the_past_is_missing() {
    let stage = Stage::new().await;
    stage.tell(1, EventBody::Notice { text: "broken".into() });
    let joined = timeout(HANGS, Connection::join(&stage.path, "0198-a", 0)).await.unwrap().unwrap();
    let why = joined.expect("somebody is there").err().expect("it can't be joined");
    assert!(why.contains("can't be read: the disk is gone"), "{why}");

    let silent = stage.path.with_file_name("silent");
    let _nobody_reads = tokio::net::UnixListener::bind(&silent).unwrap();
    let joined = timeout(HANGS, Connection::join(&silent, "0198-a", 0)).await.unwrap().unwrap();
    assert!(joined.unwrap().err().unwrap().contains("doesn't answer"));
}

/// What the process knew arrives, also when the session ends right after it, and its end is heard after that.
#[tokio::test]
async fn whoever_takes_it_back_gets_all_it_knew() {
    let stage = Stage::new().await;
    let mut guest = stage.join(0).await;
    guest.take_back();
    (1..=300).for_each(|n| stage.tell(n, note(n)));
    let mut handed = None;
    let mut seen = 0;
    loop {
        match timeout(HANGS, guest.next()).await.unwrap() {
            Some(Heard::Event(_)) => seen += 1,
            Some(Heard::HandedOver(what)) => {
                handed = Some(what);
                stage.audience.end();
            }
            Some(Heard::Over) => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((handed.unwrap()["id"].as_str(), seen), (Some("0198-a"), 300));
    let went = || stage.record.guests.lock().unwrap().iter().any(|said| said.starts_with("went"));
    let heard = async {
        while !went() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    timeout(HANGS, heard).await.expect("the session hears that the guest is gone");
}

/// The end never overtakes it: then nobody would have what the process knew.
#[tokio::test(flavor = "multi_thread")]
async fn the_end_comes_after_the_answer() {
    for round in 0..200 {
        let stage = Stage::new().await;
        *stage.record.ends.lock().unwrap() = Some(Arc::clone(&stage.audience));
        let mut guest = stage.join(0).await;
        guest.take_back();
        let heard = timeout(HANGS, guest.next()).await.unwrap();
        assert!(matches!(heard, Some(Heard::HandedOver(_))), "{round}: {heard:?}");
        assert!(matches!(timeout(HANGS, guest.next()).await.unwrap(), Some(Heard::Over)));
    }
}

/// Whatever comes in through the socket, the session stands. A line that can't be read is refused
/// and not repeated, because it could hold a secret.
#[tokio::test]
async fn a_strange_line_is_refused_without_repeating_it() {
    let stage = Stage::new().await;
    let talk = async |lines: &str| {
        let mut stream = tokio::net::UnixStream::connect(&stage.path).await.unwrap();
        stream.write_all(lines.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();
        let mut said = String::new();
        let read = tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut said);
        timeout(HANGS, read).await.unwrap().unwrap();
        said
    };
    let hello = r#"{"type":"hello","version":1}"#;
    let said = talk(&format!("{hello}\n\n{{\"type\":\"plums\",\"key\":\"sk-1234\"}}\nnot json\n")).await;
    let lines: Vec<serde_json::Value> =
        said.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!((lines.len(), &lines[0]["can"][0]), (3, &"attach".into()), "{said}");
    assert!(
        lines[1]["type"] == "refused" && lines[2]["type"] == "refused" && !said.contains("sk-1234"),
        "{said}"
    );
    for (line, words) in [
        (r#"{"type":"attach","session":"a","id":"0198-a"}"#.to_owned(), "hello"),
        (r#"{"type":"hello","version":9}"#.to_owned(), "version 1"),
        (format!("{hello}\n{}", r#"{"type":"attach","session":"a","id":"0199-b"}"#), "session 0198-a"),
        (format!("{hello}\n{}", r#"{"type":"send","session":"a","command":{"type":"interrupt"}}"#), "joined"),
        (format!("{hello}\n{}", r#"{"type":"close","session":"a"}"#), "joined"),
        (format!("{hello}\n{}", r#"{"type":"take_back","session":"a"}"#), "joined"),
        (format!("{hello}\n{}", r#"{"type":"open","session":"a","cwd":"/"}"#), "No session is opened"),
    ] {
        let said = talk(&(line + "\n")).await;
        assert!(said.lines().last().unwrap().contains(words), "{words}: {said}");
    }
    assert_eq!(ask(&stage.path).await, Neighbor::Works { may_spend_usd: 7.5 });
    assert_eq!(ask(&stage.path.with_file_name("b")).await, Neighbor::Nobody);
    assert!(stage.record.heard.lock().unwrap().is_empty() && stage.record.guests.lock().unwrap().is_empty());
    let nobody = Connection::join(&stage.path.with_file_name("b"), "0198-a", 0).await.unwrap();
    assert!(nobody.is_none());
}

/// One that doesn't read is let go, and the session went on meanwhile. Nobody notices: what comes next goes on from
/// there, each once, and an answer that is on its way isn't shown twice.
#[tokio::test]
async fn a_screen_that_hangs_goes_on_from_there() {
    let stage = Stage::new().await;
    let mut slow = stage.join(0).await;
    stage.tell(0, text("Hel"));
    assert_eq!(event(&mut slow).await.body, text("Hel"));
    let last = 60_000;
    for n in 1..=last {
        // An agent of its own, so that the answer stays on its way.
        let note = Event { seq: n, at: n, agent_id: Some("a1".into()), body: note(n) };
        stage.record.events.lock().unwrap().push(note.clone());
        stage.audience.tell(&note);
        if n % 256 == 0 {
            tokio::task::yield_now().await;
        }
    }
    stage.tell(last, text("lo"));
    let mut said = String::new();
    let mut seen = 0;
    while seen < last || said != "lo" {
        let event = event(&mut slow).await;
        match event.body {
            EventBody::TextDelta { text } => said.push_str(&text),
            _ => {
                assert_eq!(event.seq, seen + 1, "in order and without a gap");
                seen = event.seq;
            }
        }
    }
    let came = || stage.record.guests.lock().unwrap().iter().filter(|who| who.starts_with("came")).count();
    assert!(came() > 1, "it was let go");
    // What it says now arrives, and the end is the end.
    slow.send(Command::Interrupt);
    assert_eq!(stage.heard(1).await, [Command::Interrupt]);
    stage.audience.end();
    assert!(matches!(timeout(HANGS, slow.next()).await.unwrap(), Some(Heard::Over)));
    assert!(timeout(HANGS, slow.next()).await.unwrap().is_none());
}
