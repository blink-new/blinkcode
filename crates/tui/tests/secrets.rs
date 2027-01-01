//! The card for a secret the agent asks for: where the letters go, and that they go nowhere else.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Keep, Reach};
use blinkcode_tui::{AllowedCommand, Code, Effect, HeldSecret, Input, Key, Mouse, MouseKind};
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

/// What the session got. It takes every answer.
fn given(person: &mut Person) -> Vec<Option<(String, Keep)>> {
    let mut out = Vec::new();
    for effect in person.app.take_effects() {
        if let Effect::GiveSecret { request_id, given } = effect {
            assert_eq!(request_id, "s1");
            out.push(given.map(|(value, keep)| (value.0.expose().to_owned(), keep)));
            person.app.secret_given(&request_id, Ok(()));
        }
    }
    out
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

/// 4S3: with words in the prompt the card waits as every question does. Until then the keys go on with the sentence,
/// and after it the numbers that stand there count.
#[test]
fn with_words_in_the_prompt_the_card_waits_longer() {
    let mut person = Person::new();
    person.size = (90, 40);
    person.types("please do ");
    person.waits(1_900);
    person.sees(
        None,
        json!({"type": "secret_requested", "request_id": "s1", "name": "STRIPE_KEY", "label": "Stripe secret key",
            "why": "", "command": "stripe payments list", "reach": {"kind": "hosts", "list": ["api.stripe.com"]},
            "keep": ["command"]}),
    );
    person.screen();
    person.waits(1_500);
    let screen = person.types("1 more thing");
    assert!(screen.contains("please do 1 more thing") && !screen.contains("Nobody sees it"), "{screen}");
    person.waits(2_000);
    person.screen();
    let screen = person.press(Code::Char('1'));
    assert!(screen.contains("Nobody sees it"), "the field is open\n{screen}");
    assert_eq!(given(&mut person), []);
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

/// Beside every other question the letters after sent words are the next sentence, for as long as somebody likes. Here
/// they would show a secret to everybody, so the card has them.
#[test]
fn after_sent_words_the_secret_is_still_typed_on_the_card() {
    for pause in [0, 1_000, 2_900] {
        let mut person = Person::with_agents(0);
        person.size = (90, 40);
        person.types("then the rest");
        person.press(Code::Enter);
        assert_eq!(person.sent().len(), 1);
        person.waits(pause);
        person.sees(
            None,
            json!({"type": "secret_requested", "request_id": "s1", "name": "STRIPE_KEY",
                "label": "Stripe secret key", "why": "", "command": "stripe payments list",
                "reach": {"kind": "hosts", "list": ["api.stripe.com"]}, "keep": ["command"]}),
        );
        person.screen();
        person.waits(600);
        person.screen();
        let screen = person.types(VALUE);
        assert!(screen.contains("••••") && !screen.contains(VALUE) && !screen.contains("Draft"), "{screen}");
        person.press(Code::Enter);
        assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Command))]);
    }
}

