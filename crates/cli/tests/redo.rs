//! `/redo` in the real program: at once when nothing came after the step back, and never over new work without a yes.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::fs;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{Marks as _, has_begun, is_chosen, is_idle, is_over},
};
use serde_json::{Value, json};
use support::{person::*, *};

const LINE: &str = "/redo returns to where you were";
const LEAVE: &str = "Leave everything as it is";

fn write(stage: &Stage, id: &str, name: &str, content: &str) -> (String, &'static str, Value) {
    let path = stage.project.path().join(name);
    (id.to_owned(), "Write", json!({"file_path": path, "content": content}))
}

/// A turn in which the model writes these files.
fn turn(stage: &Stage, terminal: &Terminal, prompt: &str, files: &[(&str, &str)]) {
    let calls: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(at, (name, content))| write(stage, &format!("{prompt}{at}"), name, content))
        .collect();
    let calls: Vec<_> = calls.iter().map(|(id, name, input)| (id.as_str(), *name, input.clone())).collect();
    if !calls.is_empty() {
        stage.model.push(Reply::tool_calls(&calls));
    }
    let answer = format!("Did {prompt}.");
    stage.model.push(Reply::text(&answer));
    say(terminal, prompt);
    terminal.wait_until("the turn to end", |screen| is_over(screen, &answer)).unwrap();
}

/// What is asked before a step, once it takes keys.
fn asked(terminal: &Terminal, command: &str) -> String {
    say(terminal, command);
    let takes = |screen: &str| screen.contains(LEAVE) && is_chosen(screen, "1 ");
    terminal.wait_until("the plan to take keys", takes).unwrap()
}

/// Nothing is asked any more, and the prompt is empty.
fn clear(terminal: &Terminal) {
    terminal.wait_until("the plan to go", |screen| !screen.contains(LEAVE)).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
}

/// This prompt goes back, with the choice of this number. The line about /redo can be there from the step before, so
/// what this step itself does is waited for: the answer goes, and then the prompt stands in the field.
fn undo(terminal: &Terminal, choice: &str, prompt: &str) {
    asked(terminal, "/undo");
    terminal.type_text(choice).unwrap();
    let answer = format!("Did {prompt}.");
    let is_done = |screen: &str| !screen.contains(&answer) && screen.marks(prompt);
    terminal.wait_until("the step to be told", |screen| screen.contains(LINE) && is_done(screen)).unwrap();
    clear(terminal);
}

/// The files of the last prompt go back, and the conversation stays. It is the first step of its session.
fn undo_only_the_files(terminal: &Terminal) {
    asked(terminal, "/undo");
    terminal.type_text("2").unwrap();
    terminal.wait_until("the step to be told", |screen| screen.contains(LINE)).unwrap();
    clear(terminal);
}

async fn begin() -> (Stage, Terminal) {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    (stage, terminal)
}

fn files(stage: &Stage) -> [String; 3] {
    ["old.txt", "new.txt", "more.txt"]
        .map(|name| fs::read_to_string(stage.project.path().join(name)).unwrap_or_default())
}

#[tokio::test(flavor = "multi_thread")]
async fn redo_names_the_new_work_and_takes_none_of_it_without_a_yes() {
    let (stage, terminal) = begin().await;
    turn(&stage, &terminal, "alpha", &[("old.txt", "old\n")]);
    undo(&terminal, "1", "alpha");
    assert_eq!(files(&stage), ["", "", ""]);
    turn(&stage, &terminal, "beta", &[("new.txt", "new\n"), ("more.txt", "more\n")]);
    let new = files(&stage);
    assert_eq!(new, ["", "new\n", "more\n"]);

    let screen = asked(&terminal, "/redo");
    for words in ["2 files and 1 prompt since then would go", "new.txt", "more.txt", "another /redo brings"] {
        assert!(screen.contains(words), "{words}: {screen}");
    }
    assert!(!screen.contains("old.txt"), "only what goes: {screen}");
    // Enter alone gives nothing away, and neither does Esc, and then it can be asked again.
    for key in [Key::Enter, Key::Escape] {
        terminal.press(key).unwrap();
        clear(&terminal);
        assert_eq!(files(&stage), new);
        assert!(terminal.screen().contains("Did beta."));
        asked(&terminal, "/redo");
    }
    terminal.type_text("1").unwrap();
    let screen = terminal.wait_for("Did alpha.").unwrap();
    assert!(!screen.contains("Did beta."), "{screen}");
    terminal.wait_for(LINE).unwrap();
    assert_eq!(files(&stage), ["old\n", "", ""]);

    // Nothing came after that, so the next ones go at once, in both directions.
    for (answer, now) in
        [("Did beta.", &new), ("Did alpha.", &["old\n".into(), String::new(), String::new()])]
    {
        clear(&terminal);
        say(&terminal, "/redo");
        let screen = terminal
            .wait_until("the step", |screen| screen.contains(answer) && screen.contains(LINE))
            .unwrap();
        assert!(!screen.contains(LEAVE), "{screen}");
        assert_eq!(files(&stage), *now);
    }
    assert_eq!(leave(terminal), 0);
}

