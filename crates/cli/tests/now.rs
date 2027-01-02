//! What a person writes while the agent works, in the real program and a real terminal: read at once, changed before it
//! is read, and never lost.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{Answers, Key, Reply, Terminal, look::is_idle};
use serde_json::json;
use support::{person::*, *};

/// It writes a file, so it works and doesn't only wait.
const WORKS: &str = "echo on > it; until [ -e go ]; do sleep 0.02; done; echo it came";
/// Ctrl+Enter, as a terminal with the kitty protocol sends it, and as xterm and tmux do.
const CTRL_ENTER: [&[u8]; 2] = [b"\x1b[13;5u", b"\x1b[27;5;13~"];

/// A command of the agent runs until somebody writes the file `go`.
async fn with_a_command(answers: Answers, replies: &[&str]) -> (Stage, Terminal) {
    let stage = Stage::new([Reply::tool_calls(&[("b", "Bash", json!({"command": WORKS}))])]).await;
    replies.iter().for_each(|text| stage.model.push(Reply::text(text)));
    let terminal =
        open_in(answers, &stage, &["--permission-mode", "acceptEdits", "--allowed-tools", "Bash"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "begin");
    terminal.wait_for("Run         echo").unwrap();
    (stage, terminal)
}

/// Sends it and sees it wait. With text right behind it Enter would be a line break of a paste.
fn sends(terminal: &Terminal, words: &str) {
    say(terminal, words);
    let waits = |screen: &str| screen.lines().any(|row| row.contains(words) && !row.contains('›'));
    terminal.wait_until("it to wait", waits).unwrap();
}

fn modern() -> Answers {
    Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")
}

/// F-0202: the message is read while the command still runs, and its end is told later.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_is_read_while_the_command_goes_on() {
    for (answers, key, name) in [
        (modern(), Some(CTRL_ENTER[0]), "ctrl+enter now"),
        (Answers::cursor(), Some(CTRL_ENTER[1]), "ctrl+x ctrl+s now"),
        (Answers::cursor(), None, "ctrl+x ctrl+s now"),
    ] {
        let (stage, terminal) = with_a_command(answers, &["I use tabs now.", "The command is done."]).await;
        terminal.type_text("use tabs").unwrap();
        terminal.wait_for(name).unwrap();
        match key {
            Some(bytes) => terminal.send(bytes).unwrap(),
            None => {
                terminal.press(Key::Ctrl('x')).unwrap();
                terminal.press(Key::Ctrl('s')).unwrap();
            }
        }
        terminal.wait_for("I use tabs now.").unwrap();
        terminal.wait_for("in the background").unwrap();
        let asked = stage.asked();
        assert_eq!(asked.len(), 2);
        assert_eq!(last_text(&asked[1]), "use tabs");
        assert!(asked[1].to_string().contains("The person sent it to the background"), "{}", asked[1]);
        stage.write("go", "");
        terminal.wait_for("The command is done.").unwrap();
        assert!(
            last_text(&stage.asked()[2]).contains("it came")
                || stage.asked()[2].to_string().contains("bash_")
        );
    }
}

/// A plain Enter is enough when the command only waits, and not when it works.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_only_waits_goes_by_itself() {
    for (command, goes) in [
        ("sleep 600", true),
        ("until [ -e go ]; do sleep 0.1; done", true),
        ("for i in 1 2 3; do echo $i; sleep 300; done", true),
        ("touch made; sleep 600", false),
    ] {
        let stage = Stage::new([Reply::tool_calls(&[("b", "Bash", json!({"command": command}))])]).await;
        stage.model.push(Reply::text("I look at it."));
        let args = ["--permission-mode", "acceptEdits", "--allowed-tools", "Bash"];
        let terminal = open(&stage, &args, &[]);
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        say(&terminal, "begin");
        terminal.wait_for("Run         ").unwrap();
        sends(&terminal, "look at the log");
        if goes {
            terminal.wait_for("I look at it.").unwrap();
            assert!(terminal.screen().contains("in the background"), "{command}: {}", terminal.screen());
        } else {
            tokio::time::sleep(std::time::Duration::from_millis(3_000)).await;
            assert_eq!(stage.asked().len(), 1, "{command}: {}", terminal.screen());
        }
    }
}