/// Which secret goes where stands in the reason, so a small window drops everything else first.
#[test]
fn the_reason_for_a_command_with_a_secret_stays() {
    for size in [(120, 36), (80, 24), (60, 20)] {
        let mut person = Person::with_agents(0);
        person.size = size;
        person.sees(
            None,
            json!({"type": "permission_requested", "request_id": "r1", "reason": "It gets $STRIPE_KEY",
                "call": {"id": "c1", "name": "Bash", "arguments": "{}"},
                "access": {"kind": "execute", "command": "stripe payments list", "cwd": "/work/shop"},
                "secret": {"names": ["STRIPE_KEY"], "reach": {"kind": "anywhere"}, "keep": ["command"]}}),
        );
        let screen = person.screen();
        assert!(
            screen.contains("It gets $STRIPE_KEY") && screen.contains("stripe payments list"),
            "{screen}"
        );
    }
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
    assert!(person.app.take_effects().iter().any(|effect| matches!(effect, Effect::TakeClipboard(_))));
    person.sees(
        None,
        json!({"type": "secret_answered", "request_id": "s1", "name": "STRIPE_KEY", "given": false}),
    );
    person.app.pasted(None, VALUE.into());
    let screen = person.screen();
    assert!(screen.contains("The card is gone, so nothing was pasted"), "{screen}");
    is_nowhere(&mut person);
    // The next one is an ordinary paste again.
    person.ctrl('v');
    person.app.pasted(None, "hello there".into());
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

/// The agent waits until the session has an answer. So a card whose answer wasn't taken can't just be gone.
#[test]
fn an_answer_that_was_refused_keeps_the_card() {
    let mut person = asked();
    person.types(VALUE);
    person.press(Code::Enter);
    let effects = person.app.take_effects();
    assert!(effects.iter().any(|effect| matches!(effect, Effect::GiveSecret { given: Some(_), .. })));
    // The same key again before the session has said something gives nothing a second time.
    person.press(Code::Enter);
    assert!(person.app.take_effects().is_empty());
    person.app.secret_given("s1", Err("This is longer than a variable can be.".into()));
    let screen = person.screen();
    assert!(screen.contains("A secret is needed") && screen.contains("longer than a variable"), "{screen}");
    assert!(!screen.contains("•"), "what was refused is gone\n{screen}");
    person.types("another_key_123");
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some(("another_key_123".to_owned(), Keep::Command))]);
    assert!(!person.screen().contains("A secret is needed"));
}

