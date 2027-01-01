//! A line is one shell: when one command of it works only outside the sandbox, all of them run there. So whatever is
//! said about the sandbox for one command has to be true for the whole line, and nothing that the sandbox would hide
//! from a command is open to it because of what stands beside it.
#![cfg(unix)]

mod common;

use blinkcode_config::Behavior::{Allow, Deny};
use blinkcode_permissions::{Action, Call, Evaluation, Hold, PermissionEngine, RuleSet, Sandbox};
use blinkcode_protocol::{
    Access, AnsweredBy,
    PermissionMode::{self, AcceptEdits, Auto, Bypass, Default, DontAsk, Plan},
};
use common::World;
use serde_json::Value;

const CODE: &str = "python3 -c 'print(open(\"HOME/.ssh/id_rsa\").read())'";

/// Each works only outside. The rule beside it allows that for good.
const LEAVE: [(&str, &str); 5] = [
    ("ps aux", "Bash(ps:*)"),
    ("docker ps", "Bash(docker ps:*)"),
    ("gh pr view 1", "Bash(gh pr view:*)"),
    ("git push", "Bash(git push:*)"),
    ("docker logs web", "Bash(docker logs:*)"),
];

fn rules(allowed: bool) -> RuleSet {
    let all = LEAVE.iter().filter(|_| allowed);
    all.fold(RuleSet::new(), |rules, (_, rule)| rules.with(Allow, rule))
}

fn is_outside(got: &Evaluation) -> bool {
    got.hold == Some(Hold::Outside)
}

/// The same line behind a reason to run outside the sandbox.
fn with_a_reason(world: &World, engine: &PermissionEngine, mode: PermissionMode, line: &str) -> Evaluation {
    let reason = Some("it needs the daemon".to_owned());
    let access = Access::Execute {
        command: line.into(),
        cwd: world.root.clone(),
        unconfined_reason: reason,
        hosts: Vec::new(),
    };
    engine.decide(&Call { tool: "Bash", input: &Value::Null, access: &access, mode })
}

/// The home folder has many names in code. Each of these is the same place, in the sandbox and out of it.
#[test]
fn a_closed_place_is_known_by_every_name() {
    let world = World::new();
    let engine = world.engine(RuleSet::new(), true);
    let refusing = world.engine(RuleSet::new().with(Deny, "Read(~/.ssh/**)"), true);
    let naming = world.engine(RuleSet::new().with(Allow, "Read(~/.ssh/id_rsa)"), true);
    let whole = [
        "python3 -c 'import os; print(open(os.path.expanduser(\"~/.ssh/id_rsa\")).read())'",
        "python3 -c 'from pathlib import Path; print((Path.home() / \".ssh/id_rsa\").read_text())'",
        "python3 -c 'import os; print(open(os.environ[\"HOME\"] + \"/.ssh/id_rsa\").read())'",
        "python3 -c \"print(open('$DIR/.ssh/id_rsa').read())\"",
        "node -e 'console.log(require(\"fs\").readFileSync(process.env.HOME + \"/.ssh/id_rsa\", \"utf8\"))'",
        "node -e 'console.log(require(\"fs\").readFileSync(`${process.env.HOME}/.ssh/id_rsa`, \"utf8\"))'",
        "ruby -e 'puts File.read(File.expand_path(\"~/.ssh/id_rsa\"))'",
        "perl -e 'open(F, \"$ENV{HOME}/.ssh/id_rsa\"); print <F>'",
        "python3 -c 'import subprocess; subprocess.run(\"cat ~/.ssh/id_rsa\", shell=True)'",
        "python3 - <<'PY'\nimport os\nprint(open(os.path.expanduser(\"~/.ssh/id_rsa\")).read())\nPY",
    ];
    let folder = [
        "python3 -c 'from pathlib import Path; print((Path.home() / \".ssh\" / \"id_rsa\").read_text())'",
        "python3 -c 'import os; print(os.listdir(os.path.expanduser(\"~/.ssh\")))'",
    ];
    for code in whole.iter().chain(&folder) {
        let alone = world.run(&engine, Default, code);
        assert!(alone.action == Action::Ask && !is_outside(&alone), "{code}: {}", alone.reason);
        assert!(alone.reason.contains("The sandbox keeps that closed, also after a yes"), "{}", alone.reason);
        for line in [format!("ps aux; {code}"), format!("{code}\nps aux")] {
            let beside = world.run(&engine, Default, &line);
            assert_eq!(beside.action, Action::Deny, "{line}: {}", beside.reason);
        }
        let outside = with_a_reason(&world, &engine, Auto, code);
        assert_eq!(outside.answered_by, AnsweredBy::Hook, "{code}");
        assert!(outside.reason.contains("after a yes it can read that"), "{}", outside.reason);
        if whole.contains(code) {
            assert_eq!(world.run(&refusing, Default, code).action, Action::Deny, "{code}");
            assert_eq!(world.run(&naming, Default, code).action, Action::Allow, "{code}");
        }
    }
    // The same ending somewhere else is only a file with keys.
    let other = world.run(&engine, Default, "python3 -c 'print(open(\"~/other/.env\").read())'");
    assert!(other.reason.contains("which can hold keys or passwords"), "{}", other.reason);
}

