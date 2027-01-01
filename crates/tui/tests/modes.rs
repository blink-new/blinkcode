//! The modes at the screen: which ones there are for whom, and what is said about each.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Effort, PermissionMode};
use blinkcode_tui::{App, Choice, Code, Effect, Key, Model, Options, Sandbox, Screen};
use serde_json::json;
use support::*;
use unicode_width::UnicodeWidthStr;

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
            let stands = cfg!(target_os = "linux") && *sandbox != Sandbox::Missing && mode != "plan";
            let about = "Empty folders such as .claude can stand in the project while a command runs";
            assert_eq!(page.contains(about), stands, "{mode} {sandbox:?}: {page}");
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

/// 2A8: distinct even without color. Wide ambiguous characters must not shift the mode names.
#[test]
fn each_mode_has_its_own_mark_and_color() {
    for cols in [60, 80] {
        let mut colors = std::collections::HashSet::new();
        let mut marks = std::collections::HashSet::new();
        for (mode, label) in [
            ("default", "?  Ask first on"),
            ("accept-edits", "+  Accept edits on"),
            ("plan", "=  Plan mode on"),
            ("auto", "▸  Auto mode on"),
            ("dont-ask", "✓  Allowed only on"),
            ("bypass", "▸▸ Full access on"),
        ] {
            let mut person = starts_with(mode);
            let mut screen = Screen::new(cols, 24);
            person.app.draw(&mut screen);
            let mut runs = (0..24).flat_map(|row| screen.pieces(row));
            let Some((_, _, _, style)) = runs.find(|(_, _, text, _)| text.contains(label)) else {
                panic!("{label}: {}", screen.text());
            };
            let prefix = &label[..label.find(char::is_alphabetic).unwrap()];
            assert_eq!((prefix.width(), prefix.width_cjk()), (3, 3), "{label}");
            assert!(marks.insert(prefix.trim()), "{label} repeats a mark");
            assert!(colors.insert(style.ink), "{label} repeats a color");
        }
    }
}

/// 2A8: the short explanation survives the current-mode label, and /permissions adds the sandbox context. Nothing says
/// that commands ask before they read elsewhere: `cat` does, and a script that reads the same file doesn't.
#[test]
fn modes_explain_what_happens_outside_the_project() {
    for (mode, short, words) in [
        (
            "accept-edits",
            "Edits the project, asks to edit elsewhere",
            "Asks before it changes files elsewhere, except temporary files",
        ),
        (
            "auto",
            "Edits the project, may read elsewhere",
            "Commands may read outside the project, except where keys and logins are kept",
        ),
    ] {
        let mut person = starts_with(mode);
        person.size = (80, 24);
        person.app.set_sandbox(Sandbox::Holds { may_leave: true });
        let menu = person.types("/mode ");
        assert!(menu.contains(&format!("{short}  in use")), "{menu}");
        person.press(Code::Escape);
        person.app.show_rules(Vec::new());
        let page = one_row(&person.screen());
        assert!(
            page.contains(&format!("Edits project files and runs commands in the sandbox. {words}")),
            "{page}"
        );
        assert!(![menu, page].iter().any(|words| words.contains("to read")), "{mode}");
    }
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
        "Edits the project, asks to edit elsewhere",
        "Proposes a plan without making changes",
        "Edits the project, may read elsewhere",
        "Commands run sandboxed, edits need a rule",
        "Doesn't ask, even to leave the sandbox",
    ] {
        assert!(with.contains(words), "{words}: {with}");
    }
    assert!(with.contains("leave the sandbox  in use"), "{with}");
    person.ctrl('u');
    person.app.set_sandbox(Sandbox::Missing);
    let without = person.types("/mode ");
    assert_eq!(without.matches("Edits project files and asks before commands").count(), 2, "{without}");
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