/// The walls opened more than the card had shown, so the same question comes again with other words. What was typed
/// for the first one isn't in it.
#[test]
fn a_second_card_for_the_same_call_begins_anew() {
    let mut person = asked();
    person.types(VALUE);
    person.press(Code::Enter);
    assert_eq!(given(&mut person).len(), 1);
    person.sees(
        None,
        json!({"type": "secret_answered", "request_id": "s1", "name": "STRIPE_KEY", "given": true}),
    );
    person.sees(
        None,
        json!({"type": "secret_requested", "request_id": "s2", "name": "STRIPE_KEY", "label": "Stripe secret key",
            "why": "", "command": "stripe payments list --limit 3", "reach": {"kind": "anywhere"},
            "keep": ["command"]}),
    );
    person.screen();
    // The Enter of somebody who thinks that the first card is still there.
    person.app.input(Input::Key(Code::Enter.into()));
    person.waits(2_000);
    let screen = person.screen();
    assert!(screen.contains("Nothing holds this command"), "{screen}");
    assert!(screen.contains("Type or paste it") && !screen.contains("•"), "{screen}");
    assert!(!person.app.take_effects().iter().any(|effect| matches!(effect, Effect::GiveSecret { .. })));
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
    let words = "Give it to this command until this session ends";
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

/// Somebody whose program knows a key when it sees one.
fn writer() -> Person {
    let mut person = Person::new();
    person.size = (90, 40);
    person.app.set_finds_keys(|text| {
        let end = |at: usize| text[at..].find([' ', '\n']).map_or(text.len(), |length| at + length);
        text.match_indices("sk_live_").map(|(at, _)| at..end(at)).collect()
    });
    person
}

fn asks_about_key(person: &mut Person, prompt: &str) -> String {
    person.app.input(Input::Paste(prompt.into()));
    person.screen();
    person.press(Code::Enter);
    let screen = person.screen();
    assert!(person.sent().is_empty(), "{screen}");
    person.waits(2_000);
    person.screen()
}

fn prompts(person: &mut Person) -> String {
    let is_prompt = |command: &Command| matches!(command, Command::Prompt { .. });
    format!("{:?}", person.sent().iter().filter(|command| is_prompt(command)).collect::<Vec<_>>())
}

fn kept_keys(person: &mut Person) -> Vec<(String, String)> {
    let effects = person.app.take_effects().into_iter();
    let keys = effects.filter_map(|effect| match effect {
        Effect::KeepKeys { keys, .. } => Some(keys),
        _ => None,
    });
    keys.flatten().map(|(name, value)| (name, value.0.expose().to_owned())).collect()
}

/// A key in a prompt would go to the model and its provider. Its name does as well.
#[test]
fn a_key_in_a_prompt_goes_out_as_a_name() {
    let mut person = writer();
    let screen = asks_about_key(&mut person, &format!("list my payments with {VALUE} please"));
    assert!(screen.contains("There is a key in your prompt"), "{screen}");
    assert!(screen.contains("Send only the name, $STRIPE_KEY"), "{screen}");
    person.press(Code::Enter);
    assert_eq!(kept_keys(&mut person), [("STRIPE_KEY".to_owned(), VALUE.to_owned())]);
    assert!(person.sent().is_empty(), "nothing goes out before the key is kept");
    person.app.keys_kept(Ok(()), false);
    let sent = prompts(&mut person);
    assert!(sent.contains("list my payments with $STRIPE_KEY (a secret) please"), "{sent}");
    // Neither the file of prompts nor Up has it.
    assert!(!sent.contains("4eC39") && !format!("{:?}", person.app.take_effects()).contains("4eC39"));
    let screen = person.press(Code::Up);
    assert!(screen.contains("$STRIPE_KEY (a secret)") && !screen.contains("4eC39"), "{screen}");
}

/// The next sentence begins with a 2, and the key would go out as it is.
#[test]
fn a_sentence_right_after_it_sends_no_key() {
    for pause in [0, 600, 1_800] {
        let mut person = writer();
        person.app.input(Input::Paste(format!("list my payments with {VALUE}")));
        person.screen();
        person.press(Code::Enter);
        person.screen();
        person.waits(pause);
        person.types("2 more things");
        assert!(person.sent().is_empty(), "{pause}: {}", person.screen());
    }
}

/// It can't be kept, so nothing is sent and the prompt is as it was.
#[test]
fn a_key_that_was_not_kept_stays_in_the_prompt() {
    let mut person = writer();
    asks_about_key(&mut person, &format!("use {VALUE}"));
    person.press(Code::Enter);
    person.app.keys_kept(Err("The keychain is locked".into()), false);
    let screen = person.screen();
    assert!(screen.contains("The keychain is locked") && screen.contains(VALUE), "{screen}");
    assert!(person.sent().is_empty());
}

/// It is the person's own key: one answer, and the same key is no question again.
#[test]
fn a_key_can_be_sent_as_it_is() {
    let mut person = writer();
    asks_about_key(&mut person, &format!("is {VALUE} still good?"));
    person.press(Code::Char('2'));
    assert!(prompts(&mut person).contains(VALUE));
    // The file of prompts is there for all sessions, and gets none.
    let effects = person.app.take_effects();
    assert!(!effects.iter().any(|effect| matches!(effect, Effect::Remember { .. })));
    person.app.input(Input::Paste(format!("and {VALUE} now?")));
    person.press(Code::Enter);
    assert!(prompts(&mut person).contains(VALUE), "{}", person.screen());

    let mut person = writer();
    asks_about_key(&mut person, &format!("is {VALUE} still good?"));
    let screen = person.press(Code::Escape);
    assert!(person.sent().is_empty() && screen.contains(VALUE), "{screen}");
}

/// Also in a long paste that stands there as a chip, and for a prompt that waits for the end of the turn.
#[test]
fn a_key_in_a_long_paste_is_found_too() {
    let mut person = writer();
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    let lines: String = (0..40).map(|n| format!("line {n}\n")).collect();
    person.app.input(Input::Paste(format!("{lines}KEY={VALUE}\n{lines}")));
    person.press(Code::Tab);
    person.waits(2_000);
    let screen = person.screen();
    assert!(screen.contains("Send only the name, $KEY"), "{screen}");
    person.press(Code::Enter);
    assert_eq!(kept_keys(&mut person).len(), 1);
    person.app.keys_kept(Ok(()), true);
    person.turn_ends();
    person.screen();
    let sent = prompts(&mut person);
    assert!(sent.contains("KEY=$KEY (a secret)") && !sent.contains("4eC39"), "{sent}");
}

/// The page says what there is and never what it holds, and takes one away.
#[test]
fn the_page_of_secrets_lists_them_and_removes_one() {
    let mut person = writer();
    person.types("/secrets");
    person.press(Code::Enter);
    assert!(person.app.take_effects().iter().any(|effect| matches!(effect, Effect::Secrets)));
    let secret = |name: &str, keep, allowed| HeldSecret { name: name.into(), keep, allowed };
    let command = |reach| AllowedCommand {
        command: "stripe payments list".into(),
        folder: "~/code/shop".into(),
        reach,
    };
    let host = Reach::Hosts { list: vec!["api.stripe.com".into()] };
    person.app.show_secrets(vec![
        secret("STRIPE_KEY", Keep::Session, vec![command(host), command(Reach::Anywhere)]),
        secret("DEPLOY_TOKEN", Keep::Project, Vec::new()),
    ]);
    let screen = person.screen();
    for words in [
        "$STRIPE_KEY",
        "until this session ends",
        "stripe payments list",
        "in ~/code/shop",
        "can send it to api.stripe.com",
        "can send it anywhere",
        "$DEPLOY_TOKEN",
        "in the keychain, for this project",
        "x remove",
    ] {
        assert!(screen.contains(words), "{words} is missing in\n{screen}");
    }
    person.waits(2_000);
    person.screen();
    person.press(Code::Down);
    person.press(Code::Char('x'));
    let removed = person.app.take_effects();
    assert!(
        removed.iter().any(|effect| matches!(effect, Effect::ForgetSecret(name) if name == "DEPLOY_TOKEN"))
    );
    person.app.show_secrets(Vec::new());
    assert!(person.screen().contains("There are none"), "{}", person.screen());
}

/// In the conversation the call says what was asked for, in the words of a person.
#[test]
fn the_call_says_what_was_asked_for() {
    let mut person = Person::new();
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    let call = json!({"type": "tool_call", "id": "c1", "name": "RequestSecret", "arguments": "{\"name\":\"STRIPE_KEY\"}"});
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": [call]}}));
    let screen = person.screen();
    let words: Vec<&str> = screen.lines().map(str::trim).filter(|row| row.starts_with("Ask ")).collect();
    assert!(words.iter().any(|row| row.contains("for $STRIPE_KEY")), "{screen}");
}

/// In a window that has no room for the card nothing is given, also when the value is typed already. It is there again
/// when the window is.
#[test]
fn a_card_that_cant_be_read_gives_nothing() {
    let mut person = asked();
    person.types(VALUE);
    person.size = (24, 5);
    let screen = person.screen();
    assert!(screen.contains("Make the window"), "{screen}");
    person.waits(2_000);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), []);
    is_nowhere(&mut person);
    person.size = (90, 40);
    person.screen();
    person.app.input(Input::Key(Key::new(Code::Enter)));
    assert_eq!(given(&mut person), [], "it has to be read again");
    person.waits(2_000);
    person.screen();
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Command))]);
}

/// What takes a secret away has to be read first, too.
#[test]
fn a_key_that_comes_too_early_removes_no_secret() {
    let mut person = writer();
    person.types("/secrets");
    person.press(Code::Enter);
    let secret = HeldSecret { name: "KEY".into(), keep: Keep::Session, allowed: Vec::new() };
    person.app.show_secrets(vec![secret]);
    person.screen();
    person.press(Code::Char('x'));
    let effects = person.app.take_effects();
    assert!(!effects.iter().any(|effect| matches!(effect, Effect::ForgetSecret(_))));
}
