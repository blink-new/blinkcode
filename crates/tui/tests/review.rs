//! `/review` at the screen: the person chooses what somebody else looks at, and sees how much that is
//! before their yes.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Part};
use blinkcode_tui::{Choice, Code, CustomCommand, Effect, REVIEW};
use support::*;

/// Somebody with our review, or with a skill of their own that has its name.
fn with_review(is_ours: bool) -> Person {
    let mut person = Person::new();
    person.app.set_commands(commands(is_ours));
    person
}

fn commands(is_ours: bool) -> Vec<CustomCommand> {
    let description = if is_ours { "A fresh agent looks" } else { "As we do it" };
    let name = REVIEW.into();
    vec![CustomCommand {
        name,
        also: Vec::new(),
        argument: String::new(),
        description: description.into(),
        finds: is_ours,
    }]
}

/// What the screen asks for, with its number.
fn asked(person: &mut Person) -> Option<(u64, String)> {
    person.app.take_effects().into_iter().rev().find_map(|effect| match effect {
        Effect::FindReviews { asked, query } => Some((asked, query)),
        _ => None,
    })
}

fn rows(rows: &[(&str, &str, &str)]) -> Vec<Choice> {
    let row = |(value, label, detail): &(&str, &str, &str)| Choice {
        value: (*value).into(),
        label: Some((*label).into()),
        detail: (*detail).into(),
        ..Choice::default()
    };
    rows.iter().map(row).collect()
}

fn first() -> Vec<Choice> {
    rows(&[
        ("--uncommitted", "What isn't committed", "3 files, +40 −12"),
        ("--base main", "This branch against main", "9 files, +400 −120"),
        ("--commit ", "One commit", "Choose it from a list"),
    ])
}

/// The words of the prompts that went out.
fn prompts(person: &mut Person) -> Vec<String> {
    let commands = person.sent().into_iter();
    let words = commands.map(|command| match command {
        Command::Prompt { parts } => match &parts[..] {
            [Part::Text { text }] => text.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    });
    words.collect()
}

/// F-0279: how much it is stands in the row, and Enter on it is the yes. Also when the whole name was typed.
#[test]
fn what_is_reviewed_is_chosen_with_its_size() {
    let mut person = with_review(true);
    person.types("/review");
    person.press(Code::Enter);
    assert_eq!(person.sent(), [], "the choice comes first");
    let (number, query) = asked(&mut person).unwrap();
    assert_eq!(query, "");
    // Somebody quicker than the look at the folder has said yes to nothing yet.
    person.press(Code::Enter);
    assert_eq!(person.sent(), []);
    person.app.found_sessions(number, first());
    let screen = person.screen();
    assert!(screen.contains("What isn't committed") && screen.contains("3 files, +40 −12"), "{screen}");
    person.press(Code::Down);
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["/review --base main"]);
}

#[test]
fn one_commit_is_chosen_from_a_second_list() {
    let mut person = with_review(true);
    person.types("/review ");
    let (number, _) = asked(&mut person).unwrap();
    person.app.found_sessions(number, first());
    person.press(Code::Up);
    person.press(Code::Enter);
    assert!(person.sent().is_empty(), "nothing is chosen yet");
    let (number, query) = asked(&mut person).unwrap();
    assert_eq!(query, "--commit ");
    person.press(Code::Enter);
    assert!(person.sent().is_empty(), "the commits are on their way");
    let found = rows(&[("--commit 1a2b3c4", "1a2b3c4 Retry payments", "2 files, +7 −0")]);
    person.app.found_sessions(number, found);
    assert!(person.screen().contains("Retry payments"), "{}", person.screen());
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["/review --commit 1a2b3c4"]);
}

/// Words are for the reviewer, and it starts at once.
#[test]
fn words_behind_it_need_no_choice() {
    let mut person = with_review(true);
    person.types("/review ");
    let (number, _) = asked(&mut person).unwrap();
    person.app.found_sessions(number, first());
    let screen = person.types("the retry code");
    assert!(!screen.contains("What isn't committed"), "{screen}");
    assert_eq!(asked(&mut person), None);
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["/review the retry code"]);
}

/// A skill of the person with this name has nothing to choose from, and starts as it is typed.
#[test]
fn a_review_of_their_own_stays_theirs() {
    let mut person = with_review(false);
    person.types("/review");
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["/review"]);
    assert_eq!(asked(&mut person), None);
}

/// The commands come a moment after the screen. Whoever has typed the space by then gets the list all the same, and
/// one that was closed, or words that were typed behind it, stay as they are.
#[test]
fn a_list_opens_for_what_was_typed_before_the_commands_came() {
    for (typed, query) in [
        ("/review ", Some("")),
        ("/review --commit ", Some("--commit ")),
        ("/review the tests", None),
        ("/rev", None),
    ] {
        let mut person = Person::new();
        person.types(typed);
        assert_eq!(asked(&mut person), None);
        person.app.set_commands(commands(true));
        assert_eq!(
            asked(&mut person).map(|(_, query)| query).as_deref(),
            query,
            "{typed}: {}",
            person.screen()
        );
    }
    let mut person = Person::new();
    person.types("/review ");
    person.app.set_commands(commands(false));
    assert_eq!(asked(&mut person), None, "a skill of the person with this name has no list");

    let mut person = with_review(true);
    person.types("/review ");
    person.press(Code::Escape);
    asked(&mut person);
    person.app.set_commands(commands(true));
    assert_eq!(asked(&mut person), None, "it was closed: {}", person.screen());
}
