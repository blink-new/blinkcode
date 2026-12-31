//! The card for a secret the agent asks for: where the letters go, and that they go nowhere else.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::Keep;
use blinkcode_tui::{Code, Effect, Input, Key, Mouse, MouseKind};
use serde_json::json;
use support::*;

const VALUE: &str = "sk_live_4eC39HqLyjW";

fn asked_with(more: serde_json::Value) -> Person {
    let mut person = Person::new();
    person.size = (90, 40);
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    let mut body = json!({"type": "secret_requested", "request_id": "s1", "name": "STRIPE_KEY",
        "label": "Stripe secret key", "why": "To list the payments of yesterday",
        "page": "https://dashboard.stripe.com/apikeys", "command": "stripe payments list --limit 3",
        "reach": {"kind": "hosts", "list": ["api.stripe.com"]}, "keep": ["command", "session", "project"]});
    body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    person.sees(None, body);
    person.screen();
    person
}

/// Somebody who has had time to read the card.
fn asked() -> Person {
    let mut person = asked_with(json!({}));
    person.waits(2_000);
    person.screen();
    person
}

fn given(person: &mut Person) -> Vec<Option<(String, Keep)>> {
    let effects = person.app.take_effects().into_iter();
    effects
        .filter_map(|effect| match effect {
            Effect::GiveSecret { request_id, given } => {
                assert_eq!(request_id, "s1");
                Some(given.map(|(value, keep)| (value.0.expose().to_owned(), keep)))
            }
            _ => None,
        })
        .collect()
}

/// What was typed is in no prompt, no command, nothing that is written down, and on no screen.
fn is_nowhere(person: &mut Person) {
    let screen = person.screen();
    assert!(!screen.contains("4eC39") && !screen.contains("sk_live"), "{screen}");
    let sent = format!("{:?} {:?}", person.sent(), person.app.take_effects());
    assert!(!sent.contains("4eC39") && !sent.contains("sk_live"), "{sent}");
}

/// The card is gone, and so is what was typed: Enter has nothing to send, and a step back brings nothing.
fn the_prompt_is_empty(person: &mut Person) {
    person.sees(
        None,
        json!({"type": "secret_answered", "request_id": "s1", "name": "STRIPE_KEY", "given": false}),
    );
    person.waits(1_000);
    is_nowhere(person);
    person.ctrl('z');
    person.press(Code::Enter);
    is_nowhere(person);
    person.press(Code::Up);
    is_nowhere(person);
}

#[test]
fn it_is_typed_on_the_card_and_goes_to_the_session_alone() {
    let mut person = asked();
    let screen = person.press(Code::Enter);
    assert!(screen.contains("Nobody sees it"), "{screen}");
    person.types(VALUE);
    is_nowhere(&mut person);
    person.press(Code::Down);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Session))]);
    let screen = person.screen();
    assert!(!screen.contains("A secret is needed"), "{screen}");
    // The next letters are for the prompt again, and a step back brings nothing out.
    person.sees(
        None,
        json!({"type": "secret_answered", "request_id": "s1", "name": "STRIPE_KEY", "given": true}),
    );
    assert!(person.screen().contains("$STRIPE_KEY was given"), "{}", person.screen());
    the_prompt_is_empty(&mut person);
}

/// Whoever types without opening the field, or whose key has a digit first, types the secret and not a prompt.
#[test]
fn letters_and_pastes_find_the_field_by_themselves() {
    let mut person = asked();
    person.types(VALUE);
    is_nowhere(&mut person);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Command))]);

    let mut person = asked();
    person.app.input(Input::Paste(format!("{VALUE}\n")));
    is_nowhere(&mut person);
    // A paste sends nothing, whatever its last sign was.
    assert_eq!(given(&mut person), []);
    person.waits(1_000);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Command))]);
}

/// A paste of a terminal that can't mark one comes as keys, in one burst, and may end with Enter.
#[test]
fn a_paste_that_comes_as_keys_sends_nothing() {
    let mut person = asked();
    for letter in "9sk_live_4eC39".chars() {
        person.app.input(Input::Key(Key { burst: true, ..Key::new(Code::Char(letter)) }));
    }
    person.app.input(Input::Key(Key { burst: true, ..Key::new(Code::Enter) }));
    assert_eq!(given(&mut person), []);
    is_nowhere(&mut person);
    person.waits(1_000);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some(("9sk_live_4eC39".to_owned(), Keep::Command))]);
}

/// What was on its way when the card came is for nobody, and most likely the secret itself.
#[test]
fn a_paste_before_the_card_could_be_read_goes_nowhere() {
    let mut person = asked_with(json!({}));
    person.app.input(Input::Paste(VALUE.into()));
    let screen = person.screen();
    assert!(screen.contains("Please paste it again"), "{screen}");
    is_nowhere(&mut person);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), []);
    the_prompt_is_empty(&mut person);
}

