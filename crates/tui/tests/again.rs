//! What takes a second press of the same key, and the words that say so.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::Command;
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect, Input, Key};
use serde_json::json;
use support::*;

/// Somebody, the key they press twice, the words after the first time, and what the second one does.
struct Twice {
    person: Person,
    key: Key,
    words: &'static str,
    did: fn(&mut Person) -> bool,
}

const fn with(letter: char, ctrl: bool, alt: bool) -> Key {
    Key { ctrl, alt, ..Key::new(Code::Char(letter)) }
}

fn leaves(person: &mut Person) -> bool {
    person.app.take_effects().iter().any(|effect| matches!(effect, Effect::Quit))
}

fn stops_an_agent(person: &mut Person) -> bool {
    person.sent().iter().any(|command| matches!(command, Command::AgentStop { .. }))
}

/// Every key there is that asks for itself once more.
fn all() -> Vec<Twice> {
    let mut with_draft = Person::new();
    with_draft.types("half a thought");
    let mut with_prompts = Person::with_agents(0);
    with_prompts.turn_ends();
    let agents = || {
        let mut person = Person::with_agents(2);
        person.sent();
        person
    };
    let mut in_list = agents();
    in_list.ctrl('t');
    let mut asked = Person::new();
    let option = |label: &str| json!({"label": label, "description": ""});
    let question = |header: &str| json!({"question": "Which one?", "header": header, "options": [option("Red"), option("Blue")]});
    asked.sees(
        None,
        json!({"type": "question_asked", "request_id": "q", "questions": [question("One"), question("Two")]}),
    );
    asked.screen();
    asked.waits(2_000);
    asked.screen();
    asked.press(Code::Char('1'));
    let twice = |person, key, words, did| Twice { person, key, words, did };
    let escape = Key::new(Code::Escape);
    vec![
        twice(Person::new(), with('c', true, false), "ctrl+c again leaves", leaves),
        twice(Person::new(), with('d', true, false), "ctrl+d again leaves", leaves),
        twice(with_draft, escape, "esc again clear prompt", |person| {
            !person.screen().contains("half a thought")
        }),
        twice(with_prompts, escape, "esc again return to an earlier prompt", |person| {
            person.screen().contains("Go back to before a prompt")
        }),
        twice(agents(), with('x', false, true), "alt+x again stops", stops_an_agent),
        twice(in_list, with('x', true, false), "ctrl+x again stops", stops_an_agent),
        twice(asked, escape, "esc again discard answers", |person| {
            person.sent().iter().any(|command| matches!(command, Command::Answer { .. }))
        }),
    ]
}

/// 2W1: the words stand exactly as long as they are true.
#[test]
fn what_says_again_is_true_as_long_as_it_stands() {
    let (mut stood, mut gone) = (0, 0);
    for wait in [100, 1_500, 2_500, 3_500, 4_500, 5_500, 7_000, 20_000] {
        for Twice { mut person, key, words, did } in all() {
            person.app.take_effects();
            person.sent();
            let screen = person.press(key);
            assert!(screen.contains(words), "{words}\n{screen}");
            assert!(!did(&mut person), "{words}: the first press does nothing");
            person.waits(wait);
            let stands = person.screen().contains(words);
            person.app.input(Input::Key(key));
            assert_eq!(did(&mut person), stands, "{words}, {wait} ms later");
            *(if stands { &mut stood } else { &mut gone }) += 1;
        }
    }
    assert!(stood > 20 && gone > 14, "{stood} times it stood there, and {gone} times it was gone");
}

/// Another key in between is another thought. The words go with it, and the next press is the first one again.
#[test]
fn another_key_takes_the_words_away() {
    for Twice { mut person, key, words, did } in all() {
        person.app.take_effects();
        person.sent();
        person.press(key);
        let screen = person.press(Code::Right);
        assert!(!screen.contains(words), "{words}\n{screen}");
        person.press(key);
        assert!(!did(&mut person), "{words}");
    }
}

/// 2W3: on the first screen the answer to a command goes with the next key, whenever it comes. What the start has to say
/// stays.
#[test]
fn an_answer_on_the_first_screen_goes_with_the_next_key() {
    let answer = |person: &mut Person| {
        person.sees(None, json!({"type": "notice", "text": "Model unchanged. There is no model fake."}));
    };
    let at_start = "1 setting of this project was left out.";
    for is_late in [false, true] {
        let mut person = Person::new();
        person.app.set_models(Vec::new(), false);
        person.sees(None, json!({"type": "notice", "text": at_start}));
        person.types("/model fake");
        person.press(Code::Enter);
        if is_late {
            person.press(Code::Char('x'));
            person.press(Code::Backspace);
        }
        answer(&mut person);
        let screen = person.screen();
        assert!(
            screen.contains("There is no model fake.") && screen.contains("What should we work on?"),
            "{screen}"
        );
        person.waits(1_000);
        person.size = (70, 30);
        assert!(person.screen().contains("There is no model fake."), "{}", person.screen());
        person.press(Code::Char('a'));
        person.waits(if is_late { 20_000 } else { 0 });
        let screen = person.screen();
        assert!(!screen.contains("no model fake"), "late: {is_late}\n{screen}");
        assert!(screen.contains(at_start), "{screen}");
    }
    // In a conversation it stands where it was said, as everything there.
    let mut person = Person::with_agents(0);
    person.app.set_models(Vec::new(), false);
    person.turn_ends();
    person.types("/model fake");
    person.press(Code::Enter);
    answer(&mut person);
    person.press(Code::Char('a'));
    assert!(person.screen().contains("There is no model fake."), "{}", person.screen());
}

/// 2W5: with nothing to go back to, two times Esc says so.
#[test]
fn two_times_esc_without_an_earlier_prompt_says_so() {
    let mut person = Person::new();
    let words = "No earlier prompts in this session";
    assert!(!person.press(Code::Escape).contains(words), "once is what somebody presses to close something");
    let screen = person.press(Code::Escape);
    assert!(screen.contains(words), "{screen}");
    let screen = person.press(Code::Char('a'));
    assert!(screen.marks("a") && !screen.contains(words), "it goes with the next key\n{screen}");
}

/// 3N7: Esc that closes a list is the first of two times Esc, when the next one can empty the prompt, and says so. While
/// something works the next one stops that, and nothing else is said.
#[test]
fn esc_after_a_list_clears_the_prompt() {
    let words = "esc again clear prompt";
    for typed in ["look at @notes", "@notes//", "/unheard-of"] {
        let mut person = Person::new();
        person.types(typed);
        let screen = person.press(Code::Escape);
        assert!(screen.contains(words) && screen.marks(typed), "{typed}\n{screen}");
        let screen = person.press(Code::Escape);
        assert!(!screen.contains(typed), "{typed}\n{screen}");
        // Up has it back.
        assert!(person.press(Code::Up).marks(typed), "{typed}");
    }
    let mut person = Person::with_agents(0);
    person.types("look at @notes");
    assert!(!person.press(Code::Escape).contains(words));
    person.press(Code::Escape);
    assert_eq!(person.sent(), [Command::Interrupt]);
    // A sign without a word was only there for the list, and goes with it.
    let mut person = Person::new();
    person.types("look at @");
    let screen = person.press(Code::Escape);
    assert!(!screen.contains(words) && screen.marks("look at"), "{screen}");
}
