//! Small things that somebody does every day, in the real program.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{Key, Reply, Terminal};
use serde_json::{Value, json};
use support::{person::*, *};

/// F-0613: a sentence over three rows is one line in the clipboard, and code keeps its margin and has
/// no signs of ours.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn marked_text_is_copied_as_it_was_written() {
    let long = format!("Begin {}end.", "with a sentence that needs more than one row ".repeat(5));
    let code = "fn main() {\n    println!(\"hi\");\n}";
    let stage = Stage::new([Reply::text(&format!("{long}\n\n```rust\n{code}\n```\n\nDone."))]).await;
    let ssh = [("SSH_CONNECTION", "1 2 3 4"), ("SSH_TTY", "/dev/pts/1")];
    let terminal = open(&stage, ASKS, &ssh);
    terminal.wait_for("Asks first").unwrap();
    say(&terminal, "go");
    terminal.wait_for("Done.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    assert!(!terminal.screen().lines().any(|row| row.contains("Begin") && row.contains("end.")));
    mark(&terminal, "Begin", "end.");
    assert_eq!(copied(&terminal), long);
    mark(&terminal, "fn main", "Done.");
    terminal.wait_until("the code in the clipboard", |_| copied(&terminal) != long).unwrap();
    assert_eq!(copied(&terminal), format!("{code}\n\nDone."));
}

/// F-0617: one row says that it thought, with the end of it. All of it is there when somebody opens it.
#[tokio::test(flavor = "multi_thread")]
async fn thoughts_are_folded_until_somebody_opens_them() {
    let piece = |delta: Value| json!({"choices": [{"index": 0, "delta": delta}]});
    let thought = format!("The bridge is older than the road.\n\n{}", "Two ways lead there. ".repeat(8));
    let reply = Reply::chunks(vec![
        piece(json!({"reasoning_content": thought})),
        piece(json!({"content": "Take the bridge."})),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
    ]);
    let stage = Stage::new([reply]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Asks first").unwrap();
    say(&terminal, "which way?");
    let screen = terminal.wait_for("Take the bridge.").unwrap();
    assert!(screen.contains("Thought") && !screen.contains("older than"), "{screen}");
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    terminal.press(Key::Ctrl('o')).unwrap();
    go_up_to(&terminal, "Thought");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("The bridge is older than the road.").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("it to be folded", |screen| !screen.contains("older than")).unwrap();
}

/// F-0659: a whole piece of work with a question, for a screen reader. Every state has its words, and
/// what was written once is never touched again. On Windows the console adds codes of its own.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn the_plain_screen_only_adds_lines_of_words() {
    let run = Reply::tool_calls(&[("c1", "Bash", json!({"command": "echo made > made"}))]);
    let stage = Stage::new([run, Reply::text("It is made.")]).await;
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    terminal.type_text("make it\r").unwrap();
    terminal.wait_for("Type yes to allow it once").unwrap();
    // Nobody can have read it before that.
    std::thread::sleep(std::time::Duration::from_millis(600));
    terminal.type_text("yes\r").unwrap();
    terminal.wait_for("It is made.").unwrap();
    terminal.type_text("/exit\r").unwrap();
    let mut terminal = terminal;
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    assert!(stage.project.path().join("made").exists());
    let raw = String::from_utf8(terminal.raw_output()).unwrap();
    assert!(!raw.contains('\x1b') && !raw.contains('\x08'), "{raw:?}");
    assert!(!raw.replace("\r\n", "\n").contains('\r'), "nothing goes back to the start of a line: {raw:?}");
    let signs: Vec<char> = raw.chars().filter(|sign| "─━│┃╭╮╰╯▍▌█●○◐✓✗▸›·".contains(*sign)).collect();
    assert!(signs.is_empty(), "{signs:?} in {raw}");
}

/// Alt with a letter, as a terminal says it that can tell it from Esc.
fn alt(terminal: &Terminal, letter: char) {
    terminal.send(format!("\x1b[{};3u", letter as u32).as_bytes()).unwrap();
}

/// F-0634: from wherever one is, and one press alone stops nobody. The session goes on.
#[tokio::test(flavor = "multi_thread")]
async fn all_agents_are_stopped_with_one_key_pressed_twice() {
    let stage = Stage::new([]).await;
    let parts = ["the parser", "the printer", "the reader"];
    let calls: Vec<_> = parts
        .iter()
        .map(|part| {
            let task =
                json!({"description": part, "prompt": format!("Work on {part}."), "run_in_background": true});
            (*part, "Task", task)
        })
        .collect();
    stage.model.push(Reply::tool_calls(&calls));
    for part in parts {
        let long = Reply::text(&"word ".repeat(2_000)).with_pause(std::time::Duration::from_millis(50));
        stage.model.answer_to(&format!("Work on {part}."), long);
    }
    stage.model.push(Reply::text("All are at work."));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Asks first").unwrap();
    say(&terminal, "go");
    terminal.wait_for("All are at work.").unwrap();
    terminal.wait_for("3 agents").unwrap();
    terminal.type_text("my draft").unwrap();
    terminal.wait_for("› my draft").unwrap();
    alt(&terminal, 'x');
    let screen = terminal.wait_for("alt+x again stops 3 agents").unwrap();
    assert!(screen.contains("› my draft"), "{screen}");
    alt(&terminal, 'x');
    let foot = |screen: &str| screen.lines().rev().find(|row| row.contains("Asks first")).map(str::to_owned);
    terminal
        .wait_until("nobody to be at work", |screen| foot(screen).is_some_and(|row| !row.contains("agent")))
        .unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    stage.model.push(Reply::text("I am still here."));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("I am still here.").unwrap();
}

/// F-0629: the steps stand above the prompt with their state, fold to one row in a small window, and go
/// again with the same key.
#[tokio::test(flavor = "multi_thread")]
async fn the_steps_are_shown_and_hidden_with_a_key() {
    let todo = |text: &str, status: &str| json!({"content": text, "status": status});
    let todos = json!({"todos": [todo("Read the code", "completed"), todo("Write it", "in_progress"),
        todo("Test it", "pending")]});
    // Long enough that the list in the conversation is out of sight.
    let long: String = (1..=60).map(|line| format!("- line {line}\n")).collect();
    let stage = Stage::new([Reply::tool_calls(&[("t", "TodoWrite", todos)]), Reply::text(&long)]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Asks first").unwrap();
    say(&terminal, "go");
    terminal.wait_for("line 60").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    assert!(!terminal.screen().contains("Write it"));
    alt(&terminal, 's');
    let screen = terminal.wait_for("○ Test it").unwrap();
    assert!(screen.contains("✓ Read the code") && screen.contains("▸ Write it"), "{screen}");
    terminal.resize(14, 60).unwrap();
    let screen = terminal.wait_for("1 of 3 done   Write it").unwrap();
    assert!(!screen.contains("Test it"), "{screen}");
    terminal.resize(40, 100).unwrap();
    terminal.wait_for("○ Test it").unwrap();
    alt(&terminal, 's');
    terminal.wait_until("the steps to go", |screen| !screen.contains("Test it")).unwrap();
}
