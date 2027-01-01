//! A command that was given with the start of the program, before its session and its skills are there.

mod support;

use blinkcode_protocol::Command;
use blinkcode_tui::{App, Code, CustomCommand, Effect, Options};
use support::*;

fn given(line: &str) -> Person {
    let mut person = Person::new();
    person.app = App::new(Options { folder: "~/code/shop".into(), still: true, ..Options::default() });
    person.app.begin_with_command(line);
    person
}

fn skill(name: &str) -> CustomCommand {
    CustomCommand {
        name: name.into(),
        also: Vec::new(),
        argument: String::new(),
        description: String::new(),
        finds: false,
    }
}

/// F-0063: it stands in the prompt until everything is there, and runs once.
#[test]
fn it_waits_for_the_session_and_runs_once() {
    let mut person = given("/context");
    assert!(!person.app.run_what_was_given());
    assert!(person.screen().contains("/context") && person.sent().is_empty(), "{}", person.screen());
    person.app.set_commands(Vec::new());
    assert!(person.app.run_what_was_given());
    assert_eq!(person.sent(), [Command::Context]);
    assert!(person.screen().contains("esc back"), "{}", person.screen());
    person.press(Code::Escape);
    person.app.set_commands(Vec::new());
    assert!(!person.app.run_what_was_given());
    assert_eq!(person.sent(), []);
}

/// F-0063: a skill is known only once the skills were read, and it is a prompt. Until then it isn't called unknown.
#[test]
fn a_skill_is_waited_for() {
    let mut person = given("/release 1.2");
    person.app.run_what_was_given();
    assert!(!person.screen().contains("Unknown"), "{}", person.screen());
    person.app.set_commands(vec![skill("release")]);
    person.app.run_what_was_given();
    assert!(matches!(&person.sent()[..], [Command::Prompt { .. }]));
}

/// F-0063: who writes on meanwhile sends it themselves.
#[test]
fn what_somebody_changes_meanwhile_is_theirs() {
    let mut person = given("/compact");
    person.types(" keep the prices");
    person.app.set_commands(Vec::new());
    person.app.run_what_was_given();
    assert_eq!(person.sent(), []);
    person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::Compact { instructions: Some("keep the prices".into()) }]);
}

/// F-0063: without a session only what needs none is done, such as signing in.
#[test]
fn without_a_session_it_says_why_or_signs_in() {
    let mut person = given("/login");
    person.app.has_no_session(true);
    person.app.run_what_was_given();
    assert!(person.app.take_effects().contains(&Effect::SignIn));
    let mut person = given("/skills");
    person.app.has_no_session(true);
    person.app.run_what_was_given();
    assert!(person.screen().contains("Nobody is signed in"), "{}", person.screen());
}
