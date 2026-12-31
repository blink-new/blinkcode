//! The card for a secret, as somebody at the screen meets it. What is typed or pasted there is nowhere
//! else afterwards.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Keep};
use blinkcode_tui::{Code, Effect, Input, Key};
use serde_json::json;
use support::Person;

const VALUE: &str = "zq_test_81KvRm3w";

fn wants(person: &mut Person) {
    person.sees(
        None,
        json!({"type": "secret_requested", "request_id": "s1", "name": "STRIPE_KEY",
            "label": "Stripe secret key", "why": "To list the plans", "command": "stripe plans list",
            "reach": {"kind": "hosts", "list": ["api.stripe.com"]}, "keep": ["command", "session"]}),
    );
    person.screen();
    person.waits(600);
}

/// What was given, and for how long. Nothing else that leaves the screen has the value.
fn given(person: &mut Person) -> Option<(String, Keep)> {
    let effects = person.app.take_effects();
    assert!(!format!("{effects:?}").contains(VALUE), "{effects:?}");
    let commands: Vec<Command> = person.app.take_commands();
    assert!(!format!("{commands:?}").contains(VALUE), "{commands:?}");
    effects.into_iter().find_map(|effect| match effect {
        Effect::GiveSecret { given, .. } => given.map(|(given, keep)| (given.0.expose().to_owned(), keep)),
        _ => None,
    })
}

/// Neither the screen nor the prompts of before have it, whatever is pressed to get it back.
fn is_gone(person: &mut Person) {
    let ctrl = |letter| Key { ctrl: true, ..Key::new(Code::Char(letter)) };
    let all = [Key::new(Code::Up), ctrl('y'), ctrl('_'), ctrl('s'), ctrl('g'), ctrl('r')];
    for key in all {
        let screen = person.press(key);
        assert!(!screen.contains("zq_test") && !screen.contains("81KvRm3w"), "{screen}");
        assert!(given(person).is_none());
    }
}

/// F-0690. Some just type it as soon as they see the card. It must not stand in the prompt.
#[test]
fn a_secret_that_is_typed_at_once_is_hidden() {
    let mut person = Person::new();
    wants(&mut person);
    let screen = person.types(VALUE);
    assert!(screen.contains("••••") && !screen.contains("zq_"), "{screen}");
    person.press(Code::Enter);
    assert_eq!(given(&mut person), Some((VALUE.to_owned(), Keep::Command)));
    is_gone(&mut person);
}

/// A terminal that can't mark a paste sends keys, and an Enter at their end.
#[test]
fn a_paste_that_comes_as_keys_is_hidden_and_sends_nothing() {
    let mut person = Person::new();
    wants(&mut person);
    for code in VALUE.chars().map(Code::Char).chain([Code::Enter]) {
        person.app.input(Input::Key(Key { burst: true, ..Key::new(code) }));
    }
    let screen = person.screen();
    assert!(screen.contains("••••") && !screen.contains("zq_"), "{screen}");
    assert!(given(&mut person).is_none());
    person.press(Code::Enter);
    assert_eq!(given(&mut person), Some((VALUE.to_owned(), Keep::Command)));
}

/// F-0690. After an interrupt the engine says that the card is answered. What stood in it goes with it.
#[test]
fn nothing_stays_when_the_card_goes() {
    let mut person = Person::new();
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    wants(&mut person);
    person.app.input(Input::Paste(VALUE.into()));
    assert!(person.screen().contains("••••"));
    person.sees(
        None,
        json!({"type": "secret_answered", "request_id": "s1", "name": "STRIPE_KEY", "given": false}),
    );
    assert!(!person.screen().contains("A secret is needed"));
    is_gone(&mut person);
}

/// A paste before the card can have been read goes nowhere, least of all into the prompt.
#[test]
fn a_paste_that_comes_too_early_goes_nowhere() {
    let mut person = Person::new();
    wants(&mut person);
    person.sees(
        None,
        json!({"type": "secret_answered", "request_id": "s1", "name": "STRIPE_KEY", "given": false}),
    );
    person.screen();
    person.sees(
        None,
        json!({"type": "secret_requested", "request_id": "s2", "name": "KEY", "label": "Key", "why": "",
            "keep": ["command"]}),
    );
    person.screen();
    person.app.input(Input::Paste(VALUE.into()));
    let screen = person.screen();
    assert!(screen.contains("Please paste it again") && !screen.contains("••••"), "{screen}");
    is_gone(&mut person);
}

/// What the clipboard holds goes into the field too, also with the key that asks for it.
#[test]
fn the_key_for_the_clipboard_works_in_the_field() {
    let mut person = Person::new();
    wants(&mut person);
    person.press(Code::Enter);
    person.press(Key { ctrl: true, ..Key::new(Code::Char('v')) });
    let asked = person.app.take_effects();
    assert!(asked.iter().any(|effect| matches!(effect, Effect::TakeClipboard)), "{asked:?}");
    // The clipboard is slow, and the card is gone when it answers.
    person.press(Code::Escape);
    person.waits(600);
    person.press(Code::Escape);
    person.app.clipboard(VALUE.into());
    is_gone(&mut person);
    person.app.clipboard("a prompt".into());
    assert!(person.screen().contains("› a prompt"));
}
