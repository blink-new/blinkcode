//! The modes at the screen: which ones there are for whom, and what is said about each.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Effort, PermissionMode};
use blinkcode_tui::{App, Choice, Code, Effect, Key, Model, Options, Sandbox};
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

fn status(mode: &str, sandbox: Sandbox) -> String {
    let mut person = starts_with(mode);
    person.size = (140, 40);
    person.app.set_sandbox(sandbox);
    person.types("/status");
    person.press(Code::Enter)
}

fn one_row(page: &str) -> String {
    page.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 3W5: `/status` says in one sentence what is true in the mode that is on.
#[test]
fn status_says_what_holds_commands_in_each_mode() {
    let (free, tight) = (Sandbox::Holds { may_leave: true }, Sandbox::Holds { may_leave: false });
    let folders =
        "On. The agent's commands write only to allowed folders, unless you, a rule or a hook allows more";
    let plan = "On. The agent's commands write only to temporary folders of this session";
    let rule = "On. Only a rule lets a command of the agent run outside it";
    let full = "On, but commands may run outside it without asking";
    let none = "On, and no command of the agent runs outside it";
    let off = "Off. Any command that runs can read and change anything you can";
    for (mode, usual, strict) in [
        ("default", folders, none),
        ("accept-edits", folders, none),
        ("auto", folders, none),
        ("plan", plan, plan),
        ("dont-ask", rule, none),
        ("bypass", full, none),
    ] {
        for (sandbox, says) in [(&free, usual), (&tight, strict), (&Sandbox::Missing, off)] {
            let page = one_row(&status(mode, sandbox.clone()));
            assert!(page.contains(says), "{mode} {sandbox:?}: {page}");
        }
        let page = one_row(&status(mode, Sandbox::NothingRuns("This computer has none.".into())));
        assert!(
            page.contains("Not available, so the agent runs no commands. This computer has none."),
            "{page}"
        );
    }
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
    person.app.set_sandbox(Sandbox::Missing);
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

/// Opens the list of a row of `/config`, types these words and presses Enter.
fn chooses(person: &mut Person, row: &str, typed: &str) {
    person.types("/config");
    person.press(Code::Enter);
    while !person.screen().lines().any(|line| line.contains('›') && line.contains(row)) {
        person.press(Code::Down);
    }
    person.waits(2_000);
    person.press(Code::Enter);
    person.types(typed);
    person.waits(2_000);
    person.press(Code::Enter);
}

fn saves(person: &mut Person) -> Vec<String> {
    let effects = person.app.take_effects().into_iter();
    effects
        .filter_map(|effect| match effect {
            Effect::KeepChoice { choices, .. } => Some(choices),
            _ => None,
        })
        .flatten()
        .map(|(key, value)| format!("{key}={}", value.unwrap_or_default()))
        .collect()
}

/// F-0099: a choice on the page of the settings is kept once the engine has taken it over, and not before. One
/// that it refuses is never written, also not by the next change.
#[test]
fn a_choice_is_kept_once_it_counts() {
    let mut person = starts_with("default");
    chooses(&mut person, "Mode ", "bypass");
    assert_eq!((person.sent(), saves(&mut person)), (vec![], vec![]), "{}", person.screen());

    let mut person = starts_with("default");
    chooses(&mut person, "Mode ", "auto");
    assert_eq!(person.sent(), [Command::SetPermissionMode { mode: PermissionMode::Auto }]);
    assert!(saves(&mut person).is_empty(), "the engine hasn't said yes yet");
    person.sees(None, json!({"type": "permission_mode_changed", "mode": "auto"}));
    assert_eq!(saves(&mut person), ["permissions.defaultMode=auto"]);

    // Refused, and the same mode comes later in another way.
    let mut person = starts_with("default");
    chooses(&mut person, "Mode ", "accept");
    person.sees(None, json!({"type": "notice", "text": "The permission mode stays as it was."}));
    round(&mut person, 1);
    assert_eq!(saves(&mut person), Vec::<String>::new());

    // No level of thinking is ever refused.
    let mut person = starts_with("default");
    chooses(&mut person, "Thinking", "low");
    assert_eq!(saves(&mut person), ["effort=low"]);

    // What counts already is only kept.
    let mut person = starts_with("auto");
    chooses(&mut person, "Mode ", "auto");
    assert_eq!(saves(&mut person), ["permissions.defaultMode=auto"]);
}

/// `/model` and `/effort` by hand count for new sessions, too, as soon as the engine has said yes. A mode by hand
/// is for this session.
#[test]
fn a_model_and_a_level_are_kept_from_everywhere() {
    let mut person = starts_with("default");
    // Otherwise Enter waits for the models.
    person.app.set_models(Vec::new(), false);
    person.types("/effort high");
    person.press(Code::Enter);
    assert_eq!(saves(&mut person), ["effort=high"]);

    // What comes within a moment after Enter would be part of a paste.
    person.waits(2_000);
    person.types("/model a/small");
    person.press(Code::Enter);
    assert_eq!(saves(&mut person), Vec::<String>::new(), "the engine hasn't said yes yet");
    person.sees(None, json!({"type": "model_changed", "model": "a/small"}));
    assert_eq!(saves(&mut person), ["model=a/small"]);

    // Of all that the engine goes on with, only what was chosen: not the model of the start or of a plan.
    person.waits(2_000);
    person.types("/model acme:org/coder");
    person.press(Code::Enter);
    person.sees(None, json!({"type": "model_changed", "model": "a/big"}));
    assert_eq!(saves(&mut person), Vec::<String>::new(), "that is another one");
    // Its provider is the one the session began with.
    person.sees(None, json!({"type": "model_changed", "model": "org/coder"}));
    assert_eq!(saves(&mut person), ["model=org/coder"]);
    person.waits(2_000);
    person.types("/model kimi");
    person.press(Code::Enter);
    person.sees(None, json!({"type": "model_changed", "model": "moonshotai/kimi-k3.2-flash"}));
    assert_eq!(saves(&mut person), ["model=moonshotai/kimi-k3.2-flash"]);

    person.waits(2_000);
    person.types("/model a/nothing");
    person.press(Code::Enter);
    person.sees(None, json!({"type": "notice", "text": "There is no model a/nothing."}));
    person.sees(None, json!({"type": "model_changed", "model": "a/big"}));
    assert_eq!(saves(&mut person), Vec::<String>::new(), "it was refused");

    round(&mut person, 1);
    person.sees(None, json!({"type": "permission_mode_changed", "mode": "accept-edits"}));
    assert_eq!(saves(&mut person), Vec::<String>::new());
}

/// A level that is chosen in the list of models goes with its model, in one answer.
#[test]
fn a_level_beside_a_model_is_kept_with_it() {
    let model = Model {
        id: "a/small".into(),
        name: "Small".into(),
        efforts: vec![Effort::Low, Effort::High],
        ..Model::default()
    };
    let mut person = starts_with("default");
    person
        .app
        .set_models(vec![Choice { value: "a/small".into(), model: Some(model), ..Choice::default() }], false);
    person.types("/model small");
    // From the model's own level to the first of its levels.
    person.press(Code::Tab);
    person.press(Code::Enter);
    let (model, effort) = ("a/small".to_owned(), Effort::Low);
    assert_eq!(person.sent(), [Command::SetModel { model }, Command::SetEffort { effort }]);
    person.sees(None, json!({"type": "model_changed", "model": "a/small"}));
    let kept = person.app.take_effects().into_iter().find_map(|effect| match effect {
        Effect::KeepChoice { choices, said } => Some((choices, said)),
        _ => None,
    });
    let both = vec![("model", Some("a/small".to_owned())), ("effort", Some("low".to_owned()))];
    assert_eq!(kept, Some((both, "Small, thinking low".to_owned())));
}
