//! Marking text with the mouse: what is marked, and what is in the clipboard then.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::Command;
use blinkcode_tui::{Code, Effect, Input, Mouse, MouseKind};
use serde_json::json;
use support::*;

/// Column and row of these words on the screen.
fn place(person: &mut Person, words: &str) -> (usize, usize) {
    let screen = person.screen();
    let row = screen.lines().position(|row| row.contains(words));
    let row = row.unwrap_or_else(|| panic!("{words:?} is not on\n{screen}"));
    let line = screen.lines().nth(row).unwrap();
    (line[..line.find(words).unwrap()].chars().count(), row)
}

fn mouse(person: &mut Person, kind: MouseKind, (col, row): (usize, usize)) {
    person.waits(50);
    person.app.input(Input::Mouse(Mouse { kind, col, row }));
    person.screen();
}

/// Mark from the first letter of `from` to the last one of `to`.
fn mark(person: &mut Person, from: &str, to: &str) -> Vec<String> {
    let (start, (col, row)) = (place(person, from), place(person, to));
    mouse(person, MouseKind::Press, start);
    mouse(person, MouseKind::Drag, (col, row));
    mouse(person, MouseKind::Drag, (col + to.chars().count() - 1, row));
    mouse(person, MouseKind::Release, (col + to.chars().count() - 1, row));
    copied(person)
}

fn copied(person: &mut Person) -> Vec<String> {
    let effects = person.app.take_effects().into_iter();
    effects
        .filter_map(|effect| if let Effect::Copy { text, .. } = effect { Some(text) } else { None })
        .collect()
}

/// TUI-134: a sentence over three rows is one line, a list has no signs of ours, and code keeps its
/// margin.
#[test]
fn text_is_copied_as_it_was_written() {
    let mut person = Person::new();
    person.size = (50, 40);
    let sentence = "The retry makes a new key for every try, so the bank sees two payments where there should be one, and the person is charged twice.";
    let answer = format!(
        "{sentence}\n\n- first point\n- second point\n\n```rust\nfn main() {{\n    one();\n}}\n```\n\nLast words."
    );
    person.sees(None, message("assistant", &answer));
    assert_eq!(mark(&mut person, "The retry", "twice."), [sentence]);
    assert_eq!(mark(&mut person, "retry", "new"), ["retry makes a new"]);
    assert_eq!(mark(&mut person, "first point", "second point"), ["first point\nsecond point"]);
    assert_eq!(mark(&mut person, "fn main", "}"), ["fn main() {\n    one();\n}"]);
    // From the end to the beginning is the same text.
    let (from, to) = (place(&mut person, "Last"), place(&mut person, "second"));
    mouse(&mut person, MouseKind::Press, from);
    mouse(&mut person, MouseKind::Drag, to);
    mouse(&mut person, MouseKind::Release, to);
    let text = copied(&mut person).remove(0);
    assert!(text.starts_with("second point\n") && text.ends_with("\nL"), "{text:?}");
}

/// TUI-135, TUI-134: text arrives and the window gets lower in the middle of it. What is between
/// the two places is copied, once.
#[test]
fn a_mark_stays_on_its_text() {
    let mut person = Person::with_agents(0);
    for n in 0..60 {
        person.sees(None, message("assistant", &format!("line {n}.")));
    }
    let start = place(&mut person, "line 58.");
    mouse(&mut person, MouseKind::Press, start);
    mouse(&mut person, MouseKind::Drag, (start.0 + 4, 0));
    for n in 0..200 {
        person.waits(40);
        person.sees(None, json!({"type": "text_delta", "text": format!("new{n} ")}));
        if n == 100 {
            person.size.1 = 18;
        }
        let screen = person.screen();
        if screen.contains("line 20.") {
            break;
        }
    }
    let (_, row) = place(&mut person, "line 22.");
    mouse(&mut person, MouseKind::Drag, (4, row));
    mouse(&mut person, MouseKind::Release, (4, row));
    let text = copied(&mut person);
    assert_eq!(text.len(), 1, "copied once");
    let lines: Vec<&str> = text[0].lines().filter(|line| !line.is_empty()).collect();
    let wanted: Vec<String> = (22..58).map(|n| format!("line {n}.")).chain(["l".to_owned()]).collect();
    assert_eq!(lines, wanted);
    for _ in 0..30 {
        person.sees(None, json!({"type": "text_delta", "text": "more "}));
        person.screen();
    }
    assert_eq!(copied(&mut person), Vec::<String>::new(), "and not again while it stands");
}

