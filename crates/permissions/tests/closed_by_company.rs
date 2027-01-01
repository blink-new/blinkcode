//! What the company closed with `sandbox.unreadable` and `sandbox.readOnly` is opened by a rule of the company and by nobody
//! else.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use std::{path::PathBuf, sync::Arc};

use blinkcode_config::{Behavior::Allow, Level, Origin};
use blinkcode_permissions::{Action, Call, Evaluation, PermissionEngine, Places, RuleSet, Sandbox};
use blinkcode_protocol::{
    Access, AnsweredBy,
    PermissionMode::{self, AcceptEdits, Auto, Bypass, Default, DontAsk, Plan},
};
use common::World;
use serde_json::Value;

const MODES: [PermissionMode; 6] = [Default, AcceptEdits, Auto, Plan, DontAsk, Bypass];
const CLOSED: &str = "your company closed";

/// `~/corp` can't be read and `docs` of the project can't be changed. `opened`: whose rule names a file in both.
fn engine(world: &World, by: Level, opened: Option<Level>, works: bool) -> PermissionEngine {
    std::fs::create_dir_all(world.home.join("corp")).unwrap();
    std::fs::write(world.home.join("corp/c.txt"), "hush").unwrap();
    let (kept, shut) = (vec![world.root.join("docs")], vec![world.home.join("corp")]);
    let mut places = world.places().with_closed(kept.clone(), shut.clone());
    if by == Level::Company {
        places = places.closed_by_company(kept, shut);
    }
    // Everybody may allow all else, so that only the place counts here.
    let mut rules = RuleSet::new().with(Allow, "Bash").with(Allow, "Read").with(Allow, "Edit");
    if let Some(level) = opened {
        for rule in ["Read(~/corp/c.txt)", "Edit(~/corp/c.txt)", "Edit(docs/a.md)"] {
            rules.add(Allow, rule, Origin { level, ..Origin::default() });
        }
        if level == Level::User {
            places =
                places.with_legible(world.home.join("corp/c.txt")).with_readable(world.home.join("corp"));
        }
    }
    PermissionEngine::new(rules, places).with_sandbox(Sandbox {
        works,
        may_leave: true,
        ..Sandbox::default()
    })
}

/// The ways to a file: with a tool, with a command in the sandbox or without one, and with one that gives a reason to
/// leave it.
fn ways(world: &World, works: bool) -> Vec<(String, &'static str, Access)> {
    let (file, kept) = (world.home.join("corp/c.txt"), world.root.join("docs/a.md"));
    let _ = std::os::unix::fs::symlink(world.home.join("corp"), world.root.join("corp"));
    let mut ways = Vec::new();
    for path in [&file, &world.home.join("corp/new.txt"), &world.root.join("corp/c.txt")] {
        ways.push((format!("Read {}", path.display()), "Read", Access::Read { paths: vec![path.clone()] }));
    }
    for path in [&file, &kept, &world.root.join("docs/new.md"), &world.root.join("corp/c.txt")] {
        ways.push((format!("Edit {}", path.display()), "Edit", Access::Write { paths: vec![path.clone()] }));
    }
    let named = [
        "cat ~/corp/c.txt",
        "cat < ~/corp/c.txt",
        "cat corp/c.txt",
        "ls ~/corp",
        "cp ~/corp/c.txt x.txt",
        "echo x > ~/corp/c.txt",
        "echo x > docs/a.md",
        "rm -rf ~/corp",
        "git push && cat ~/corp/c.txt",
        "git push && grep -r x ~",
    ];
    // In the sandbox a search goes by what is closed, and code doesn't find it.
    let outside_only = [
        "grep -r x ~",
        "rg x ~",
        "python3 -c \"print(open('HOME/corp/c.txt').read())\"",
        "python3 - <<'E'\nimport os\nopen(os.path.expanduser('~/corp/c.txt'))\nE",
        "node -e 'fs.readdirSync(untilde(\"~/corp\"))'",
    ];
    for reason in [None, Some("the sandbox stops it")] {
        let is_held = works && reason.is_none();
        let more = outside_only.iter().filter(|_| !is_held);
        for line in named.iter().chain(more) {
            let access = Access::Execute {
                command: world.fill(line),
                cwd: world.root.clone(),
                unconfined_reason: reason.map(str::to_owned),
                hosts: Vec::new(),
            };
            ways.push((format!("{line} ({reason:?})"), "Bash", access));
        }
    }
    ways
}