/// 2F5: what full access means stands there only while it is on. Another word stays when the mode changes.
#[test]
fn the_warning_goes_with_the_mode() {
    let warns = "Full access allows edits and commands without approval";
    let goes_to = |person: &mut Person, mode: &str| {
        person.sees(None, json!({"type": "permission_mode_changed", "mode": mode}));
        person.screen()
    };
    for next in ["default", "accept-edits", "plan"] {
        let mut person = starts_with("bypass");
        person.size = (120, 40);
        assert!(!goes_to(&mut person, "auto").contains(warns));
        assert!(goes_to(&mut person, "bypass").contains(warns), "{}", person.screen());
        let screen = goes_to(&mut person, next);
        assert!(!screen.contains(warns), "{next}\n{screen}");
        assert!(goes_to(&mut person, "bypass").contains(warns), "and comes with it");
    }
    let mut person = starts_with("bypass");
    person.app.say("Copied 3 lines");
    assert!(goes_to(&mut person, "default").contains("Copied 3 lines"));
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

/// A slip would stay for all sessions, so a name that a provider doesn't list takes a second Enter. Where nobody
/// knows the models of a provider, and for Blink, one is enough.
#[test]
fn a_name_that_the_provider_does_not_list_is_asked_about_once() {
    let listed = |name: &str| Choice {
        value: name.into(),
        model: Some(Model { id: name.into(), name: name.into(), ..Model::default() }),
        ..Choice::default()
    };
    let chooses = |in_use: &str, typed: &str| {
        let mut person = starts_with("default");
        person.sees(None, json!({"type": "model_changed", "model": in_use}));
        person.app.set_models(["zai/glm", "work:coder", "work:small:8b"].map(listed).to_vec(), false);
        person.types(&format!("/model {typed}"));
        let screen = person.press(Code::Enter);
        (person, screen)
    };
    for (in_use, typed) in [("coder", "/model"), ("zai/glm", "work:/model")] {
        let (mut person, screen) = chooses(in_use, typed);
        assert!(screen.contains("work doesn't list a model"), "{screen}");
        assert_eq!((person.sent(), saves(&mut person)), (vec![], vec![]), "{screen}");
        person.press(Code::Enter);
        assert_eq!(person.sent(), [Command::SetModel { model: typed.into() }]);
    }
    for (in_use, typed, meant) in [
        ("coder", "small:8b", "work:small:8b"),
        ("zai/glm", "work:small:8b", "work:small:8b"),
        ("coder", "blink:zai/new", "blink:zai/new"),
        ("coder", "other:new", "other:new"),
        ("zai/glm", "zai/new", "zai/new"),
    ] {
        let (mut person, screen) = chooses(in_use, typed);
        assert_eq!(person.sent(), [Command::SetModel { model: meant.into() }], "{in_use} {typed}: {screen}");
    }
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

/// 4P47: the conversation says from where on another model answers, and nothing about one that only was chosen or
/// failed.
#[test]
fn another_model_that_answers_is_named_where_it_begins() {
    let model = Model { id: "a/small".into(), name: "Small 2".into(), ..Model::default() };
    let mut person = starts_with("default");
    let choice = Choice { value: "a/small".into(), model: Some(model), ..Choice::default() };
    person.app.set_models(vec![choice], false);
    let says = |role: &str, text: &str| json!({"type": "message_added", "message": {"role": role, "parts": [{"type": "text", "text": text}]}});
    let changes = |model: &str| json!({"type": "model_changed", "model": model});
    for event in [
        says("user", "one"),
        says("assistant", "From the big one."),
        says("user", "two"),
        changes("a/broken"),
        json!({"type": "error", "kind": "bad_request", "message": "No such model"}),
        changes("a/small"),
        json!({"type": "text_delta", "text": "From the"}),
        says("assistant", "From the small one."),
        says("user", "three"),
        says("assistant", "And again."),
    ] {
        person.sees(None, event);
    }
    let screen = person.screen();
    let places =
        ["From the big one.", "two", "Small 2 answers from here", "From the small one.", "And again."]
            .map(|words| screen.find(words));
    assert!(places.iter().all(Option::is_some) && places.is_sorted(), "{screen}");
    assert_eq!(screen.matches("answers from here").count(), 1, "{screen}");
}
