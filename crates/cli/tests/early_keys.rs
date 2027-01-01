//! Keys that were pressed before anybody could read what is asked. The computer stands still for longer
//! than a question waits, as when it is short of memory, when a laptop wakes up, or on a slow line.
//! However late such keys are handled, they answer nothing.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{process::Command, thread, time::Duration};

use blinkcode_testkit::{
    Answers, Key, Reply, Terminal,
    look::{is_idle, takes_keys},
};
use serde_json::json;
use support::{person::*, *};

/// What the agent wants to do. A yes to any of them leaves a trace that the test can see.
#[derive(Debug, Clone, Copy)]
enum Asks {
    /// The first answer is yes.
    Edit,
    /// It begins on no, and `y` is a yes.
    Outside,
    Plan,
}

impl Asks {
    /// The question on the screen, and nothing pressed yet.
    async fn open(self) -> (Stage, Terminal) {
        let (stage, terminal) = self.start().await;
        say(&terminal, "go");
        terminal.wait_for(self.words()).unwrap();
        (stage, terminal)
    }

    /// It asks as soon as somebody says something.
    async fn start(self) -> (Stage, Terminal) {
        self.start_in(Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15"), &[]).await
    }

    async fn start_in(self, answers: Answers, more: &[&str]) -> (Stage, Terminal) {
        let stage = Stage::new([]).await;
        let made = stage.project.path().join("made");
        let (mode, name, input) = match self {
            Self::Edit => ("default", "Write", json!({"file_path": made, "content": "x"})),
            Self::Outside => {
                let run = json!({"command": "touch made", "unconfined_reason": "the test wants it"});
                ("default", "Bash", run)
            }
            Self::Plan => ("plan", "ExitPlanMode", json!({"plan": "1. Make it."})),
        };
        stage.model.push(Reply::tool_calls(&[("c1", name, input)]));
        stage.model.push(Reply::text("Went on."));
        let terminal = open_in(answers, &stage, &[&["--permission-mode", mode], more].concat(), &[]);
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        (stage, terminal)
    }

    /// They stand on the screen as long as it asks.
    fn words(self) -> &'static str {
        match self {
            Self::Edit => "Yes, this once",
            Self::Outside => "Run this outside the sandbox?",
            Self::Plan => "Yes, and ask",
        }
    }

    /// Whether somebody said yes, and whether it still asks.
    fn state(self, stage: &Stage, terminal: &Terminal) -> (bool, bool) {
        let is_approved = match self {
            Self::Plan => stage.asked().iter().any(|asked| asked.to_string().contains("approved")),
            _ => stage.project.path().join("made").exists(),
        };
        (is_approved, terminal.screen().contains(self.words()))
    }
}

/// Presses `keys` while the program stands still, and says what came of it.
async fn after_a_standstill(asks: Asks, keys: &str) -> (bool, bool) {
    let (stage, terminal) = asks.open().await;
    let id = terminal.process_id().unwrap().to_string();
    let signal = |name: &str| assert!(Command::new("kill").args([name, &id]).status().unwrap().success());
    signal("-STOP");
    terminal.send(keys.as_bytes()).unwrap();
    thread::sleep(Duration::from_millis(900));
    signal("-CONT");
    // Long enough to handle the keys, and for a yes to be carried out.
    thread::sleep(Duration::from_millis(1_500));
    asks.state(&stage, &terminal)
}

/// Presses `keys` while the line hangs. The program goes on and asks, and nobody can see it yet.
async fn while_the_line_hangs(asks: Asks, keys: &str) -> (bool, bool) {
    let (stage, terminal) = asks.start().await;
    terminal.type_text("go").unwrap();
    terminal.wait_for_marked("go").unwrap();
    {
        let _hangs = terminal.stop_reading();
        terminal.press(Key::Enter).unwrap();
        // The model has answered, the question is written, and more than its time has passed.
        thread::sleep(Duration::from_millis(2_500));
        // What was pressed meanwhile arrives first, because the terminal shows and answers nothing
        // before the line goes on.
        terminal.send(keys.as_bytes()).unwrap();
    }
    // Without it nothing could be answered, and that would be another fault than the one that is looked for here.
    terminal.wait_for(asks.words()).unwrap_or_else(|why| panic!("{asks:?} {keys:?}: it never asked. {why}"));
    thread::sleep(Duration::from_millis(1_500));
    asks.state(&stage, &terminal)
}

