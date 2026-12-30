//! Commands the person runs themselves with `!`, in the real program and with a real shell.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::time::Duration;

use blinkcode_testkit::{Key, Reply, Terminal};
use serde_json::json;
use support::{person::*, *};

fn begin(stage: &Stage) -> Terminal {
    let terminal = open(stage, ASKS, &[]);
    terminal.wait_for("Model    model").unwrap();
    terminal
}

/// Turn the prompt into a command line, and write a command. It isn't run yet.
fn write(terminal: &Terminal, command: &str) {
    terminal.type_text("!").unwrap();
    terminal.wait_for("A command of your own, outside the sandbox").unwrap();
    terminal.type_text(command).unwrap();
    // A long one goes over several rows.
    let start: String = command.chars().take(40).collect();
    terminal.wait_for(&format!("! {start}")).unwrap();
}

fn run(terminal: &Terminal, command: &str) {
    write(terminal, command);
    terminal.press(Key::Enter).unwrap();
}

/// F-0587: it runs at once, without a question and outside the sandbox, what it prints is seen
/// while it still runs, and the next request has the command and its output.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_of_the_person_runs_and_the_agent_knows() {
    let stage = Stage::new([Reply::text("I see it.")]).await;
    let terminal = begin(&stage);
    let outside = tempfile::tempdir().unwrap();
    let (file, go) = (outside.path().join("made"), outside.path().join("go"));
    let command =
        "echo early; until [ -e $GO ]; do sleep 0.02; done; echo it is $((40 + 2)) >$MADE; cat $MADE; exit 3";
    let command = command.replace("$GO", go.to_str().unwrap()).replace("$MADE", file.to_str().unwrap());
    terminal.resize(40, 200).unwrap();
    run(&terminal, &command);
    terminal.wait_until("its first line", |screen| screen.lines().any(|row| row.trim() == "early")).unwrap();
    terminal.wait_for("esc to stop").unwrap();
    std::fs::write(&go, "").unwrap();
    terminal.wait_for("it is 42").unwrap();
    terminal.wait_for("exit 3").unwrap();
    assert!(file.exists(), "it writes where the sandbox wouldn't");
    assert!(stage.asked().is_empty(), "no model was asked");

    say(&terminal, "what was that?");
    terminal.wait_for("I see it.").unwrap();
    let request = stage.asked()[0]["messages"].to_string();
    for part in ["echo early", "it is 42", "exit code 3", "what was that?"] {
        assert!(request.contains(part), "{part} is missing: {request}");
    }
    let screen = terminal.screen();
    assert!(!screen.contains("own-command"), "the words for the model aren't shown\n{screen}");
    assert_eq!(leave(terminal), 0);
}

/// F-0587: a sign of its own, a history of its own, and the way back.
#[tokio::test(flavor = "multi_thread")]
async fn the_prompt_becomes_a_command_line_and_a_prompt_again() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let terminal = begin(&stage);
    say(&terminal, "a prompt");
    terminal.wait_for("Hello.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    run(&terminal, "echo one");
    terminal.wait_for("Ask for anything").unwrap();
    terminal.type_text("!").unwrap();
    terminal.wait_for("A command of your own").unwrap();
    terminal.press(Key::Up).unwrap();
    // Not the prompt, though it was never sent to a shell.
    terminal.wait_until("the last command", |screen| last_line(screen, "! echo one")).unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.wait_for("A command of your own").unwrap();
    terminal.press(Key::Backspace).unwrap();
    terminal.wait_for("Ask for anything").unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.wait_until("the last prompt", |screen| last_line(screen, "› a prompt")).unwrap();
}

/// The prompt itself, below everything that was said.
fn last_line(screen: &str, text: &str) -> bool {
    let is_prompt = |row: &&str| row.trim_start().starts_with(['!', '›']);
    screen.lines().rev().find(is_prompt).is_some_and(|row| row.trim() == text)
}