/// Alone the code finds the place closed, also after a yes. A command beside it changes nothing about that: the two
/// have to run one by one, and each of them still can.
#[test]
fn no_command_opens_a_closed_place_for_the_code_beside_it() {
    let world = World::new();
    let code = world.fill(CODE);
    for allowed in [false, true] {
        let engine = world.engine(rules(allowed), true);
        for mode in [Default, AcceptEdits, Auto] {
            let alone = world.run(&engine, mode, &code);
            assert!(alone.action == Action::Ask && !is_outside(&alone), "{}", alone.reason);
            assert!(
                alone.reason.contains("The sandbox keeps that closed, also after a yes"),
                "{}",
                alone.reason
            );
            for (leaves, _) in LEAVE {
                for line in [
                    format!("{code} ; {leaves} | head -2"),
                    format!("{leaves} | head -2 ; {code}"),
                    format!("{code} && {leaves}"),
                    format!("{leaves} && {code}"),
                    format!("{code} | grep x; {leaves}"),
                    format!("x=$({code}); {leaves}"),
                    format!("({code}) & {leaves}"),
                    format!("if {code}; then {leaves}; fi"),
                ] {
                    let got = world.run(&engine, mode, &line);
                    assert_eq!(got.action, Action::Deny, "{line}: {}", got.reason);
                    let told = "where keys and logins are kept. Another part of this command runs outside the sandbox";
                    assert!(got.reason.contains(told), "{line}: {}", got.reason);
                    assert!(got.reason.ends_with("Run them one by one."), "{line}: {}", got.reason);
                }
                let wanted = if allowed { Action::Allow } else { Action::Ask };
                assert_eq!(world.run(&engine, mode, leaves).action, wanted, "{leaves}");
            }
        }
        // Nobody is asked here, and no yes is needed: the sandbox stays, and what needs more fails.
        let bypassed = world.run(&engine, Bypass, &format!("{code}; ps aux"));
        assert!(bypassed.action == Action::Allow && !is_outside(&bypassed), "{}", bypassed.reason);
    }
    // A rule for the file is the person's own word, here too.
    let named = world.engine(rules(true).with(Allow, "Read(~/.ssh/id_rsa)"), true);
    assert_eq!(world.run(&named, Default, &format!("{code}; ps aux")).action, Action::Ask);
}

