//! Keys that people bring from other programs, and hints that follow the keys somebody has changed.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect, Input, Key};
use serde_json::json;
use support::*;

fn ctrl(letter: char) -> Key {
    Key { ctrl: true, ..Key::new(Code::Char(letter)) }
}

fn edits(person: &mut Person) -> usize {
    let is_edit = |effect: &Effect| matches!(effect, Effect::Edit(_));
    person.app.take_effects().iter().filter(|effect| is_edit(effect)).count()
}

/// As in a shell. With anything between the two it is the end of the line, as ever.
#[test]
fn ctrl_x_ctrl_e_opens_the_editor() {
    let mut person = Person::new();
    person.types("hello");
    person.press(ctrl('x'));
    person.press(ctrl('e'));
    assert_eq!(edits(&mut person), 1);
    person.press(ctrl('e'));
    person.press(ctrl('x'));
    person.types("o");
    person.press(ctrl('e'));
    assert_eq!(edits(&mut person), 0);
    assert!(person.screen().marks("helloo"), "{}", person.screen());
}

/// Down in the history, and in a prompt of several lines.
#[test]
fn ctrl_n_goes_down() {
    let mut person = Person::new();
    for words in ["one", "two"] {
        person.types(words);
        person.press(Code::Enter);
        person.sees(None, json!({"type": "turn_started", "turn": 1}));
        person.turn_ends();
    }
    person.press(Code::Up);
    assert!(person.press(Code::Up).marks("one"));
    assert!(person.press(ctrl('n')).marks("two"), "{}", person.screen());
    assert!(!person.press(ctrl('n')).marks("two"), "{}", person.screen());
}

/// The viewer of ctrl+o shows the keys, and ctrl+c closes it as Esc does. It doesn't talk about leaving.
#[test]
fn the_viewer_has_its_keys() {
    let mut person = Person::with_agents(0);
    person.sees(None, message("assistant", "All is well."));
    person.turn_ends();
    let viewer = person.ctrl('o');
    let screen = person.press(Code::Char('?'));
    assert!(screen.contains("search prompts"), "{screen}");
    assert_eq!(person.press(Code::Escape), viewer, "back where one was");
    let screen = person.ctrl('c');
    assert!(screen.contains("Ask a follow-up") && !screen.contains("again"), "{screen}");
}

#[test]
fn a_picture_comes_by_its_name() {
    let mut person = Person::new();
    assert!(person.types("well done :tada: and :smile:").marks("well done 🎉 and 😄"), "{}", person.screen());
    // What was pasted stays as it is, and so does code.
    let mut person = Person::new();
    person.app.input(Input::Paste(":tada:".into()));
    assert!(person.types(" std::x:").marks(":tada: std::x:"), "{}", person.screen());
    let mut person = Person::new();
    assert!(person.types("!echo :x:").contains("echo :x:"), "{}", person.screen());
}

/// The rows under the prompt name the keys that work now, and none that somebody has taken away.
#[test]
fn hints_follow_the_keys() {
    let with = |keys: &str| {
        let mut person = Person::new();
        person.size = (100, 30);
        person.app.set_shortcuts(keys);
        person
    };
    let mut person = with("{}");
    let screen = person.screen();
    assert!(screen.contains("alt+p model") && screen.contains("(shift+tab change)"), "{screen}");
    let mut person = with(r#"{"alt+p": "/usage", "shift+tab": "/usage"}"#);
    let screen = person.screen();
    assert!(!screen.contains("alt+p") && !screen.contains("shift+tab"), "{screen}");
    assert!(screen.contains("/model switch model"), "{screen}");
    let mut person = with(r#"{"ctrl+k": "model", "f2": "mode"}"#);
    let screen = person.screen();
    assert!(screen.contains("ctrl+k model") && screen.contains("(f2 change)"), "{screen}");
}

/// `/app` is no beginning of `/approvals`, and `/debug` no other name of `/doctor`.
#[test]
fn a_command_is_what_its_name_says() {
    let mut person = Person::new();
    person.types("/app");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("Blink Code has no desktop app"), "{screen}");
    let mut person = Person::new();
    person.types("/debug");
    person.press(Code::Enter);
    assert!(person.app.take_effects().contains(&Effect::Debug), "{}", person.screen());
}

/// Until somebody has looked at the files, the page doesn't say that there are none.
#[test]
fn nothing_is_said_about_changes_before_anybody_looked() {
    let mut person = Person::with_agents(0);
    person.turn_ends();
    person.app.work_may_be_new();
    person.types("/diff");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("Looking …") && !screen.contains("No file"), "{screen}");
    assert!(person.app.set_work(Vec::new(), 0), "the page changes");
    assert!(person.screen().contains("No file at the moment"), "{}", person.screen());
}
