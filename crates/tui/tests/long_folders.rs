//! A project can lie deep, as every temporary folder of a Mac does. What tells it from others stays readable, and so does
//! what the person has named.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_tui::{App, Choice, Effect, Options};
use support::*;

const DEEP: &str = "/private/var/folders/td/609dj45d7gl546wl1mn7dsbh0000gn/T/.tmpJpEyUS";

/// The one below the large name, or beside the letter.
fn row_of_the_folder(screen: &str) -> &str {
    screen.lines().find(|row| row.contains('/')).unwrap().trim()
}

/// The name of the session was the first to go, and it is what somebody chose.
#[test]
fn the_name_of_the_session_has_room_beside_a_long_path() {
    for branch in [None, Some("main")] {
        for (size, name) in
            [((100, 30), "the count"), ((90, 30), "all the fruit (fork)"), ((80, 30), "the count")]
        {
            let mut person = Person::new();
            let branch = branch.map(str::to_owned);
            person.app = App::new(Options { folder: DEEP.into(), branch, still: true, ..Options::default() });
            person.size = size;
            person.sees(None, message("user", "count them"));
            person.sees(None, message("assistant", "Seven."));
            let screen = person.screen();
            let row = row_of_the_folder(&screen);
            assert!(row.starts_with("/pri") && row.contains("/.tmpJpEyUS"), "{size:?}: {screen}");
            person.app.set_name(name);
            let screen = person.screen();
            let row = row_of_the_folder(&screen);
            assert!(screen.contains(&format!("   {name}")), "{size:?}: {screen}");
            assert!(row.starts_with("/pri") && row.contains("/.tmpJpEyUS"), "{size:?}: {screen}");
        }
    }
}

/// A name can be long as well, and takes nothing from a path that fits beside the beginning of it.
#[test]
fn a_long_name_cuts_no_short_path() {
    let mut person = Person::new();
    person.app = App::new(Options { folder: "~/code/orders".into(), still: true, ..Options::default() });
    person.size = (100, 30);
    person.sees(None, message("user", "count them"));
    person.app.set_name(&"what we found out about the orders of last spring ".repeat(3));
    let screen = person.screen();
    assert!(row_of_the_folder(&screen).starts_with("~/code/orders   what we found out about"), "{screen}");
}

/// Two folders with the same beginning differ at their end, so the middle goes.
#[test]
fn a_list_of_folders_shows_their_ends() {
    for size in [(100, 30), (80, 24), (60, 24)] {
        let mut person = Person::new();
        person.size = size;
        let choice = |title: &str, last: &str| Choice {
            value: title.into(),
            label: Some(title.into()),
            detail: format!("just now   {}{last}   2 prompts", DEEP.trim_end_matches(".tmpJpEyUS")),
            ..Choice::default()
        };
        person.types("/resume ");
        let asked = person.app.take_effects().into_iter().rev().find_map(|effect| match effect {
            Effect::FindSessions { asked, .. } => Some(asked),
            _ => None,
        });
        person
            .app
            .found_sessions(asked.unwrap(), vec![choice("go on", ".tmpg5UOOW"), choice("say", ".tmprIuKYn")]);
        let screen = person.screen();
        for last in ["/.tmpg5UOOW", "/.tmprIuKYn"] {
            assert!(screen.contains(last), "{size:?}: {screen}");
        }
        assert!(screen.contains("just now   /pri"), "{size:?}: {screen}");
        assert!(size.0 < 80 || screen.contains("2 prompts"), "{size:?}: {screen}");
    }
}
