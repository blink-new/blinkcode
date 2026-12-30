//! Several sessions open in one window: one is on the screen, and the others go on beside it.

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

/// A command, and the screen it leads to.
fn command(terminal: &Terminal, text: &str) {
    say(terminal, text);
    terminal.wait_until("the command to be taken", |screen| !screen.contains(&format!("› {text}"))).unwrap();
}

/// F-0638: the one that is left goes on, says so when it is done, and is there with one key. The
/// draft of the other one is there again after Esc.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_goes_on_while_another_one_is_on_the_screen() {
    let stage = Stage::new([]).await;
    let slow = Reply::text(&"word ".repeat(60)).with_pause(Duration::from_millis(40));
    stage.model.answer_to("count the words", slow);
    stage.model.answer_to("something else", Reply::text("A small thing."));
    let terminal = begin(&stage);
    say(&terminal, "count the words");
    terminal.wait_for("word word").unwrap();
    command(&terminal, "/new");
    terminal.wait_until("an empty session", |screen| !screen.contains("word word")).unwrap();
    terminal.wait_for("1 at work").unwrap();
    say(&terminal, "something else");
    terminal.wait_for("A small thing.").unwrap();
    terminal.type_text("a draft of mine").unwrap();
    // Both can be seen in one list, and the first one is still at work or has just ended.
    terminal.wait_for("count the words is done. ctrl+n goes there").unwrap();
    terminal.wait_for("1 done, ctrl+n").unwrap();

    terminal.press(Key::Ctrl('n')).unwrap();
    terminal.wait_for("word word").unwrap();
    terminal.wait_for("esc goes back to something else").unwrap();
    assert!(!terminal.screen().contains("a draft of mine"), "{}", terminal.screen());
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("› a draft of mine").unwrap();
    assert!(terminal.screen().contains("A small thing."), "{}", terminal.screen());
    assert!(!terminal.screen().contains("1 done"), "somebody has looked: {}", terminal.screen());
}

/// F-0635: all of them in one list. One that needs an answer moves to the top, and its question is
/// answered from there without losing anything.
#[tokio::test(flavor = "multi_thread")]
async fn who_needs_an_answer_is_at_the_top_of_the_list() {
    let stage = Stage::new([]).await;
    let path = stage.project.path().join("made.txt");
    let write = Reply::tool_calls(&[("w", "Write", json!({"file_path": path, "content": "x"}))]);
    let gate = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    stage.model.answer_to("make a file", write.waits_at(&gate));
    stage
        .model
        .answer_to("wait for me", Reply::text(&"slow ".repeat(400)).with_pause(Duration::from_millis(50)));
    let terminal = begin(&stage);
    say(&terminal, "make a file");
    terminal.wait_for("esc to stop").unwrap();
    command(&terminal, "/new");
    say(&terminal, "wait for me");
    terminal.wait_for("slow slow").unwrap();
    command(&terminal, "/new");
    terminal.wait_for("Ask for anything").unwrap();
    terminal.type_text("my draft").unwrap();
    terminal.press(Key::Ctrl('t')).unwrap();
    terminal.wait_for("2 working").unwrap();
    gate.wait().await;
    let row = |screen: &str, words: &str| screen.lines().position(|row| row.contains(words));
    terminal
        .wait_until("the one that asks to be first", |screen| {
            let (needs, asks) = (row(screen, "Needs you"), row(screen, "make a file"));
            let (works, slow) = (row(screen, "Working"), row(screen, "wait for me"));
            needs.is_some() && needs < asks && asks < works && works < slow
        })
        .unwrap();
    // The mark stayed on what it was on, which is no longer the first row.
    terminal.press(Key::Up).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("› 1  Yes").unwrap();
    assert!(!path.exists());
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("the file", |_| path.exists()).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("› my draft").unwrap();
    // Going there and back stopped nobody.
    terminal.wait_for("at work").unwrap();
}
