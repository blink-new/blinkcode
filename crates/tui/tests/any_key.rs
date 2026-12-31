//! Whatever is typed, in whatever language and wherever: nothing of it ends the program.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_tui::{Code, Input, Key};
use serde_json::json;
use support::*;

/// Every space there is. The wide one is an ordinary key on a Japanese or Chinese keyboard, and Option and the
/// space bar make the one that doesn't break on a Mac.
const SPACES: &str =
    " \u{a0}\u{1680}\u{2002}\u{2003}\u{2007}\u{2009}\u{200b}\u{2028}\u{202f}\u{205f}\u{3000}";
const LETTERS: &str = "a1/@!?.:-éß漢にあ한ع👍🏽\u{301}\u{200d}\u{202e}";

/// The places where somebody can write: each with the keys that lead there.
fn places() -> Vec<(&'static str, Person)> {
    let with = |keys: &[Key]| {
        let mut person = Person::new();
        person.sees(None, message("user", "look at the\u{3000}list"));
        person.sees(None, message("assistant", "Here is\u{a0}the list."));
        for key in keys {
            person.press(*key);
        }
        person
    };
    let letters = |text: &str| text.chars().map(|letter| Key::new(Code::Char(letter))).collect::<Vec<_>>();
    let ctrl = |letter| Key { ctrl: true, ..Key::new(Code::Char(letter)) };
    let enter = Key::new(Code::Enter);
    let mut asked = with(&[]);
    asked.sees(
        None,
        json!({"type": "question_asked", "request_id": "q", "questions": [
            {"question": "Which one?", "header": "One", "options": [{"label": "A", "description": "a"}]}]}),
    );
    asked.screen();
    asked.waits(2_000);
    asked.screen();
    asked.press(Code::Down);
    let mut permission = with(&[]);
    permission.asks(None, "p", "make");
    permission.screen();
    permission.waits(2_000);
    permission.screen();
    permission.press(Code::Up);
    (0..4).for_each(|_| drop(permission.press(Code::Down)));
    permission.press(enter);
    vec![
        ("the prompt", with(&[])),
        ("a command", with(&letters("/"))),
        ("a word of a command", with(&letters("/model "))),
        ("a search among sessions", with(&letters("/resume "))),
        ("a file", with(&letters("look at @"))),
        ("a command of one's own", with(&letters("!"))),
        ("the search for a prompt", with(&[ctrl('r')])),
        ("the conversation", with(&[ctrl('o'), Key::new(Code::Char('/'))])),
        ("the search of the conversation", with(&[letters("/search"), vec![enter]].concat())),
        ("the list of agents", with(&[ctrl('t')])),
        ("an answer in one's own words", asked),
        ("a no in one's own words", permission),
    ]
}

/// S17: with each of these behind a word, before the cursor, and at both ends.
#[test]
fn every_space_can_be_typed_everywhere() {
    for space in SPACES.chars() {
        for (place, mut person) in places() {
            let typed = format!("{space}a{space}{space}/b{space}@{space}c{space}");
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                person.types(&typed);
                for code in
                    [Code::Left, Code::Left, Code::Char('x'), Code::Backspace, Code::Home, Code::Delete]
                {
                    person.press(code);
                }
            }));
            assert!(result.is_ok(), "U+{:04X} ends the program in {place}", space as u32);
        }
    }
}

/// Any letters in any order, with the keys that move and take away between them.
#[test]
fn any_order_of_keys_can_be_typed_everywhere() {
    let letters: Vec<char> = SPACES.chars().chain(LETTERS.chars()).collect();
    let others = [
        Key::new(Code::Left),
        Key::new(Code::Right),
        Key::new(Code::Up),
        Key::new(Code::Down),
        Key::new(Code::Home),
        Key::new(Code::End),
        Key::new(Code::Backspace),
        Key::new(Code::Delete),
        Key { alt: true, ..Key::new(Code::Left) },
        Key { alt: true, ..Key::new(Code::Right) },
        Key { alt: true, ..Key::new(Code::Backspace) },
        Key { ctrl: true, ..Key::new(Code::Char('w')) },
        Key { ctrl: true, ..Key::new(Code::Char('k')) },
        Key { ctrl: true, ..Key::new(Code::Char('u')) },
        Key { ctrl: true, ..Key::new(Code::Char('y')) },
        Key { ctrl: true, ..Key::new(Code::Char('_')) },
        Key { shift: true, ..Key::new(Code::Enter) },
    ];
    // The same order every time, so that a failure can be looked at.
    let mut seed = 7_u64;
    let mut next = |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % below
    };
    for round in 0..12 {
        for (place, mut person) in places() {
            person.size = [(90, 24), (40, 12), (21, 9)][round % 3];
            let mut keys = Vec::new();
            for _ in 0..60 {
                keys.push(match next(3) {
                    0 => others[next(others.len())],
                    _ => Key::new(Code::Char(letters[next(letters.len())])),
                });
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                for key in &keys {
                    person.waits(100);
                    person.app.input(Input::Key(*key));
                    person.screen();
                }
            }));
            assert!(result.is_ok(), "{place}, round {round}: {keys:?}");
        }
    }
}