/// TUI-259: a key alone, several in one lump as a slow line brings them, and a paste with a line break,
/// marked and unmarked.
#[test]
fn keys_from_before_a_standstill_answer_nothing() {
    nothing_answers(after_a_standstill);
}

/// TUI-259: the same keys on a line that hangs, so that they were pressed before anybody saw a question.
#[test]
fn keys_from_a_line_that_hangs_answer_nothing() {
    nothing_answers(while_the_line_hangs);
}

fn nothing_answers<F: Future<Output = (bool, bool)> + 'static>(press: fn(Asks, &'static str) -> F) {
    let paste = "\x1b[200~1\ny\n\x1b[201~";
    let mut wrong = Vec::new();
    for asks in [Asks::Edit, Asks::Outside, Asks::Plan] {
        // Each has threads of its own: waiting for a terminal would hold up the model of the others.
        let one = |keys: &'static str| {
            thread::spawn(move || {
                let runtime = tokio::runtime::Runtime::new().unwrap();
                (keys, runtime.block_on(press(asks, keys)))
            })
        };
        let all = ["\r", "1", "y", "1\r", "y\r", "\x1b[A\r", "go on\r", "1\ny\n", paste].map(one);
        for (keys, (is_approved, still_asks)) in all.map(|case| case.join().unwrap()) {
            if is_approved || !still_asks {
                wrong.push(format!("{asks:?} {keys:?}: approved {is_approved}, still asks {still_asks}"));
            }
        }
    }
    assert!(wrong.is_empty(), "answered by a key from before: {wrong:#?}");
}

/// The other side: what is pressed once the question can be read does what it says.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn keys_that_come_in_time_still_answer() {
    for (asks, key) in [(Asks::Edit, "\r"), (Asks::Outside, "y"), (Asks::Plan, "1")] {
        let (stage, terminal) = asks.open().await;
        let is_marked = |screen: &str| takes_keys(screen);
        terminal.wait_until("the question to take an answer", is_marked).unwrap();
        terminal.send(key.as_bytes()).unwrap();
        terminal.wait_for("Went on.").unwrap();
        assert!(asks.state(&stage, &terminal).0, "{asks:?} {key:?}: {}", terminal.screen());
        terminal.press(Key::Ctrl('c')).unwrap();
    }
}

/// Whatever the terminal says about itself, and however late, a question in it can be answered.
#[test]
fn a_question_can_be_answered_in_every_terminal() {
    let modern = || Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15");
    let terminals: [(&str, Answers, &[&str]); 6] = [
        ("says nothing", Answers::none(), &[]),
        ("says only where the cursor is", Answers::cursor(), &[]),
        ("on a slow line", modern().after(Duration::from_millis(400)), &[]),
        ("loses answers", modern().losing_places(), &[]),
        ("keeps its own scrollback", modern(), &["--inline"]),
        ("keeps it and says nothing", Answers::none(), &["--inline"]),
    ];
    let all = terminals.map(|(name, answers, more)| {
        thread::spawn(move || {
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let (stage, terminal) = Asks::Edit.start_in(answers, more).await;
                say(&terminal, "go");
                terminal.wait_for(Asks::Edit.words()).unwrap();
                // While the terminal is being asked, so that it is asked again in the new size.
                terminal.resize(30, 90).unwrap();
                let is_marked = |screen: &str| takes_keys(screen);
                terminal.wait_until(&format!("the terminal that {name} to be ready"), is_marked).unwrap();
                terminal.press(Key::Enter).unwrap();
                terminal.wait_for("Went on.").unwrap();
                assert!(Asks::Edit.state(&stage, &terminal).0, "{name}: {}", terminal.screen());
            });
        })
    });
    all.into_iter().for_each(|one| one.join().unwrap());
}
