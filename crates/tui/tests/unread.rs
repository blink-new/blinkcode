//! Long words of an earlier session stay in its file until somebody sees, searches or copies them. Nobody notices that.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use std::sync::{Arc, Mutex};

use blinkcode_tui::{Code, Effect, Unread};
use serde_json::json;
use support::*;

/// Which texts somebody has asked the file for, one after the other.
type Asked = Arc<Mutex<Vec<(u64, usize)>>>;

fn all_of(event: u64, part: usize) -> String {
    let what = ["thought", "answer"][part];
    let rows: String = (0..30).map(|row| format!("{what} {event} row {row}\n\n")).collect();
    format!("{rows}{what} {event} ends")
}

/// An earlier session: answers with thoughts of this agent, of both only the beginning.
fn earlier(person: &mut Person, agent: Option<&str>, count: u64) -> Asked {
    let asked = Asked::default();
    let first = person.last_event() + 1;
    let parts = (first..first + count).flat_map(|event| [(event, 0), (event, 1)]).collect();
    let heard = Arc::clone(&asked);
    person.app.set_unread(Unread::new(parts, move |event, part| {
        heard.lock().unwrap().push((event, part));
        Ok(all_of(event, part))
    }));
    for event in first..first + count {
        let beginning = |part| all_of(event, part).chars().take(40).collect::<String>();
        let parts = json!([
            {"type": "reasoning", "text": beginning(0)}, {"type": "text", "text": beginning(1)}
        ]);
        person
            .sees(agent, json!({"type": "message_added", "message": {"role": "assistant", "parts": parts}}));
    }
    asked
}

fn copied(person: &mut Person) -> String {
    let text = person.app.take_effects().into_iter().find_map(|effect| match effect {
        Effect::Copy { text, .. } => Some(text),
        _ => None,
    });
    text.unwrap()
}

fn says(person: &mut Person, command: &str) -> String {
    person.types(command);
    person.press(Code::Enter)
}

/// The usual view has no row for what was thought, so nobody reads that. The view with all details reads what it
/// shows, each text once.
#[test]
fn a_long_thought_is_read_when_it_is_seen() {
    let mut person = Person::with_agents(0);
    let asked = earlier(&mut person, None, 40);
    person.turn_ends();
    let last = person.last_event() - 1;
    let screen = person.screen();
    assert!(screen.contains(&format!("answer {last} ends")), "{screen}");
    let usual = asked.lock().unwrap().clone();
    assert!(usual.iter().all(|(_, part)| *part == 1) && usual.len() < 5, "{usual:?}");

    let screen = says(&mut person, "/view verbose");
    assert!(screen.contains(&format!("answer {last} ends")), "{screen}");
    let mut seen = String::new();
    while !seen.contains(&format!("thought {last} row 0")) {
        assert!(seen.len() < 1_000_000, "the thought never came:\n{}", person.screen());
        seen += &person.press(Code::PageUp);
    }
    assert!(seen.contains(&format!("thought {last} ends")), "{seen}");
    let all = asked.lock().unwrap().clone();
    let mut once = all.clone();
    once.sort_unstable();
    once.dedup();
    assert!(once.len() == all.len() && all.len() < 10, "{all:?}");
}

/// A search goes through all of it, also far above, and keeps nothing of what it only looked through.
#[test]
fn a_search_finds_what_is_still_in_the_file() {
    let mut person = Person::with_agents(1);
    let asked = earlier(&mut person, Some("a1"), 20);
    let first = person.last_event() - 19;
    person.ctrl('t');
    person.press(Code::Enter);
    person.ctrl('o');
    person.press(Code::Char('/'));
    let mut screen = person.types(&format!("answer {first} ends"));
    for _ in 0..200 {
        screen = person.screen();
    }
    assert!(screen.contains("1 of 1") && screen.contains(&format!("answer {first} ends")), "{screen}");
    // The word is changed: what was only looked through is asked for again.
    let before = asked.lock().unwrap().len();
    person.press(Code::Backspace);
    (0..200).for_each(|_| drop(person.screen()));
    assert!(asked.lock().unwrap().len() > before);
}

/// What is copied is whole, whether anybody has seen it or not.
#[test]
fn what_is_copied_is_whole() {
    let mut person = Person::with_agents(1);
    earlier(&mut person, Some("a1"), 3);
    let last = person.last_event();
    person.ctrl('t');
    person.press(Code::Enter);
    person.app.take_effects();
    says(&mut person, "/copy");
    assert_eq!(copied(&mut person), all_of(last, 1));
    person.ctrl('o');
    person.press(Code::Char('C'));
    let whole = copied(&mut person);
    assert!((last - 2..=last).all(|event| whole.contains(&all_of(event, 1))), "{whole}");
    assert!(!whole.contains("thought"), "{whole}");
}

/// The file is gone. Nobody takes the beginning for all of it.
#[test]
fn a_text_that_cannot_be_read_says_so() {
    let mut person = Person::with_agents(0);
    let event = person.last_event() + 1;
    person.app.set_unread(Unread::new(vec![(event, 0)], |_, _| Err("\n[… 9 KB are missing]".into())));
    person.sees(None, message("assistant", "Here it begins"));
    person.turn_ends();
    let screen = person.screen();
    assert!(screen.contains("Here it begins") && screen.contains("[… 9 KB are missing]"), "{screen}");
}

/// Each further letter looks only where the ones before it were found, so the file is read once for a whole word. Another
/// word, or more of the conversation in the view, is looked for everywhere again.
#[test]
fn a_longer_word_is_looked_for_where_the_shorter_one_was() {
    let mut person = Person::with_agents(1);
    let asked = earlier(&mut person, Some("a1"), 20);
    let first = person.last_event() - 19;
    // While something works, what was searched already can change.
    person.turn_ends();
    person.ctrl('t');
    person.press(Code::Enter);
    person.ctrl('o');
    person.press(Code::Char('/'));
    let searches = |person: &mut Person, words: &str| {
        let before = asked.lock().unwrap().len();
        person.types(words);
        (0..100).for_each(|_| drop(person.screen()));
        asked.lock().unwrap().len() - before
    };
    let everywhere = searches(&mut person, "a");
    assert!(everywhere >= 15, "{everywhere}");
    searches(&mut person, &format!("nswer {first} end"));
    assert!(searches(&mut person, "s") <= 1, "only where it was found");
    assert!(person.screen().contains("1 of 1"), "{}", person.screen());
    person.press(Code::Backspace);
    let screen = person.types("x");
    (0..100).for_each(|_| drop(person.screen()));
    assert!(screen.contains("searching") || person.screen().contains("not found"), "{screen}");
    person.ctrl('u');
    assert!(searches(&mut person, "o") >= 15, "another word is looked for everywhere again");
}
