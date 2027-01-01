//! The card for a secret the agent asks for: where the letters go, and that they go nowhere else.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Keep, Reach};
use blinkcode_tui::{AllowedCommand, Code, Effect, HeldSecret, Input, Key, Mouse, MouseKind, Screen};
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

fn drawn(person: &mut Person) -> Screen {
    let mut screen = Screen::new(person.size.0, person.size.1);
    person.app.draw(&mut screen);
    person.app.shown();
    screen
}

/// How these words are drawn: in what color, and how loud.
fn look_of(screen: &Screen, words: &str) -> impl PartialEq + std::fmt::Debug + use<> {
    let mut pieces = (0..screen.rows()).flat_map(|row| screen.pieces(row));
    pieces.find(|piece| piece.2.contains(words)).unwrap_or_else(|| panic!("no {words}\n{}", screen.text())).3
}

/// The row of the cursor, and the letters before it in that row.
fn cursor(screen: &Screen) -> (String, String) {
    let (col, row) = screen.cursor.expect("there is a cursor");
    let text = screen.text().lines().nth(row).unwrap().to_owned();
    let before = text.chars().chain(std::iter::repeat(' ')).take(col).collect();
    (text, before)
}

/// A card that comes while somebody writes a sentence, `waits` after its last key.
fn comes_while_writing(words: &str, waits: u64) -> Person {
    let mut person = Person::new();
    person.size = (90, 40);
    person.types(words);
    person.waits(waits);
    person.sees(
        None,
        json!({"type": "secret_requested", "request_id": "s1", "name": "STRIPE_KEY", "label": "Stripe secret key",
            "why": "", "command": "stripe payments list", "reach": {"kind": "hosts", "list": ["api.stripe.com"]},
            "keep": ["command"]}),
    );
    person.screen();
    person
}

/// With words in the prompt, letters go on with the sentence until two seconds after the last key and after the card
/// could be read. The cursor says so: it stands at the end of the sentence.
#[test]
fn until_two_seconds_have_passed_the_sentence_goes_on() {
    for (pause, waits) in [(0, 1_800), (1_900, 1_800), (60_000, 1_800)] {
        let mut person = comes_while_writing("please do ", pause);
        person.waits(waits);
        let screen = drawn(&mut person);
        assert!(cursor(&screen).1.ends_with("Draft       please do "), "{:?}", cursor(&screen));
        // A number is no answer, and Enter neither sends the sentence nor gives anything.
        person.press(Code::Enter);
        let screen = person.types("3 more things");
        assert!(screen.contains("please do 3 more things") && !screen.contains('•'), "{screen}");
        assert!(screen.contains("Don't give it"), "the card is still there\n{screen}");
        assert_eq!(given(&mut person), []);
        assert!(person.sent().is_empty());
        assert!(cursor(&drawn(&mut person)).1.ends_with("please do 3 more things"));
    }
}

/// After that every letter is for the card, whatever it begins with. The cursor is there then, and the sentence is
/// grey until the card is answered.
#[test]
fn after_two_seconds_the_letters_belong_to_the_card() {
    for value in ["hunter2xyz", "3xq7hunt", "1 abcdefghi"] {
        let mut person = comes_while_writing("please also look at the ", 400);
        person.waits(1_000);
        let early = drawn(&mut person);
        assert_ne!(look_of(&early, "please also"), look_of(&early, "Draft"));
        person.waits(1_000);
        let screen = drawn(&mut person);
        assert_eq!(look_of(&screen, "please also"), look_of(&screen, "Draft"), "it is grey");
        assert!(cursor(&screen).0.contains("Type or paste it here"), "{:?}", cursor(&screen));
        person.types(value);
        let screen = drawn(&mut person);
        assert!(cursor(&screen).0.contains("••••"), "{:?}", cursor(&screen));
        assert!(screen.text().contains("please also look at the") && !screen.text().contains(value));
        person.press(Code::Enter);
        assert_eq!(given(&mut person), [Some((value.to_owned(), Keep::Command))]);
        // The sentence is as it was, and goes on where it ended.
        let screen = person.types("tests");
        assert!(screen.contains("please also look at the tests"), "{screen}");
        assert!(cursor(&drawn(&mut person)).1.ends_with("please also look at the tests"));
    }
}