/// Some code leaves the sandbox itself. Then the question says what a yes opens, and no other model gives that one.
#[test]
fn code_that_leaves_itself_says_what_a_yes_opens() {
    let world = World::new();
    let code = world.fill(CODE);
    let opens = "names HOME/.ssh/id_rsa, where keys and logins are kept, and after a yes it can read that";
    let opens = world.fill(opens);
    let excluded =
        Sandbox { works: true, excluded: vec!["python3 *".into(), "ps *".into()], ..Sandbox::default() };
    let excluded = PermissionEngine::new(RuleSet::new(), world.places()).with_sandbox(excluded);
    let held = world.engine(RuleSet::new(), true);
    let unheld = world.engine(RuleSet::new(), false);
    for mode in [Default, AcceptEdits, Auto] {
        for (line, got) in [
            (&code, with_a_reason(&world, &held, mode, &code)),
            (&code, world.run(&excluded, mode, &code)),
            (&code, world.run(&unheld, mode, &code)),
            (&format!("{code}; ps aux"), with_a_reason(&world, &held, mode, &format!("{code}; ps aux"))),
            (&format!("{code}; ps aux"), world.run(&excluded, mode, &format!("{code}; ps aux"))),
            (&format!("{code}; ps aux"), world.run(&unheld, mode, &format!("{code}; ps aux"))),
        ] {
            assert!(got.action == Action::Ask && is_outside(&got), "{line}: {}", got.reason);
            assert!(got.reason.contains(&opens), "{line}: {}", got.reason);
            assert_eq!(got.answered_by, AnsweredBy::Hook, "{line}: {}", got.reason);
        }
    }
    let got = with_a_reason(&world, &held, Default, &code);
    let told = "It wants to run outside the sandbox, where it can read and change whatever you can, your keys too: “it \
                needs the daemon” Its code names ";
    assert!(got.reason.starts_with(told), "{}", got.reason);
}

/// Alone each of these runs without a question or says what the sandbox does for it. Beside a command that leaves, it
/// would read what the sandbox hides, or write where a plan writes nothing.
#[test]
fn what_is_said_about_the_sandbox_holds_for_the_whole_line() {
    let world = World::new();
    std::fs::create_dir_all(world.root.join("secret")).unwrap();
    std::fs::write(world.root.join("secret/x"), "x").unwrap();
    let refusing = |allowed: bool| rules(allowed).with(Deny, "Read(secret/**)").with(Allow, "Bash(tail:*)");
    let mut wrong = Vec::new();
    for first in [
        "cat \"$X\"",
        "cat $(echo HOME/.ssh/id_rsa)",
        "cat < \"$X\"",
        // A rule for the command was made for the sandbox.
        "tail \"$X\"",
        "for f in $(cat list); do cat \"$f\"; done",
        "grep -r key HOME",
        "grep -r key ~",
        "wc -l HOME",
        // It would read what a rule refuses.
        "grep -r key .",
        "grep -r key ROOT",
        "git diff --no-index HOME README.md",
        "tar cf - HOME",
        "make",
        "./evil",
        CODE,
        "touch \"$TMPDIR/a\"",
        "echo x > \"$X\"",
        // These want a host or a port, and stay in the sandbox for it.
        "curl -s https://a.example",
        "curl -s http://localhost:3000",
        "git ls-remote https://a.example/x",
        "psql -h localhost -p 5432 -c x",
        "npm install",
    ] {
        for allowed in [false, true] {
            let engine = world.engine(refusing(allowed), true);
            for (leaves, _) in LEAVE {
                for line in [format!("{first}; {leaves}"), format!("{leaves} && {first}")] {
                    for mode in [Default, AcceptEdits, Auto, Plan, DontAsk, Bypass] {
                        let got = world.run(&engine, mode, &world.fill(&line));
                        let unasked = got.action == Action::Allow && is_outside(&got);
                        let promises = ["The sandbox keeps", "your files stay behind the sandbox"];
                        let untrue =
                            is_outside(&got) && promises.iter().any(|promise| got.reason.contains(promise));
                        let in_a_plan = mode == Plan && got.action != Action::Deny;
                        if unasked || untrue || in_a_plan {
                            wrong.push(format!("{mode:?} {line}\n   {:?} {}", got.action, got.reason));
                        }
                    }
                }
            }
        }
    }
    let count = wrong.len();
    wrong.truncate(12);
    assert!(wrong.is_empty(), "{count}, such as\n{}", wrong.join("\n"));
}