/// The clipboard takes a moment. When the card is gone meanwhile, the secret must not land in the prompt.
#[test]
fn the_clipboard_comes_too_late_for_the_card() {
    let mut person = asked();
    person.press(Code::Enter);
    person.ctrl('v');
    assert!(person.app.take_effects().iter().any(|effect| matches!(effect, Effect::TakeClipboard)));
    person.sees(
        None,
        json!({"type": "secret_answered", "request_id": "s1", "name": "STRIPE_KEY", "given": false}),
    );
    person.app.clipboard(VALUE.into());
    let screen = person.screen();
    assert!(screen.contains("The card is gone, so nothing was pasted"), "{screen}");
    is_nowhere(&mut person);
    // The next one is an ordinary paste again.
    person.ctrl('v');
    person.app.clipboard("hello there".into());
    assert!(person.screen().contains("hello there"), "{}", person.screen());
}

#[test]
fn esc_goes_back_and_then_says_no() {
    let mut person = asked();
    person.types(VALUE);
    let screen = person.press(Code::Escape);
    assert!(screen.contains("Don't give it") && !screen.contains("•"), "{screen}");
    assert_eq!(given(&mut person), []);
    // Nothing of it comes back when the field is opened again.
    person.press(Code::Enter);
    person.press(Code::Enter);
    assert!(person.screen().contains("nothing in the field yet"), "{}", person.screen());
    person.press(Code::Escape);
    person.press(Code::Escape);
    assert_eq!(given(&mut person), [None]);
    assert!(person.sent().is_empty(), "a no is a call too, and no command");
}

/// Ctrl+C has the same meaning as everywhere, and what was typed is gone with the card.
#[test]
fn an_interrupt_closes_the_card() {
    let mut person = asked();
    person.types(VALUE);
    person.ctrl('c');
    person.sees(
        None,
        json!({"type": "secret_answered", "request_id": "s1", "name": "STRIPE_KEY", "given": false}),
    );
    let screen = person.screen();
    assert!(
        !screen.contains("A secret is needed") && screen.contains("$STRIPE_KEY was not given"),
        "{screen}"
    );
    the_prompt_is_empty(&mut person);
}

/// The first click on an answer marks it, and the second gives the value.
#[test]
fn a_click_never_gives_it() {
    let mut person = asked();
    person.types(VALUE);
    let words = "Give it, also for the same command";
    let screen = person.screen();
    let at = |line: &str| line.find(words).map(|at| line[..at].chars().count());
    let (row, col) = screen.lines().enumerate().find_map(|(row, line)| Some((row, at(line)?))).unwrap();
    let click = |person: &mut Person| {
        person.waits(2_000);
        person.screen();
        for kind in [MouseKind::Press, MouseKind::Release] {
            person.app.input(Input::Mouse(Mouse { kind, col, row }));
        }
        person.screen();
    };
    click(&mut person);
    assert_eq!(given(&mut person), []);
    let after = person.screen();
    let row_now = after.lines().position(|line| line.contains(words));
    assert_eq!(row_now, Some(row), "the answer moved away from under the pointer\n{screen}\n{after}");
    click(&mut person);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Session))]);
}

/// Where it can do harm, Enter by itself gives nothing.
#[test]
fn a_risky_one_wants_a_choice() {
    let mut person = asked_with(json!({"destructive": true, "reason": "It deletes a database"}));
    person.waits(2_000);
    let screen = person.screen();
    assert!(screen.contains("It deletes a database"), "{screen}");
    person.types(VALUE);
    person.press(Code::Enter);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), []);
    assert!(person.screen().contains("Choose first for how long"), "{}", person.screen());
    person.press(Code::Down);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Command))]);
}

/// A question about a command that wants a secret says which one it gets and where it can send it, and offers
/// no rule for ever.
#[test]
fn a_command_that_wants_one_says_so() {
    let mut person = Person::new();
    person.size = (100, 40);
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r1", "reason": "it gets a secret",
            "call": {"id": "c1", "name": "Bash", "arguments": "{}"}, "suggested_rule": "Bash(stripe:*)",
            "access": {"kind": "execute", "command": "stripe payments list", "cwd": "/work/shop"},
            "secret": {"names": ["STRIPE_KEY"], "reach": {"kind": "anywhere"}, "keep": ["command", "session"]}}),
    );
    person.screen();
    person.waits(2_000);
    let screen = person.screen();
    assert!(screen.contains("$STRIPE_KEY") && screen.contains("can send it anywhere"), "{screen}");
    assert!(!screen.contains("commands that start with"), "{screen}");
}