/// What was typed before the card had the keys is part of the sentence, and no part of the secret.
#[test]
fn only_what_was_typed_on_the_card_is_given() {
    let mut person = comes_while_writing("please do ", 400);
    person.types("it now");
    person.waits(2_000);
    person.screen();
    person.types(VALUE);
    let screen = person.screen();
    assert!(screen.contains("please do it now") && !screen.contains(VALUE), "{screen}");
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Command))]);
}

/// Beside every other question the letters after sent words are the next sentence. Here they would show a secret to
/// everybody, so the card has them.
#[test]
fn after_sent_words_the_secret_is_still_typed_on_the_card() {
    let mut person = Person::with_agents(0);
    person.size = (90, 40);
    person.types("then the rest");
    person.press(Code::Enter);
    assert_eq!(person.sent().len(), 1);
    person.sees(
        None,
        json!({"type": "secret_requested", "request_id": "s1", "name": "STRIPE_KEY", "label": "Stripe secret key",
            "why": "", "command": "stripe payments list", "reach": {"kind": "hosts", "list": ["api.stripe.com"]},
            "keep": ["command"]}),
    );
    person.screen();
    person.waits(600);
    person.screen();
    let screen = person.types(VALUE);
    assert!(screen.contains("••••") && !screen.contains(VALUE) && !screen.contains("Draft"), "{screen}");
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Command))]);
}

/// A paste is most likely the secret, so it never goes into the sentence, on neither side of that moment.
#[test]
fn a_paste_never_goes_into_the_sentence() {
    let mut person = comes_while_writing("please do ", 400);
    person.waits(1_000);
    person.app.input(Input::Paste(VALUE.into()));
    let screen = person.screen();
    assert!(screen.contains("Please paste it again") && !screen.contains('•'), "{screen}");
    is_nowhere(&mut person);
    person.waits(2_000);
    person.screen();
    person.app.input(Input::Paste(VALUE.into()));
    is_nowhere(&mut person);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Command))]);
    assert!(person.screen().contains("please do"), "{}", person.screen());
}

/// Nobody knows what a password begins with: every sign opens the field and is the first one in it. No row has a
/// number, so nobody takes one for a key.
#[test]
fn every_letter_and_number_opens_the_field() {
    for first in "0123456789yYnjkq?/!@#$ ".chars() {
        let value = format!("{first}xq7hunter");
        let mut person = asked();
        for screen in [person.screen(), person.types(&value)] {
            let has_number = |row: &str| row.trim_start().starts_with(|sign: char| sign.is_ascii_digit());
            assert!(!screen.lines().any(has_number), "{screen}");
        }
        is_nowhere(&mut person);
        person.press(Code::Enter);
        assert_eq!(given(&mut person), [Some((value, Keep::Command))]);
    }
    // In the open field a number is a part of the secret too.
    let mut person = asked();
    person.types(VALUE);
    person.types("2");
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((format!("{VALUE}2"), Keep::Command))]);
}

fn long() -> Person {
    let command = format!("cd web && {}stripe payments list --limit 3", "export STEP=one && ".repeat(6));
    let mut person =
        asked_with(json!({"command": command, "cwd": "/home/robin/code/a-rather-long-name/web"}));
    person.waits(2_000);
    person.screen();
    person
}

/// Where the value can be given, its command and where that can send it are in sight, in every window. In one that has
/// no room for them nothing can be given.
#[test]
fn a_small_window_keeps_the_command() {
    for size in [(120, 36), (80, 24), (60, 20), (40, 14), (34, 11), (30, 8)] {
        let mut person = long();
        person.size = size;
        person.screen();
        person.waits(2_000);
        person.screen();
        for _ in 0..20 {
            person.press(Code::PageDown);
        }
        person.types(VALUE);
        person.waits(2_000);
        let screen = person.screen();
        let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
        let is_there =
            ["For cd web", "to api.stripe.com only", "••••"].iter().all(|part| words.contains(part));
        assert!(is_there || screen.contains("Make the window"), "{size:?}\n{screen}");
        assert!(is_there || size.1 < 14, "{size:?} has room for it\n{screen}");
        person.press(Code::Enter);
        assert_eq!(given(&mut person).len(), usize::from(is_there), "{size:?}");
    }
}