fn decide(engine: &PermissionEngine, tool: &str, access: &Access, mode: PermissionMode) -> Evaluation {
    engine.decide(&Call { tool, input: &Value::Null, access, mode })
}

/// No rule of somebody else, no mode and no yes: a question would be one that a yes doesn't answer.
#[test]
fn nobody_else_opens_it() {
    let world = World::new();
    let mut wrong = Vec::new();
    for works in [true, false] {
        for opened in [None, Some(Level::User), Some(Level::Project)] {
            let engine = Arc::new(engine(&world, Level::Company, opened, works));
            for mode in MODES {
                for (way, tool, access) in ways(&world, works) {
                    let got = decide(&engine, tool, &access, mode);
                    let is_told = got.reason.contains(CLOSED) || mode == Plan && got.reason.contains("plan");
                    if got.action != Action::Deny || !is_told {
                        wrong.push(format!(
                            "{opened:?} {works} {mode:?} {way}: {:?} {}",
                            got.action, got.reason
                        ));
                    }
                }
            }
            let file = world.home.join("corp/c.txt");
            assert!(engine.refuses_reading(&file), "an instruction that names it, {opened:?}");
            assert!(
                engine.passes_over(&world.home, true)(&file),
                "a search through the folder above, {opened:?}"
            );
            assert!(!engine.passes_over(&world.home, true)(&world.home.join("notes.txt")), "{opened:?}");
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong[..wrong.len().min(40)].join("\n"));
}

/// The company opens a file in what it closed, and only the one that it names.
#[test]
fn a_rule_of_the_company_opens_the_file_that_it_names() {
    let world = World::new();
    let engine = Arc::new(engine(&world, Level::Company, Some(Level::Company), false));
    let (file, other) = (world.home.join("corp/c.txt"), world.home.join("corp/d.txt"));
    let read = |path: &PathBuf| decide(&engine, "Read", &Access::Read { paths: vec![path.clone()] }, Default);
    assert_eq!(read(&file).action, Action::Allow, "{}", read(&file).reason);
    assert!(read(&other).reason.contains(CLOSED));
    assert!(!engine.refuses_reading(&file) && engine.refuses_reading(&other));
    let searched = engine.passes_over(&world.home, true);
    assert!(!searched(&file) && searched(&other));
}

/// The company can name a place inside the closed one in its own `sandbox.readable`. That opens it for reading.
#[test]
fn what_the_company_makes_readable_is_open() {
    let world = World::new();
    let (shut, open) = (world.home.join("corp"), world.home.join("corp/open"));
    std::fs::create_dir_all(&open).unwrap();
    for by_company in [true, false] {
        let places = world.places().with_closed(vec![], vec![shut.clone()]).with_legible(&open);
        let places = places.closed_by_company(vec![], vec![shut.clone()]);
        let places = if by_company { places.opened_by_company(vec![open.clone()]) } else { places };
        let engine = PermissionEngine::new(RuleSet::new().with(Allow, "Read").with(Allow, "Edit"), places)
            .with_sandbox(Sandbox { works: false, ..Sandbox::default() });
        for mode in MODES {
            let read = Access::Read { paths: vec![open.join("a.txt")] };
            let got = decide(&engine, "Read", &read, mode);
            assert_eq!(got.action == Action::Allow, by_company, "{mode:?}: {}", got.reason);
            let got = world.run(&engine, mode, "cat ~/corp/open/a.txt");
            assert_eq!(got.reason.contains(CLOSED), !by_company, "{mode:?}: {}", got.reason);
            let write = Access::Write { paths: vec![open.join("a.txt")] };
            let got = decide(&engine, "Edit", &write, mode);
            assert!(got.action == Action::Deny && got.reason.contains(CLOSED), "{mode:?}: {}", got.reason);
            assert!(world.run(&engine, mode, "cat ~/corp/a.txt").reason.contains(CLOSED), "{mode:?}");
        }
        assert_eq!(engine.refuses_reading(&open.join("a.txt")), !by_company);
    }
}

/// A company that closes the whole home folder means what people keep there, and not the project that somebody works in.
#[test]
fn a_project_in_a_home_folder_that_the_company_closed_is_open() {
    let world = World::new();
    let project = world.home.join("work/app");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("a.txt"), "x").unwrap();
    for (shut, is_open) in [(world.home.clone(), true), (world.home.join("work"), false)] {
        let places = Places::new(&project, Some(world.home.clone())).with_closed(vec![], vec![shut.clone()]);
        let places = places.closed_by_company(vec![], vec![shut]);
        let engine = Arc::new(
            PermissionEngine::new(RuleSet::new(), places)
                .with_sandbox(Sandbox { works: false, ..Sandbox::default() }),
        );
        for mode in MODES {
            for line in ["cat a.txt", "grep -r x .", "ls src"] {
                let got = world.run_in(&engine, mode, line, &project);
                assert_eq!(got.action == Action::Allow, is_open, "{mode:?} {line}: {}", got.reason);
                assert_eq!(got.reason.contains(CLOSED), !is_open, "{mode:?} {line}: {}", got.reason);
            }
            let read = Access::Read { paths: vec![project.join("a.txt")] };
            assert_eq!(decide(&engine, "Read", &read, mode).action == Action::Allow, is_open, "{mode:?}");
            for line in ["cat ~/work/other/o.txt", "cat ../other/o.txt"] {
                let got = world.run_in(&engine, mode, line, &project);
                assert!(
                    got.action == Action::Deny && got.reason.contains(CLOSED),
                    "{mode:?} {line}: {}",
                    got.reason
                );
            }
        }
        assert_eq!(engine.refuses_reading(&project.join("a.txt")), !is_open);
        assert!(engine.refuses_reading(&world.home.join("work/other/o.txt")));
    }
}