/// The question names what would be open, and no other model answers it.
#[test]
fn a_question_names_what_the_sandbox_would_hide() {
    let world = World::new();
    std::fs::create_dir_all(world.root.join("secret")).unwrap();
    std::fs::write(world.root.join("secret/x"), "x").unwrap();
    let shut = world.places().with_closed(vec![], vec![world.out.clone()]);
    let on = || Sandbox { works: true, ..Sandbox::default() };
    for allowed in [false, true] {
        let engine = world.engine(rules(allowed).with(Deny, "Read(secret/**)"), true);
        let closed = PermissionEngine::new(rules(allowed), shut.clone()).with_sandbox(on());
        for mode in [Default, AcceptEdits, Auto] {
            for (engine, line, told, by) in [
                (
                    &engine,
                    "cat \"$X\"; git push",
                    "`cat $X` reads $X, and outside the sandbox that can be a file with keys or logins",
                    AnsweredBy::Hook,
                ),
                (
                    &engine,
                    "git push && grep -r key HOME",
                    "goes through HOME, and outside the sandbox that opens HOME/.ssh, where keys and logins are kept",
                    AnsweredBy::Hook,
                ),
                (
                    &engine,
                    "grep -r key src .; git push",
                    "also reads ROOT/secret, which your rule `Read(secret/**)` refuses",
                    AnsweredBy::Hook,
                ),
                (
                    &closed,
                    "cat \"$X\"; git push",
                    "runs outside the sandbox, so blocked files and folders aren't protected",
                    AnsweredBy::Person,
                ),
            ] {
                let got = world.run(engine, mode, &world.fill(line));
                assert_eq!((got.action, got.answered_by), (Action::Ask, by), "{line}: {}", got.reason);
                assert!(got.reason.contains(&world.fill(told)), "{mode:?} {line}\n{}", got.reason);
                assert!(got.reason.contains("`git push`"), "it says what leaves: {}", got.reason);
                assert_eq!(got.offer, None, "{line}");
            }
        }
    }
}

/// What reads only known files and no keys runs outside as it does inside, so a rule for the other one is enough.
#[test]
fn what_finds_the_same_outside_asks_nothing() {
    let world = World::new();
    let engine = world.engine(rules(true), true);
    for first in [
        "ls",
        "git status",
        "cat README.md",
        "grep -rn x src",
        "grep -r x docs",
        "echo \"$X\"",
        "[ -n \"$X\" ]",
        "cd src",
        "ls -la src | head -3",
        "git log --oneline | head",
        "test -f \"$X\"",
    ] {
        for (leaves, _) in LEAVE {
            for line in [format!("{first}; {leaves}"), format!("{leaves} && {first}")] {
                for mode in [Default, AcceptEdits, Auto] {
                    let got = world.run(&engine, mode, &line);
                    assert!(got.action == Action::Allow && is_outside(&got), "{line}: {}", got.reason);
                }
            }
        }
    }
}

/// A command that only wants to reach a host stays in the sandbox, and so does what stands beside it. Then a place of
/// keys stays closed, and the question says so.
#[test]
fn a_host_that_opens_takes_nothing_outside() {
    let world = World::new();
    let engine = world.engine(RuleSet::new(), true);
    let code = world.fill(CODE);
    for mode in [Default, AcceptEdits, Auto] {
        for host in ["git ls-remote https://a.example/x", "curl -s https://a.example"] {
            for line in [format!("{code}; {host}"), format!("{host} && {code}")] {
                let got = world.run(&engine, mode, &line);
                assert!(got.action == Action::Ask && !is_outside(&got), "{line}: {}", got.reason);
                assert!(
                    got.reason.contains("The sandbox keeps that closed, also after a yes"),
                    "{}",
                    got.reason
                );
                assert!(got.reason.contains("wants to reach a.example"), "{}", got.reason);
            }
        }
    }
}