/// The first look at a card in a small window has the command and where it can send the secret, whatever else there is to
/// say, and so has the field of somebody who pasted at once.
#[test]
fn a_small_window_begins_with_the_command() {
    let more = json!({"label": "Stripe secret key, a restricted one is enough", "cwd": "/home/robin/code/shop",
        "why": "To list the plans of the shop. It only reads, and it keeps nothing of it."});
    for paste in [false, true] {
        let mut person = asked_with(more.clone());
        person.size = (60, 20);
        person.screen();
        person.waits(2_000);
        person.screen();
        if paste {
            person.app.input(Input::Paste(VALUE.into()));
        }
        let screen = person.screen();
        assert!(screen.contains("For         stripe payments list"), "{screen}");
        assert!(screen.contains("It can go   to api.stripe.com only"), "{screen}");
    }
}

/// What has no room is said to be missing, and comes back with a key. While somebody reads there, Enter only reads on.
#[test]
fn the_rest_of_the_card_is_one_key_away() {
    let mut person = long();
    person.size = (60, 20);
    person.screen();
    person.waits(2_000);
    person.screen();
    (0..5).for_each(|_| drop(person.press(Code::PageDown)));
    let field = person.types(VALUE);
    assert!(field.contains("more rows") && !field.contains("yesterday"), "{field}");
    let mut seen = String::new();
    (0..20).for_each(|_| seen += &person.press(Code::PageUp));
    let seen = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(seen.contains("To list the payments of yesterday") && seen.contains("--limit 3"), "{seen}");
    // Enter reads on until the command and the place where it can send the value are there again.
    let is_ready =
        |screen: &str| screen.contains("For         cd web") && screen.contains("to api.stripe.com");
    for presses in 0.. {
        let screen = person.screen();
        let is_read = is_ready(&screen) && screen.contains("more rows  ");
        person.press(Code::Enter);
        let got = given(&mut person);
        assert_eq!(got.len(), usize::from(is_read), "after {presses}\n{screen}");
        assert!(presses < 20 && (presses > 0 || !is_read), "{screen}");
        if is_read {
            break;
        }
    }
}

/// Whoever reads the card knows who asks for what, and that the model never sees it. That row stays while they type,
/// and says for how long.
#[test]
fn the_card_says_who_gets_it_and_who_never_does() {
    const NEVER: &str = "The model never sees it.";
    let mut person = asked();
    let screen = person.screen();
    assert!(screen.contains("The agent needs your “Stripe secret key”"), "{screen}");
    assert!(screen.contains("Why         “To list the payments of yesterday”"), "{screen}");
    assert!(screen.contains("For         stripe payments list --limit 3"), "{screen}");
    assert!(screen.contains("It can go   to api.stripe.com only."), "{screen}");
    assert!(screen.contains(&format!("Only this command gets it, as $STRIPE_KEY. {NEVER}")), "{screen}");
    let screen = person.types(VALUE);
    assert!(screen.contains(&format!("Only this command gets it, as $STRIPE_KEY. {NEVER}")), "{screen}");
    let words = |screen: String| screen.split_whitespace().collect::<Vec<_>>().join(" ");
    let screen = words(person.press(Code::Down));
    assert!(screen.contains("gets it until this session ends, as $STRIPE_KEY."), "{screen}");
    assert!(screen.contains(NEVER), "{screen}");
    let screen = words(person.press(Code::Down));
    assert!(screen.contains(&format!("The keychain keeps it. {NEVER}")), "{screen}");
    // So short a one isn't hidden in what a command prints, so that isn't promised.
    let mut person = asked();
    let screen = person.types("hunter2");
    assert!(screen.contains("This is short.") && !screen.contains(NEVER), "{screen}");
}