/// F-0201: two that wait. The first one is changed, the second one removed, and the model reads what came of it.
#[tokio::test(flavor = "multi_thread")]
async fn what_waits_is_changed_and_removed() {
    let (stage, terminal) = with_a_command(modern(), &["Good."]).await;
    sends(&terminal, "fix the docs");
    sends(&terminal, "delete the tests");
    terminal.press(Key::Up).unwrap();
    terminal.wait_for("enter edit").unwrap();
    terminal.press(Key::Backspace).unwrap();
    terminal.wait_for("Removed").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for_marked("fix the docs").unwrap();
    terminal.type_text(" and the changelog").unwrap();
    terminal.wait_for_marked("fix the docs and the changelog").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Waiting     fix the docs and the changelog").unwrap();
    stage.write("go", "");
    terminal.wait_for("Good.").unwrap();
    assert_eq!(last_text(&stage.asked()[1]), "fix the docs and the changelog");
}

/// TUI-266: the window is closed while something waits. Whoever opens the session again finds it in the prompt, and
/// what was for after the turn is a saved draft.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_window_loses_no_message() {
    let (stage, mut terminal) = with_a_command(modern(), &["Good."]).await;
    sends(&terminal, "and then the docs");
    terminal.type_text("and the changelog last").unwrap();
    terminal.wait_for_marked("and the changelog last").unwrap();
    terminal.press(Key::Tab).unwrap();
    terminal.wait_for("after this turn").unwrap();
    let id = terminal.process_id().unwrap().to_string();
    assert!(std::process::Command::new("kill").args(["-HUP", &id]).status().unwrap().success());
    terminal.wait_for_exit().unwrap();
    let terminal = open(&stage, &["--continue"], &[]);
    terminal.wait_for_marked("and then the docs").unwrap();
    assert_eq!(stage.asked().len(), 1, "nothing goes out by itself");
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.press(Key::Ctrl('s')).unwrap();
    terminal.wait_for_marked("and the changelog last").unwrap();
}

/// An answer that is only written stops where it is. What was written of it stays, and the same turn goes on.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_ends_where_it_is() {
    let long = Reply::text(&"word ".repeat(2_000)).with_pause(std::time::Duration::from_millis(20));
    let stage = Stage::new([long, Reply::text("In short: no.")]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "explain it");
    terminal.wait_for("word word").unwrap();
    terminal.type_text("in one line").unwrap();
    terminal.wait_for_marked("in one line").unwrap();
    terminal.send(CTRL_ENTER[0]).unwrap();
    let screen = terminal.wait_for("In short: no.").unwrap();
    assert!(screen.contains("Cut off to read what you wrote"), "{screen}");
    let asked = stage.asked();
    assert_eq!(asked.len(), 2);
    let messages = asked[1]["messages"].as_array().unwrap();
    let roles: Vec<&str> = messages.iter().map(|message| message["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"]);
    assert!(last_text(&asked[1]).ends_with("in one line"));
}

/// The setting turns Enter and Tab around, and `/config` has it.
#[tokio::test(flavor = "multi_thread")]
async fn enter_waits_when_somebody_wants_that() {
    let (stage, terminal) = with_a_command(modern(), &["First.", "Second."]).await;
    say(&terminal, "/config whileWorking.enter=queue");
    terminal.wait_for("whileWorking.enter is queue").unwrap();
    say(&terminal, "after that the docs");
    terminal.wait_for("after this turn").unwrap();
    stage.write("go", "");
    terminal.wait_for("Second.").unwrap();
    let asked = stage.asked();
    assert!(!asked[1].to_string().contains("after that the docs"));
    assert_eq!(last_text(&asked[2]), "after that the docs");
}

/// Somebody is in the middle of a word when a question comes, and presses Enter for their message. Nobody has said yes.
#[tokio::test(flavor = "multi_thread")]
async fn an_enter_for_a_message_is_no_yes() {
    let gate = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    let stage = Stage::new([]).await;
    let made = stage.project.path().join("made");
    let write = json!({"file_path": &made, "content": "x"});
    stage.model.push(Reply::tool_calls(&[("w", "Write", write)]).waits_at(&gate));
    stage.model.push(Reply::text("I look at the docs."));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "begin");
    terminal.wait_for("esc stop").unwrap();
    terminal.type_text("also check the do").unwrap();
    terminal.wait_for_marked("also check the do").unwrap();
    gate.wait().await;
    terminal.wait_for("Yes, this once").unwrap();
    terminal.type_text("cs").unwrap();
    terminal.wait_for("also check the docs").unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("waits for your answer").unwrap();
    // Longer than a question needs to take an answer.
    tokio::time::sleep(std::time::Duration::from_millis(1_000)).await;
    assert!(!made.exists() && terminal.screen().contains("Yes, this once"), "{}", terminal.screen());
}
