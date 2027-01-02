//! The start is the first thing of the conversation: it stays where it stood, and scrolls away with it. No row of the
//! window is taken from what is said.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_tui::{App, Code, Input, Mouse, MouseKind, Options};
use serde_json::json;
use support::*;

/// Where the folder and the version stand, right below the large name.
fn place_of(screen: &str) -> Option<(usize, &str)> {
    screen.lines().enumerate().find(|(_, row)| row.contains("~/shop"))
}

fn person(size: (usize, usize)) -> Person {
    let mut person = Person::new();
    let options =
        Options { folder: "~/shop".into(), branch: Some("main".into()), still: true, ..Options::default() };
    person.app = App::new(options);
    person.size = size;
    person
}

fn says(person: &mut Person, prompt: &str, rows: usize) {
    person.sees(None, message("user", prompt));
    let answer: String = (1..=rows).map(|n| format!("- row {n:02} to {prompt}\n")).collect();
    person.sees(None, message("assistant", &answer));
}

fn first_rows(screen: &str) -> Vec<&str> {
    screen.lines().map(str::trim).take(2).collect()
}

#[test]
fn nothing_jumps_when_the_first_message_goes_out() {
    for size in [(104, 28), (80, 30), (120, 44), (200, 50), (70, 30)] {
        let mut person = person(size);
        let start = person.screen();
        let before = place_of(&start).unwrap();
        assert!(before.0 > 1 && start.contains("? help"), "{start}");
        person.types("fix it");
        person.press(Code::Enter);
        person.sees(None, json!({"type": "turn_started", "turn": 1}));
        person.sees(None, message("user", "fix it"));
        let begun = person.screen();
        assert_eq!(place_of(&begun), Some(before), "{size:?}\n{begun}");
        // Two blank rows, and then what was said.
        let said = begun.lines().nth(before.0 + 3).unwrap();
        assert!(said.contains("›   fix it"), "{begun}");
    }
}

#[test]
fn it_scrolls_away_and_is_the_first_thing_at_the_top() {
    for size in [(104, 28), (80, 24), (70, 24)] {
        let mut person = person(size);
        says(&mut person, "the first", 30);
        let screen = person.screen();
        assert_eq!(place_of(&screen), None, "{screen}");
        (0..6).for_each(|_| drop(person.press(Code::PageUp)));
        let top = person.screen();
        let (row, _) = place_of(&top).unwrap();
        assert!(row < 9 && top.contains("row 01"), "{top}");
        // Nobody finds rows above it.
        assert_eq!(person.press(Code::PageUp), top);
    }
}

/// An agent has its own conversation, which begins with its task.
#[test]
fn only_the_main_conversation_begins_with_it() {
    let mut person = person((104, 40));
    person.starts("a1", "Explore", "look around");
    person.sees(Some("a1"), message("assistant", "I look."));
    assert!(place_of(&person.screen()).is_some());
    person
        .app
        .input(Input::Key(blinkcode_tui::Key { ctrl: true, ..blinkcode_tui::Key::new(Code::Char('t')) }));
    let agent = person.press(Code::Enter);
    assert!(agent.contains("I look.") && place_of(&agent).is_none(), "{agent}");
}

/// What a long turn began with stands in the first row, as it stands above, with a blank row below. Not when the prompt
/// itself is in sight, and not while somebody goes from block to block.
#[test]
fn a_long_turn_says_what_it_began_with() {
    for size in [(104, 28), (80, 24), (70, 24)] {
        let mut person = person(size);
        says(&mut person, "short", 2);
        assert!(!person.screen().starts_with("›") && place_of(&person.screen()).is_some());
        says(&mut person, "long", 40);
        let screen = person.screen();
        let [first, second] = first_rows(&screen)[..] else { panic!() };
        assert!(first.starts_with("›   long") && second.is_empty(), "{screen}");
        for _ in 0..3 {
            // Whatever row the window begins with, one blank row stands below it.
            person.app.input(Input::Mouse(Mouse { kind: MouseKind::WheelUp, col: 20, row: 9 }));
            let screen = person.screen();
            let [first, second] = first_rows(&screen)[..] else { panic!() };
            assert!(first.starts_with("›   long") && second.is_empty(), "{screen}");
        }
        (0..8).for_each(|_| drop(person.press(Code::PageUp)));
        let screen = person.screen();
        assert!(!first_rows(&screen)[0].starts_with('›'), "{screen}");
    }
}

/// What the session has changed and how it is called stand in the row of the folder.
#[test]
fn the_row_of_the_folder_says_what_changed() {
    let diff = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old\n+new\n";
    for (cols, wanted) in [
        (104, "~/shop   on main   the refund bug"),
        (80, "~/shop   on main   the refund bug"),
        (70, "~/shop   on main   the refund bug"),
    ] {
        let mut person = person((cols, 30));
        says(&mut person, "go", 1);
        person.app.set_name("the refund bug");
        person.app.set_work(blinkcode_tui::read_diff(diff), 0);
        let screen = person.screen();
        let row = place_of(&screen).unwrap().1.trim();
        assert!(
            row.starts_with(wanted) && row.contains("1 file") && row.contains("+1 −1   /diff"),
            "{screen}"
        );
        assert_eq!(person.app.title().unwrap(), "the refund bug · shop");
    }
}

/// The name of a session is the first thing to go where there is no room, and never takes any from the folder.
#[test]
fn a_long_name_takes_nothing_from_the_folder() {
    for cols in [104, 80, 70, 40, 28] {
        let mut person = person((cols, 30));
        says(&mut person, "go", 1);
        person.app.set_name(&"long ".repeat(50));
        let screen = person.screen();
        let row = place_of(&screen).unwrap().1;
        assert!(row.contains("~/shop   on main") || cols < 30 && row.contains("~/shop on main"), "{screen}");
        assert_eq!(row.contains("   long long") && row.contains('…'), cols > 40, "{screen}");
    }
}