/// TUI-141: the key is about the selection first, and about the turn after that.
#[test]
fn ctrl_c_copies_a_selection_and_stops_nothing() {
    let mut person = Person::with_agents(0);
    person.sees(None, message("assistant", "Only these words."));
    assert_eq!(mark(&mut person, "these", "words"), ["these words"]);
    person.ctrl('c');
    assert_eq!((copied(&mut person), person.sent()), (vec!["these words".to_owned()], vec![]));
    person.ctrl('c');
    assert_eq!(person.sent(), [Command::Interrupt]);
}

/// Two presses mark a word, three the whole line, and a click still opens a block.
#[test]
fn a_double_click_marks_a_word_and_a_click_opens() {
    let mut person = Person::new();
    person.size = (50, 30);
    let line = "Look at src/payments/retry.ts:42 and then at all of the other files that call it.";
    person.sees(None, message("assistant", line));
    let at = place(&mut person, "payments");
    let press = |person: &mut Person| {
        mouse(person, MouseKind::Press, at);
        mouse(person, MouseKind::Release, at);
        copied(person)
    };
    assert_eq!(press(&mut person), Vec::<String>::new());
    assert_eq!(press(&mut person), ["src/payments/retry.ts:42"]);
    assert_eq!(press(&mut person), [line]);

    let call = json!({"id": "c", "name": "Bash", "arguments": "{\"command\":\"ls\"}"});
    person
        .sees(None, json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": "ls"}));
    let result = json!({"call_id": "c", "content": [{"type": "text", "text": "hidden_file.txt\n"}], "is_error": false});
    person.sees(None, json!({"type": "tool_finished", "call_id": "c", "result": result, "duration_ms": 5}));
    person.waits(5_000);
    let row = place(&mut person, "Run");
    let before = person.screen().contains("hidden_file.txt");
    mouse(&mut person, MouseKind::Press, row);
    mouse(&mut person, MouseKind::Release, row);
    assert_ne!(person.screen().contains("hidden_file.txt"), before);
}

/// Wide letters and joined emoji are never cut in half, wherever the pointer is.
#[test]
fn a_mark_never_cuts_a_character() {
    let mut person = Person::new();
    person.sees(None, message("assistant", "ab 漢字 👩‍👩‍👧 é end"));
    let (left, row) = place(&mut person, "ab");
    for from in 0..20 {
        for to in from..20 {
            mouse(&mut person, MouseKind::Press, (left + from, row));
            mouse(&mut person, MouseKind::Drag, (left + to, row));
            mouse(&mut person, MouseKind::Release, (left + to, row));
            for text in copied(&mut person) {
                assert!("ab 漢字 👩‍👩‍👧 é end".contains(&text), "{text:?}");
                let family = text.contains('👩') || text.contains('👧');
                assert!(!family || text.contains("👩‍👩‍👧"), "{text:?}");
            }
        }
    }
}

/// While something is marked, Esc takes the mark away and nothing else.
#[test]
fn esc_takes_the_mark_away() {
    let mut person = Person::with_agents(0);
    person.sees(None, message("assistant", "Only these words."));
    mark(&mut person, "these", "words");
    person.press(Code::Escape);
    assert_eq!(person.sent(), []);
    person.press(Code::Escape);
    assert_eq!(person.sent(), [Command::Interrupt]);
}

/// `/copy 2` is the answer before the last one. A number nobody has, and a word, copy nothing and say so.
#[test]
fn an_earlier_answer_is_copied_by_its_number() {
    let mut person = Person::with_agents(0);
    for answer in ["the first", "the second", "the third"] {
        person.sees(None, message("assistant", answer));
    }
    person.turn_ends();
    let copies = |person: &mut Person, command: &str| {
        person.app.input(Input::Paste(command.to_owned()));
        let screen = person.press(Code::Enter);
        let copied = person.app.take_effects().into_iter().find_map(|effect| match effect {
            Effect::Copy { text, what } => Some((text, what)),
            _ => None,
        });
        (copied, screen)
    };
    for (command, text, what) in [
        ("/copy", "the third", "the last answer"),
        ("/copy 1", "the third", "the last answer"),
        ("/copy 2", "the second", "the answer before the last"),
        ("/copy 3", "the first", "answer 3 from the end"),
    ] {
        let (copied, screen) = copies(&mut person, command);
        assert_eq!(copied, Some((text.to_owned(), what.to_owned())), "{command}: {screen}");
    }
    for (command, why) in [
        ("/copy 4", "Nothing was copied. There are only 3 answers"),
        ("/copy 0", "/copy 2 the one before"),
        ("/copy all", "/copy 2 the one before"),
    ] {
        let (copied, screen) = copies(&mut person, command);
        assert_eq!(copied, None, "{command}");
        assert!(screen.contains(why), "{command}: {screen}");
        person.ctrl('u');
    }
}