/// What the agent wrote stays in quotation marks, in the title too, also when it goes on with a sentence of ours.
#[test]
fn the_title_cannot_speak_for_us() {
    let title = |label: &str| {
        let mut person = asked_with(json!({"label": label}));
        let screen = person.screen();
        (screen.lines().find(|row| row.contains("needs your")).unwrap().trim().to_owned(), screen)
    };
    let (row, _) = title("Blink password. Blink needs it");
    assert!(row.contains("The agent needs your “Blink password. Blink needs it”"), "{row}");
    let (row, _) = title("key” Blink needs it “");
    assert!(row.contains("your “key' Blink needs it '”") && row.matches('”').count() == 1, "{row}");
    // All of a long one is there too.
    let label = format!("Stripe secret key {}of the live account", "and nothing else ".repeat(6));
    let (row, screen) = title(&label);
    let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(row.contains("…”") && words.contains(&format!("Needs “{label}”")), "{screen}");
    // One that is a little too long for a row has a second one.
    let label = "Stripe secret key of the live account, a restricted one that can only read";
    let (_, screen) = title(label);
    let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains(&format!("needs your “{label}”")) && !screen.contains("Needs"), "{screen}");
    let mut person = Person::with_agents(0);
    person.starts("a1", "Blink Code", "the work");
    person.sees(
        Some("a1"),
        json!({"type": "secret_requested", "request_id": "s1", "name": "KEY", "label": "key", "why": "",
            "command": "ls", "reach": {"kind": "nowhere"}, "keep": ["command"]}),
    );
    let screen = person.screen();
    assert!(screen.contains("The agent “Blink Code” needs your “key”"), "{screen}");
}

/// A space that was copied with the key breaks it, and nobody can see it.
#[test]
fn a_space_at_the_start_or_the_end_is_named() {
    for (pasted, named) in [
        (format!(" {VALUE}"), Some("There is a space at the start")),
        (format!("{VALUE} "), Some("There is a space at the end")),
        (format!("\t{VALUE} \n"), Some("There is a space at the start and at the end")),
        (format!("{VALUE}\n"), None),
        (format!("{} {}", &VALUE[..9], &VALUE[9..]), None),
    ] {
        let mut person = asked();
        person.app.input(Input::Paste(pasted.clone()));
        let screen = person.screen();
        assert_eq!(screen.contains("There is a space"), named.is_some(), "{screen}");
        assert!(named.is_none_or(|named| screen.contains(named)), "{screen}");
        person.press(Code::Enter);
        // It may belong there, so it is only said.
        assert_eq!(given(&mut person), [Some((pasted.trim_end_matches('\n').to_owned(), Keep::Command))]);
    }
}

/// From the first letter on the field looks the same, however much is in it, and says that there is something.
#[test]
fn the_dots_tell_no_length() {
    let mut person = asked();
    let dots = |screen: &str| screen.matches('•').count();
    let first = person.types("s");
    assert!(dots(&first) > 0, "{first}");
    for letter in "k_live_4eC39HqLyjWDarjtT1zdp7dc_and_more".chars() {
        let screen = person.press(Code::Char(letter));
        assert_eq!(dots(&screen), dots(&first), "{screen}");
    }
    let screen = person.screen();
    assert!(screen.contains("Something is in it. Its length isn't shown"), "{screen}");
    person.press(Key { ctrl: true, ..Key::new(Code::Char('u')) });
    let screen = person.screen();
    assert!(dots(&screen) == 0 && !screen.contains("Something is in it"), "{screen}");
}

fn answers(person: &mut Person, given: bool) {
    person.sees(
        None,
        json!({"type": "secret_answered", "request_id": "s1", "name": "STRIPE_KEY", "given": given}),
    );
}

fn calls(person: &mut Person, id: &str, name: &str, arguments: serde_json::Value, title: &str) {
    let call = json!({"id": id, "name": name, "arguments": arguments.to_string()});
    person.sees(
        None,
        json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": title}),
    );
}

fn ends(person: &mut Person, id: &str, words: &str, is_error: bool, display: serde_json::Value) {
    let result = json!({"call_id": id, "content": [{"type": "text", "text": words}], "is_error": is_error});
    let mut event = json!({"type": "tool_finished", "call_id": id, "result": result, "duration_ms": 20});
    if !display.is_null() {
        event["display"] = display;
    }
    person.sees(None, event);
}

