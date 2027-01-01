//! The mouse in the real program: whatever the keys can choose can be clicked.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{thread, time::Duration};

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{is_chosen, is_idle},
};
use serde_json::json;
use support::{person::*, *};

fn turn_ends(terminal: &Terminal) {
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
}

/// A person takes longer than this between two clicks that aren't one gesture.
fn a_moment() {
    thread::sleep(Duration::from_millis(600));
}

/// F-0656: through every screen with the mouse, the way the test of F-0650 goes with the keys.
#[tokio::test(flavor = "multi_thread")]
async fn every_screen_can_be_clicked_through() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    let edit = |id: &str, old: &str, new: &str| {
        Reply::tool_calls(&[(id, "Edit", json!({"file_path": path, "old_string": old, "new_string": new}))])
    };
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();

    // The words of the last row open their lists, and a click takes a row of a list.
    click(&terminal, "Ask first");
    terminal.wait_for_marked("Ask first").unwrap();
    click(&terminal, if cfg!(windows) { "Edits project files" } else { "asks to read elsewhere" });
    terminal.wait_for("+  Accept edits on").unwrap();
    click(&terminal, "+  Accept edits on");
    terminal.wait_for("Asks before edits").unwrap();
    click(&terminal, "Asks before edits");
    terminal.wait_for("?  Ask first on").unwrap();
    terminal.type_text("/us").unwrap();
    terminal.wait_for("/usage").unwrap();
    click(&terminal, "/usage");
    terminal.wait_for("This session").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();

    // A question of the model: tabs and answers, one click each.
    let option = |label: &str| json!({"label": label, "description": ""});
    let question = |header: &str, a: &str, b: &str| json!({"question": format!("Which {header}?"), "header": header, "options": [option(a), option(b)]});
    let questions = json!([question("base", "Postgres", "SQLite"), question("style", "Round", "Square")]);
    stage.model.push(Reply::tool_calls(&[("q", "AskUserQuestion", json!({"questions": questions}))]));
    stage.model.push(Reply::text("Square it is."));
    say(&terminal, "ask me");
    terminal.wait_until("the mark", |screen| is_chosen(screen, "1 ")).unwrap();
    click(&terminal, "○ style");
    terminal.wait_for("Which style?").unwrap();
    click(&terminal, "Square");
    terminal.wait_for("○ SQLite").unwrap();
    click(&terminal, "SQLite");
    terminal.wait_until("the mark", |screen| is_chosen(screen, "3   Send these answers")).unwrap();
    click(&terminal, "Send these answers");
    terminal.wait_for("Square it is.").unwrap();
    let told = last_text(stage.asked().last().unwrap());
    assert!(told.contains("SQLite") && told.contains("Square"), "{told}");
    turn_ends(&terminal);

    // A permission: one click marks, and only a second one on the same answer says yes.
    stage.model.push(Reply::tool_calls(&[("r", "Read", json!({"file_path": path}))]));
    stage.model.push(edit("e", "one", "two"));
    stage.model.push(Reply::text("Changed."));
    say(&terminal, "change it");
    terminal.wait_until("the mark", |screen| is_chosen(screen, "1 Yes, this once")).unwrap();
    click(&terminal, "Yes, this once");
    terminal.wait_for("Click it once more").unwrap();
    a_moment();
    assert_eq!(stage.read("a.txt"), "one\n", "a stray click allows nothing");
    click(&terminal, "Yes, this once");
    terminal.wait_for("Changed.").unwrap();
    turn_ends(&terminal);
    assert_eq!(stage.read("a.txt"), "two\n");

    // A block folds, and the receipt takes the turn back.
    assert!(terminal.screen().contains("+  two"), "a small change stays open when its turn is over");
    click(&terminal, "Edit        ");
    terminal.wait_until("the change to fold", |screen| !screen.contains("+  two")).unwrap();
    // Two clicks at once mark the word.
    a_moment();
    click(&terminal, "Edit        ");
    terminal.wait_for("+  two").unwrap();
    click(&terminal, "/undo");
    terminal.wait_for("1 file goes back").unwrap();
    let is_ready = |screen: &str| is_chosen(screen, "1 ");
    terminal.wait_until("the plan to take an answer", is_ready).unwrap();
    click(&terminal, "Undo files and conversation");
    a_moment();
    assert_eq!(stage.read("a.txt"), "two\n");
    click(&terminal, "Undo files and conversation");
    terminal.wait_for("1 file restored").unwrap();
    assert_eq!(stage.read("a.txt"), "one\n");
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();

    // Agents: the count, the list, one of them, and back. Then the turn is stopped.
    let task = json!({"description": "the parser", "prompt": "Work on it.", "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("t", "Task", task)]));
    let long = |words: &str| Reply::text(&words.repeat(2_000)).with_pause(Duration::from_millis(40));
    stage.model.answer_to("Work on it.", long("looking "));
    stage.model.push(long("waiting "));
    say(&terminal, "start one");
    terminal.wait_for("waiting waiting").unwrap();
    click(&terminal, "1 agent");
    terminal.wait_for("ctrl+x stop this agent").unwrap();
    click(&terminal, "the parser");
    terminal.wait_for("Message the parser").unwrap();
    terminal.wait_for("looking looking").unwrap();
    click(&terminal, "esc back");
    terminal.wait_for("esc stop").unwrap();
    click(&terminal, "esc stop");
    terminal.wait_for("Stopped after").unwrap();
}

/// F-0656: switched off, the terminal has its mouse for itself.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn the_mouse_can_be_left_to_the_terminal() {
    let stage = Stage::new([]).await;
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    let raw = |terminal: &Terminal| String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    assert!(raw(&terminal).contains("\x1b[?1000h"));
    drop(terminal);
    std::fs::write(folder.join("settings.json"), r#"{"screen": {"mouse": false}}"#).unwrap();
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    for mode in ["1000", "1002", "1003", "1006"] {
        assert!(!raw(&terminal).contains(&format!("\x1b[?{mode}h")), "{mode} is on");
    }
}