/// F-0587: Esc stops it with everything it started, also while the agent works, which goes on.
#[tokio::test(flavor = "multi_thread")]
async fn esc_stops_the_command_and_not_the_turn() {
    let slow = Reply::text(&"word ".repeat(150)).with_pause(Duration::from_millis(40));
    let stage = Stage::new([slow]).await;
    let terminal = begin(&stage);
    say(&terminal, "go");
    terminal.wait_for("word word").unwrap();
    run(&terminal, "echo begun; sleep 1000");
    terminal.wait_for("Running echo begun").unwrap();
    terminal.wait_until("its output", |screen| screen.lines().any(|row| row.trim() == "begun")).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("stopped after").unwrap();
    // The turn was not what Esc stopped.
    terminal.wait_until("the end of the turn", |screen| !screen.contains("esc to stop")).unwrap();
    assert!(!terminal.screen().contains("Stopped after"), "{}", terminal.screen());
}

/// F-0588: Tab completes one from what was run before, and from files.
#[tokio::test(flavor = "multi_thread")]
async fn tab_completes_a_command_from_earlier_ones_and_paths() {
    let stage = Stage::new([]).await;
    stage.write("deep/file with space.txt", "found\n");
    let terminal = begin(&stage);
    run(&terminal, "echo hi");
    terminal.wait_for("Ask for anything").unwrap();
    write(&terminal, "ech");
    terminal.press(Key::Tab).unwrap();
    terminal.wait_until("the earlier one", |screen| last_line(screen, "! echo hi")).unwrap();
    // Twice Ctrl+C: the line is emptied, and then it is a prompt again.
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("A command of your own").unwrap();
    terminal.type_text("cat de").unwrap();
    terminal.press(Key::Tab).unwrap();
    terminal.wait_until("the folder", |screen| last_line(screen, "! cat deep/")).unwrap();
    terminal.press(Key::Tab).unwrap();
    terminal.wait_for(r"! cat deep/file\ with\ space.txt").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("found").unwrap();
    assert!(stage.asked().is_empty());
}

/// A program that wants the whole terminal is named before anything hangs.
#[tokio::test(flavor = "multi_thread")]
async fn an_editor_is_named_before_it_hangs() {
    let stage = Stage::new([]).await;
    let terminal = begin(&stage);
    run(&terminal, "vim a.txt");
    terminal.wait_for("vim needs a terminal to itself").unwrap();
    assert!(!terminal.screen().contains("Running"), "{}", terminal.screen());
}

/// The rule against text of others: only what was typed as `!` and sent with Enter runs.
#[tokio::test(flavor = "multi_thread")]
async fn pasted_words_with_a_sign_in_front_are_words() {
    let stage = Stage::new([Reply::text("Good.")]).await;
    let terminal = begin(&stage);
    terminal.paste("!touch made-by-paste").unwrap();
    terminal.wait_for("› !touch made-by-paste").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Good.").unwrap();
    assert!(!stage.project.path().join("made-by-paste").exists());
    assert_eq!(last_text(&stage.asked()[0]).lines().last(), Some("!touch made-by-paste"));
}

/// F-0630: a command of the agent is left to itself, and the turn goes on without it. So does one
/// of the person.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_b_lets_the_turn_go_on_without_a_command() {
    let wait = "until [ -e go ]; do sleep 0.02; done; echo it came";
    let stage = Stage::new([
        Reply::tool_calls(&[("b", "Bash", json!({"command": wait}))]),
        Reply::text("I went on."),
    ])
    .await;
    let terminal = open(&stage, &["--permission-mode", "default", "--allowed-tools", "Bash"], &[]);
    terminal.wait_for("Model    model").unwrap();
    say(&terminal, "go");
    terminal.wait_for("Run      until").unwrap();
    terminal.press(Key::Ctrl('b')).unwrap();
    terminal.wait_for("I went on.").unwrap();
    assert!(!stage.project.path().join("go").exists(), "nobody waited for its end");
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();

    run(&terminal, "until [ -e go ]; do sleep 0.02; done; echo mine");
    terminal.wait_for("ctrl+b to the background").unwrap();
    terminal.press(Key::Ctrl('b')).unwrap();
    terminal
        .wait_until("its row to say so", |screen| {
            screen
                .lines()
                .any(|row| row.contains("echo mine") && row.trim_end().ends_with("in the background"))
        })
        .unwrap();
    terminal.wait_until("nothing to stop", |screen| !screen.contains("esc to stop")).unwrap();
    std::fs::write(stage.project.path().join("go"), "").unwrap();
}
