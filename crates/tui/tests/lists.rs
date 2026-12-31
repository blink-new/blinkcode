//! The lists over the prompt: what stands first in them, and the keys that change what is looked for.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_tui::{Code, CustomCommand};
use support::*;

fn skill(name: &str) -> CustomCommand {
    CustomCommand { name: name.into(), argument: String::new(), description: "Theirs.".into() }
}

/// The names in the open list, from the top, without what was typed.
fn names(person: &mut Person, typed: &str) -> Vec<String> {
    let screen = person.screen();
    let first = |row: &str| row.split_whitespace().find(|word| word.starts_with('/')).map(str::to_owned);
    screen.lines().filter_map(first).filter(|name| name != typed && name != "/").collect()
}

/// 2K2: a skill of somebody else that begins like one of our commands never takes its place, or Tab and Enter
/// run what nobody asked for. Only the whole name of a skill goes before the beginning of one of ours.
#[test]
fn our_own_commands_stand_first() {
    let mut person = Person::new();
    person.app.set_commands(["docs-page", "docx", "use-models", "release", "mod"].map(skill).to_vec());
    person.types("/doc");
    let screen = person.press(Code::Tab);
    assert!(screen.contains("/doctor"), "{screen}");

    let mut person = Person::new();
    person.app.set_commands(["resume-writer", "research", "redo-all", "mod"].map(skill).to_vec());
    person.types("/re");
    let all = names(&mut person, "/re");
    let is_skill = |name: &String| ["/resume-writer", "/research", "/redo-all"].contains(&name.as_str());
    let first_skill = all.iter().position(is_skill).unwrap_or(all.len());
    for ours in ["/redo", "/resume", "/rename"] {
        let at = all.iter().position(|name| name == ours).unwrap_or_else(|| panic!("{ours}: {all:?}"));
        assert!(at < first_skill, "{ours}: {all:?}");
    }
    person.ctrl('u');
    person.types("/mod");
    let screen = person.press(Code::Tab);
    assert!(screen.contains("/mod ") && !screen.contains("/mode"), "its whole name was typed: {screen}");
}