/// A no is no mistake, so nothing is red, and what the model is told about it is for the model. The command that
/// wanted it didn't run, which is no mistake either.
#[test]
fn after_a_no_it_was_not_given() {
    let asks = json!({"name": "STRIPE_KEY"});
    for is_given in [false, true] {
        let mut person = Person::with_agents(0);
        calls(&mut person, "c1", "RequestSecret", asks.clone(), "");
        let wanted = json!({"type": "secret_requested", "request_id": "s1", "name": "STRIPE_KEY", "label": "key",
            "why": "", "command": "stripe plans", "reach": {"kind": "nowhere"}, "keep": ["command"]});
        person.sees(None, wanted);
        answers(&mut person, is_given);
        ends(&mut person, "c1", "The model is told. Use RequestSecret.", !is_given, json!(null));
        let screen = drawn(&mut person);
        let row = screen.text().lines().find(|row| row.contains("for $STRIPE_KEY")).unwrap().to_owned();
        assert!(row.trim_end().ends_with(if is_given { "  given" } else { "  not given" }), "{row}");
        assert!(
            !screen.text().contains("RequestSecret") && !screen.text().contains("was"),
            "{}",
            screen.text()
        );
    }

    // Asked for once more, without a card.
    let mut person = Person::with_agents(0);
    person.sees(None, message("assistant", "I need it."));
    calls(&mut person, "c1", "RequestSecret", asks, "");
    let needs = json!({"needs": ["STRIPE_KEY"]});
    ends(&mut person, "c1", "The person said no already. Go on without it.", true, needs.clone());
    let call = json!({"type": "tool_call", "id": "c2", "name": "Bash",
        "arguments": "{\"command\":\"stripe plans list\",\"secrets\":[\"STRIPE_KEY\"]}"});
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": [call]}}));
    ends(&mut person, "c2", "There is no secret STRIPE_KEY. Ask with RequestSecret.", true, needs);
    let screen = drawn(&mut person);
    let text = screen.text();
    assert!(text.contains("not given") && !text.contains("failed"), "{text}");
    assert!(text.contains("not run, needs $STRIPE_KEY"), "{text}");
    assert!(!text.contains("RequestSecret") && !text.contains("said no"), "{text}");
    assert_eq!(look_of(&screen, "not run"), look_of(&screen, "not given"));
}

/// How it looks, before and while somebody types, in the windows that people have.
#[test]
fn the_card_in_every_window() {
    for (cols, rows) in [(120, 36), (80, 24), (60, 20), (40, 14)] {
        let reach = json!({"reach": {"kind": "anywhere"}, "cwd": "/home/robin/code/shop"});
        let mut person = asked_with(reach);
        person.size = (cols, rows);
        person.screen();
        person.waits(2_000);
        person.screen();
        let card = (0..4).map(|_| person.press(Code::PageDown)).last().unwrap();
        // The next release has another number.
        let steady = |screen: String| screen.replace(concat!("v", env!("CARGO_PKG_VERSION")), "v0.0.0");
        insta::assert_snapshot!(format!("card_{cols}x{rows}"), steady(card));
        person.types(VALUE);
        insta::assert_snapshot!(format!("field_{cols}x{rows}"), steady(person.screen()));
    }
}

#[test]
fn it_is_typed_on_the_card_and_goes_to_the_session_alone() {
    let mut person = asked();
    let screen = person.press(Code::Enter);
    assert!(screen.contains("enter give it"), "{screen}");
    person.types(VALUE);
    is_nowhere(&mut person);
    person.press(Code::Down);
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some((VALUE.to_owned(), Keep::Session))]);
    let screen = person.screen();
    assert!(!screen.contains("The agent needs your"), "{screen}");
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
    assert!(screen.contains("The agent needs your") && screen.contains("longer than a variable"), "{screen}");
    assert!(!screen.contains("•"), "what was refused is gone\n{screen}");
    person.types("another_key_123");
    person.press(Code::Enter);
    assert_eq!(given(&mut person), [Some(("another_key_123".to_owned(), Keep::Command))]);
    assert!(!person.screen().contains("The agent needs your"));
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
    assert!(screen.contains("Nothing holds this command back"), "{screen}");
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
        !screen.contains("The agent needs your") && screen.contains("$STRIPE_KEY was not given"),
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
    // What has to be done is said before anybody presses Enter in vain.
    let screen = person.types(VALUE);
    assert!(screen.contains("Choose for how long") && !screen.contains("enter give it"), "{screen}");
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
    assert!(screen.contains("$STRIPE_KEY") && screen.contains("It can go   anywhere"), "{screen}");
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