/// After a step of the files alone, or of the conversation alone, a prompt is new work as well. So it is after two
/// steps, where the last one is redone.
#[tokio::test(flavor = "multi_thread")]
async fn redo_asks_after_every_kind_of_step() {
    let (stage, terminal) = begin().await;
    turn(&stage, &terminal, "alpha", &[("old.txt", "old\n")]);
    for choice in ["2", "3"] {
        if choice == "2" {
            undo_only_the_files(&terminal)
        } else {
            undo(&terminal, choice, "alpha")
        }
        turn(&stage, &terminal, "beta", &[]);
        let screen = asked(&terminal, "/redo");
        assert!(screen.contains("1 prompt since then would go"), "{choice}: {screen}");
        terminal.type_text("1").unwrap();
        terminal
            .wait_until("the step", |screen| !screen.contains("Did beta.") && screen.contains(LINE))
            .unwrap();
        clear(&terminal);
        assert_eq!(files(&stage), ["old\n", "", ""], "{choice}");
    }
    turn(&stage, &terminal, "gamma", &[("more.txt", "more\n")]);
    undo(&terminal, "1", "gamma");
    undo(&terminal, "1", "alpha");
    turn(&stage, &terminal, "delta", &[("new.txt", "new\n")]);
    let screen = asked(&terminal, "/redo");
    assert!(screen.contains("1 file and 1 prompt since then would go"), "{screen}");
    terminal.type_text("1").unwrap();
    terminal.wait_for("Did alpha.").unwrap();
    assert_eq!(files(&stage), ["old\n", "", ""], "the last step only");
    assert_eq!(leave(terminal), 0);
}

/// What the person did with their own hands is new work too: a command, and a change to what would come back.
#[tokio::test(flavor = "multi_thread")]
async fn redo_asks_about_what_the_person_did() {
    let (stage, terminal) = begin().await;
    turn(&stage, &terminal, "alpha", &[("old.txt", "old\n")]);
    undo(&terminal, "1", "alpha");
    terminal.type_text("! echo hello").unwrap();
    terminal.wait_for("echo hello").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("the command to end", |screen| screen.contains("hello") && is_idle(screen)).unwrap();
    let screen = asked(&terminal, "/redo");
    assert!(screen.contains("1 command since then would go"), "{screen}");
    terminal.type_text("1").unwrap();
    terminal.wait_for("Did alpha.").unwrap();
    clear(&terminal);

    undo(&terminal, "1", "alpha");
    stage.write("old.txt", "by hand\n");
    let screen = asked(&terminal, "/redo");
    assert!(screen.contains("You changed what the redo would bring back"), "{screen}");
    assert!(screen.contains("old.txt") && screen.contains("you changed it since"), "{screen}");
    terminal.type_text("1").unwrap();
    terminal.wait_for("Did alpha.").unwrap();
    assert_eq!(files(&stage)[0], "by hand\n", "it stays without a word about it");
    assert_eq!(leave(terminal), 0);
}

/// The model makes the same file again after an undo, in a project and in the home folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_undo_took_away_can_be_made_again() {
    for is_home in [false, true] {
        let stage = Stage::new([]).await;
        let project = stage.project.path().to_str().unwrap().to_owned();
        let home = [("HOME", project.as_str()), ("USERPROFILE", project.as_str())];
        let terminal = open(&stage, &["--permission-mode", "acceptEdits"], if is_home { &home } else { &[] });
        terminal.wait_until("the session to begin", has_begun).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        turn(&stage, &terminal, "alpha", &[("new.txt", "first\n")]);
        undo(&terminal, "1", "alpha");
        assert_eq!(files(&stage)[1], "");
        turn(&stage, &terminal, "beta", &[("new.txt", "second\n")]);
        assert_eq!(files(&stage)[1], "second\n", "home: {is_home}");
        assert_eq!(leave(terminal), 0);
    }
}

/// 4P34: after an undo somebody types a command, and not the old prompt with a command behind it.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_typed_after_an_undo_takes_the_place_of_the_old_prompt() {
    let (stage, terminal) = begin().await;
    turn(&stage, &terminal, "alpha", &[("old.txt", "old\n")]);
    asked(&terminal, "/undo");
    terminal.type_text("1").unwrap();
    let is_back = |screen: &str| screen.marks("alpha") && screen.contains("type to replace");
    terminal.wait_until("the old prompt, marked", is_back).unwrap();
    say(&terminal, "/redo");
    terminal.wait_for("Did alpha.").unwrap();
    assert_eq!(files(&stage)[0], "old\n");
    assert_eq!(stage.asked().len(), 2, "nothing went to the model");
    assert_eq!(leave(terminal), 0);
}
