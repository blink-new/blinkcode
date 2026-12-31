//! `/review` at the screen: the person chooses what somebody else looks at, and sees how much that is
//! and what it costs before their yes.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Part};
use blinkcode_tui::{Choice, Code, CustomCommand, Effect};
use support::*;

/// What the screen asks for, with its number.
fn asked(person: &mut Person) -> Option<(u64, String, String)> {
    person.app.take_effects().into_iter().rev().find_map(|effect| match effect {
        Effect::FindReviews { asked, query, model } => Some((asked, query, model)),
        _ => None,
    })
}

fn rows(rows: &[(&str, &str, &str)]) -> Vec<Choice> {
    let row = |(value, label, detail): &(&str, &str, &str)| Choice {
        value: (*value).into(),
        label: Some((*label).into()),
        detail: (*detail).into(),
        is_blind: false,
    };
    rows.iter().map(row).collect()
}

fn first() -> Vec<Choice> {
    rows(&[
        ("--uncommitted", "What isn't committed", "3 files, +40 −12   about $0.02"),
        ("--base main", "This branch against main", "9 files, +400 −120   about $0.05"),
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

/// F-0279: size and price stand in the row, and Enter on it is the yes.
#[test]
fn what_is_reviewed_is_chosen_with_its_price() {
    let mut person = Person::new();
    person.types("/review ");
    let (number, query, model) = asked(&mut person).unwrap();
    assert_eq!((&*query, &*model), ("", "a/big"));
    // Somebody quicker than the look at the folder has said yes to nothing yet.
    person.press(Code::Enter);
    assert_eq!(person.sent(), []);
    let screen = person.screen();
    assert!(screen.contains("Looking …"), "{screen}");
    person.app.found_sessions(number, first());
    let screen = person.screen();
    assert!(screen.contains("What isn't committed") && screen.contains("about $0.02"), "{screen}");
    person.press(Code::Down);
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["/review --base main"]);
}

#[test]
fn one_commit_is_chosen_from_a_second_list() {
    let mut person = Person::new();
    person.types("/review ");
    let (number, ..) = asked(&mut person).unwrap();
    person.app.found_sessions(number, first());
    person.press(Code::Up);
    person.press(Code::Enter);
    assert!(person.sent().is_empty(), "nothing is chosen yet");
    let (number, query, _) = asked(&mut person).unwrap();
    assert_eq!(query, "--commit ");
    person
        .app
        .found_sessions(number, rows(&[("--commit 1a2b3c4", "1a2b3c4 Retry payments", "2 files, +7 −0")]));
    assert!(person.screen().contains("Retry payments"), "{}", person.screen());
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["/review --commit 1a2b3c4"]);
}

/// Words are for the reviewer, and the row says what they look at.
#[test]
fn somebody_can_say_in_words_what_to_look_at() {
    let mut person = Person::new();
    person.types("/review the retry code");
    let (number, query, _) = asked(&mut person).unwrap();
    assert_eq!(query, "the retry code");
    let row = ("the retry code", "What isn't committed, with your words", "3 files, +40 −12   about $0.02");
    person.app.found_sessions(number, rows(&[row]));
    assert!(person.screen().contains("with your words"), "{}", person.screen());
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["/review the retry code"]);

    // With nothing to look at there is no row, and the engine says why.
    person.types("/review everything");
    let (number, ..) = asked(&mut person).unwrap();
    person.app.found_sessions(number, Vec::new());
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["/review everything"]);
}

/// A skill of the person with this name comes first, and nobody asks them about commits then.
#[test]
fn a_review_of_their_own_stays_theirs() {
    let mut person = Person::new();
    let own =
        CustomCommand { name: "review".into(), argument: String::new(), description: "As we do it".into() };
    person.app.set_commands(vec![own]);
    let screen = person.types("/rev");
    assert!(screen.contains("As we do it") && !screen.contains("looks for mistakes"), "{screen}");
    person.types("iew my way");
    assert_eq!(asked(&mut person), None);
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["/review my way"]);
}
