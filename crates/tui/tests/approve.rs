//! `/approve` at the screen: a call that the judge of `auto` stopped is picked from a list. Picking it
//! only brings the question back; the yes is given there.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::Command;
use blinkcode_tui::{Choice, Code, Effect};
use support::*;

fn asked(person: &mut Person) -> Option<(u64, String)> {
    person.app.take_effects().into_iter().rev().find_map(|effect| match effect {
        Effect::FindStopped { asked, query } => Some((asked, query)),
        _ => None,
    })
}

fn row(event: u64, call: &str, why: &str) -> Choice {
    Choice { value: event.to_string(), label: Some(call.into()), detail: why.into(), is_blind: false }
}

/// F-0411
#[test]
fn picking_a_stopped_call_only_asks_about_it() {
    let mut person = Person::new();
    person.types("/approve ");
    let (number, query) = asked(&mut person).unwrap();
    assert_eq!(query, "");
    let force = row(41, "git push --force", "Nobody asked for a force push.");
    person
        .app
        .found_sessions(number, vec![force, row(17, "rm -rf build", "It destroys what was there before.")]);
    let screen = person.screen();
    let (first, second) = (screen.find("git push --force").unwrap(), screen.find("rm -rf build").unwrap());
    assert!(first < second && screen.contains("Nobody asked for a force push."), "{screen}");
    person.press(Code::Down);
    person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::AskAgain { event: Some(17) }]);
}

/// With nothing in the list, or without one, it is the latest call, and the engine says when there is none.
#[test]
fn without_a_choice_it_is_the_latest_call() {
    let mut person = Person::new();
    person.types("/approve ");
    let (number, _) = asked(&mut person).unwrap();
    person.app.found_sessions(number, Vec::new());
    person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::AskAgain { event: None }]);
    person.types("/approve that one");
    person.press(Code::Enter);
    assert_eq!(person.sent(), []);
    assert!(person.screen().contains("Which call?"), "{}", person.screen());
}
