//! The modes at the screen: which ones there are for whom, and what is said about each.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, PermissionMode};
use blinkcode_tui::{App, Code, Key, Options};
use serde_json::json;
use support::*;

fn starts_with(mode: &str) -> Person {
    let mut person = Person::new();
    person.sees(
        None,
        json!({"type": "session_started", "session_id": "ses_1", "cwd": "/work/shop", "model": "a/big",
            "permission_mode": mode, "version": "0"}),
    );
    person
}

/// So many times Shift+Tab, and what each of them asks for.
fn round(person: &mut Person, times: usize) -> Vec<PermissionMode> {
    let next = |_| {
        person.press(Key { shift: true, ..Key::new(Code::Tab) });
        let Some(Command::SetPermissionMode { mode }) = person.sent().pop() else { panic!("no mode") };
        person.sees(None, json!({"type": "permission_mode_changed", "mode": mode}));
        mode
    };
    (0..times).map(next).collect()
}

/// F-0416, TUI-275: one key leads out of full access, and the same key leads back. Whoever didn't start
/// with it finds it nowhere.
#[test]
fn full_access_is_there_for_who_started_with_it() {
    use PermissionMode::{AcceptEdits, Auto, Bypass, Default, Plan};
    let mut person = starts_with("bypass");
    assert!(person.types("/mode ").contains("Full access    Doesn't ask"), "{}", person.screen());
    assert_eq!(person.screen().lines().filter(|line| line.contains("in use")).count(), 1);
    person.ctrl('u');
    assert_eq!(round(&mut person, 6), [Default, AcceptEdits, Plan, Auto, Bypass, Default]);

    let mut person = starts_with("default");
    assert_eq!(round(&mut person, 5), [AcceptEdits, Plan, Auto, Default, AcceptEdits]);
    assert!(!person.types("/mode ").contains("Full access"), "{}", person.screen());
}

/// A session that began with full access in an earlier program goes on without it, when the person
/// didn't ask for it again.
#[test]
fn an_earlier_start_with_full_access_counts_no_more() {
    let mut person = starts_with("bypass");
    let now = json!({"seq": 0, "at": 0, "type": "permission_mode_changed", "mode": "default"});
    person.app.event(serde_json::from_value(now).unwrap());
    assert!(!round(&mut person, 5).contains(&PermissionMode::Bypass));
    assert!(!person.types("/mode ").contains("Full access"), "{}", person.screen());
}

/// What the company forbids is in no round and in no list, also for who started with full access.
#[test]
fn a_forbidden_mode_stays_forbidden() {
    let mut person = starts_with("bypass");
    let forbidden_modes = vec![PermissionMode::Bypass, PermissionMode::Auto];
    person.app =
        App::new(Options { model: "a/big".into(), still: true, forbidden_modes, ..Options::default() });
    person.sees(
        None,
        json!({"type": "session_started", "session_id": "ses_1", "cwd": "/work/shop", "model": "a/big",
            "permission_mode": "bypass", "version": "0"}),
    );
    let modes = round(&mut person, 4);
    assert!(!modes.contains(&PermissionMode::Bypass) && !modes.contains(&PermissionMode::Auto), "{modes:?}");
    let screen = person.types("/mode ");
    assert!(!screen.contains("Full access   ") && !screen.contains("Auto mode   "), "{screen}");
}

/// The words say what really happens, and that depends on whether commands have a sandbox. All of it can
/// be read in a window of 80 columns.
#[test]
fn a_mode_says_what_it_does_with_commands() {
    let mut person = starts_with("bypass");
    person.size = (80, 24);
    let with = person.types("/mode ");
    for words in [
        "Asks before edits, commands run sandboxed",
        "Edits the project, commands run sandboxed",
        "Proposes a plan without making changes",
        "Works in the sandbox, asks to leave it",
        "Commands run sandboxed, edits need a rule",
        "Doesn't ask, even to leave the sandbox",
    ] {
        assert!(with.contains(words), "{words}: {with}");
    }
    assert!(with.contains("leave the sandbox   in use"), "{with}");
    person.ctrl('u');
    person.app.set_sandbox(false);
    let without = person.types("/mode ");
    assert!(
        !without.contains("sandboxed") && without.contains("Asks before edits and commands"),
        "{without}"
    );
}

/// The names on the screen are the ones that are typed: a row that is taken stands in the prompt by its
/// name, and the words of the settings still find it.
#[test]
fn a_mode_has_one_name_everywhere() {
    let mut person = starts_with("default");
    assert!(!person.types("/mo").contains("accept-edits"), "{}", person.screen());
    person.ctrl('u');
    assert!(person.types("/mode accept e").contains("Accept edits   "), "{}", person.screen());
    assert!(person.press(Code::Tab).contains("/mode Accept edits"), "{}", person.screen());
    person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::SetPermissionMode { mode: PermissionMode::AcceptEdits }]);
    assert!(person.types("/mode dont-a").contains("Allowed only   "), "{}", person.screen());
}