/// What the person closed is theirs to open, as before.
#[test]
fn what_the_person_closed_is_opened_by_the_person() {
    let world = World::new();
    let access = Access::Read { paths: vec![world.home.join("corp/c.txt")] };
    let engine = |opened| engine(&world, Level::User, opened, true);
    assert_eq!(decide(&engine(Some(Level::User)), "Read", &access, Default).action, Action::Allow);
    let shut = decide(&engine(None), "Read", &access, Default);
    assert!(shut.action == Action::Deny && shut.reason.contains("your settings keep"), "{}", shut.reason);
}

/// Nobody knows what `make` reads outside the sandbox, so that stays a question, and a person answers it.
#[test]
fn a_command_that_names_no_such_place_is_a_question() {
    let world = World::new();
    for mode in [Default, AcceptEdits, Auto, Bypass] {
        let engine = engine(&world, Level::Company, None, false);
        let got = world.run(&engine, mode, "make");
        assert_eq!(
            (got.action, got.answered_by),
            (Action::Ask, AnsweredBy::Person),
            "{mode:?}: {}",
            got.reason
        );
        let line = "python3 -c 'print(\"~/corporate\")'";
        assert_eq!(world.run(&engine, mode, line).action, Action::Ask, "{mode:?} {line}");
        for line in ["ls ~", "cat README.md", "grep -r x src"] {
            assert_eq!(world.run(&engine, mode, line).action, Action::Allow, "{mode:?} {line}");
        }
    }
}
