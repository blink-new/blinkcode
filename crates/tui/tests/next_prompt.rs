//! The next prompt in gray: what it looks like, who takes it with which key, and when it is gone.
#![allow(clippy::unwrap_used, reason = "a test that can't go on should fail")]

mod support;

use blinkcode_protocol::{Command, Part};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect, Input, Key, Look};
use serde_json::json;
use support::*;

fn suggests(person: &mut Person) {
    person.app.set_look(Look { suggests: true, ..Look::default() });
}

/// An answer has ended, and a guess was asked for.
fn answered() -> Person {
    let mut person = Person::with_agents(0);
    suggests(&mut person);
    person.size = (80, 24);
    person.sees(None, message("assistant", "Fixed. It is not committed yet."));
    person.sent();
    person.turn_ends();
    assert_eq!(person.sent(), [Command::SuggestNext]);
    person
}

fn guessed(text: &str) -> Person {
    let mut person = answered();
    person.sees(None, json!({"type": "suggested", "text": text}));
    person
}

fn prompts(person: &mut Person) -> Vec<String> {
    let text = |part: &Part| if let Part::Text { text } = part { text.clone() } else { String::new() };
    let sent = person.sent();
    sent.iter()
        .filter_map(|command| match command {
            Command::Prompt { parts } => Some(parts.iter().map(text).collect()),
            _ => None,
        })
        .collect()
}

fn counted(person: &mut Person) -> Vec<u32> {
    let effects = person.app.take_effects();
    effects
        .iter()
        .filter_map(|effect| if let Effect::CountUnwanted(n) = effect { Some(*n) } else { None })
        .collect()
}

/// F-0212
#[test]
fn tab_or_the_arrow_takes_it_and_enter_sends_it_then() {
    for key in [Code::Tab, Code::Right] {
        for size in [(80, 24), (120, 40)] {
            let mut person = guessed("commit it");
            person.size = size;
            let screen = person.screen();
            assert!(screen.marks("commit it") && screen.contains("tab use it"), "{screen}");
            assert!(!screen.contains("Ask a follow-up"), "{screen}");
            let rows = screen.lines().count();
            let screen = person.press(key);
            assert!(screen.marks("commit it") && !screen.contains("use it"), "{screen}");
            assert_eq!(screen.lines().count(), rows, "nothing moves");
            person.press(Code::Enter);
            assert_eq!(prompts(&mut person), ["commit it"]);
        }
    }
}

/// An Enter too many costs nothing and runs nothing.
#[test]
fn enter_never_sends_what_is_gray() {
    let mut person = guessed("deploy it");
    let screen = person.press(Code::Enter);
    assert!(prompts(&mut person).is_empty(), "{screen}");
}

#[test]
fn whoever_writes_has_their_own_words_only() {
    let mut person = guessed("commit it");
    assert!(person.types("n").marks("n"));
    person.sent();
    assert_eq!(counted(&mut person), [1]);
    let screen = person.press(Code::Backspace);
    assert!(
        screen.contains("Ask a follow-up") && !screen.contains("commit it"),
        "it doesn't come again: {screen}"
    );

    // It hasn't come yet, and nobody needs it any more.
    let mut person = answered();
    person.types("n");
    assert_eq!(person.sent(), [Command::DropSuggestion]);
    person.press(Code::Backspace);
    person.sees(None, json!({"type": "suggested", "text": "commit it"}));
    assert!(!person.screen().contains("commit it"));
    assert_eq!(counted(&mut person), Vec::<u32>::new(), "one that nobody saw was not refused");
}

/// It is asked for only where it can be used.
#[test]
fn nobody_is_asked_when_it_is_of_no_use() {
    for why in ["off", "failed", "stopped", "writes", "waits", "page", "question"] {
        let mut person = Person::with_agents(0);
        if why != "off" {
            suggests(&mut person);
        }
        match why {
            "writes" => drop(person.types("and")),
            "waits" => {
                person.types("then the docs");
                person.press(Code::Tab);
            }
            "page" => drop(person.press(Code::Char('?'))),
            "question" => person.asks(Some("a9"), "r1", "ls"),
            "stopped" => drop(person.press(Code::Escape)),
            _ => {}
        }
        person.sent();
        let outcome = match why {
            "failed" => "failed",
            "stopped" => "interrupted",
            _ => "done",
        };
        person.sees(
            None,
            json!({"type": "turn_finished", "turn": 1, "outcome": outcome, "duration_ms": 9_000}),
        );
        assert!(!person.sent().contains(&Command::SuggestNext), "{why}");
    }
}

/// Ten in a row that nobody took, and only every fifth turn has one. Taking one brings them back.
#[test]
fn it_rests_when_nobody_wants_it() {
    let mut person = Person::with_agents(0);
    suggests(&mut person);
    person.app.set_unwanted(10);
    let turn = |person: &mut Person, n: u64| {
        person.sees(None, json!({"type": "turn_started", "turn": n}));
        person.sees(None, json!({"type": "turn_finished", "turn": n, "outcome": "done", "duration_ms": 9}));
        person.sent().contains(&Command::SuggestNext)
    };
    person.sent();
    let asked: Vec<u64> = (1..=10).filter(|n| turn(&mut person, *n)).collect();
    assert_eq!(asked, [5, 10]);
    person.sees(None, json!({"type": "suggested", "text": "commit it"}));
    person.press(Code::Tab);
    assert_eq!(counted(&mut person), [0]);
    person.ctrl('u');
    assert!(turn(&mut person, 11));
}

/// The first prompt of a session has a question of ours, which the same key takes. No model was asked for that.
#[test]
fn the_first_idea_is_taken_the_same_way() {
    let mut person = Person::new();
    person.app.suggest("how does main.rs work?");
    assert!(person.screen().contains("Try \"how does main.rs work?\""));
    assert!(person.press(Code::Tab).marks("how does main.rs work?"));
}

/// The answer it is made from can hold anything, and in the field it is one line of plain text.
#[test]
fn it_is_shown_as_it_is() {
    let long = "x".repeat(79);
    let mut person = guessed(&long);
    let screen = person.screen();
    assert!(screen.lines().all(|row| row.chars().count() <= 80), "{screen}");
    let mut person = guessed("a\u{1b}[31mb");
    assert!(!person.screen().contains('\u{1b}'));
}

/// What it costs has a line of its own, and the conversation is as full as before.
#[test]
fn its_cost_has_a_name() {
    let mut person = answered();
    let used = |input: u64, purpose: Option<&str>| {
        json!({"type": "usage_updated", "model": "a/big", "usage": {"input": input, "output": 10, "cache_read": 0, "cache_write": 0, "reasoning": 0},
            "cost": {"usd": 0.5, "reported": true}, "context_window": 100_000, "purpose": purpose})
    };
    person.sees(None, used(50_000, None));
    let before = person.screen();
    person.sees(None, used(300, Some("suggestion")));
    assert_eq!(person.screen(), before);
    person.size = (100, 60);
    person.types("/usage");
    person.press(Code::Escape);
    person.press(Key::new(Code::Enter));
    let screen = person.press(Code::Char('d'));
    assert!(screen.contains("Suggestions"), "{screen}");
    person.app.input(Input::Key(Code::Escape.into()));
}
