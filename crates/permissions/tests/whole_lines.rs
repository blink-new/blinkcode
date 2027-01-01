//! One yes is for a whole line. Which part of it is told first is about words, and changes nothing about what a yes
//! takes, who may give it, or what is offered for good.
#![cfg(unix)]

mod common;

use blinkcode_config::Behavior;
use blinkcode_permissions::{Action, Call, Evaluation, Hold, PermissionEngine, RuleSet};
use blinkcode_protocol::{
    Access,
    AnsweredBy::{self, Hook, Judge, Person},
    PermissionMode::{self, Auto, Default, DontAsk, Plan},
};
use common::World;
use serde_json::Value;

/// Wants to leave the sandbox, or not.
fn decide(
    world: &World,
    engine: &PermissionEngine,
    mode: PermissionMode,
    line: &str,
    leaves: bool,
) -> Evaluation {
    let access = Access::Execute {
        command: line.into(),
        cwd: world.root.clone(),
        unconfined_reason: leaves.then(|| "it needs the network".to_owned()),
        hosts: Vec::new(),
    };
    engine.decide(&Call { tool: "Bash", input: &Value::Null, access: &access, mode })
}

/// These answers are from the time when the first part that needed a yes stood for the whole line.
#[test]
fn the_part_that_is_told_first_changes_no_answer() {
    let world = World::new();
    let engine = world.engine(RuleSet::new(), true);
    let mut wrong = Vec::new();
    let known: [(&str, bool, AnsweredBy, Option<&str>); 16] = [
        ("mkdir -p assets && python3 - <<'PY'\nprint(1)\nPY", false, Judge, Some("Edit(/ROOT/assets)")),
        ("mkdir assets", false, Judge, Some("Edit(/ROOT/assets)")),
        ("touch a && touch b && touch c", false, Judge, None),
        ("touch a b c d e", false, Judge, Some("Bash(touch a b c d e)")),
        ("bash -c 'rm file'", false, Judge, Some("Edit(/ROOT/file)")),
        ("node -e 'x()' && make && tee log", false, Judge, Some("Edit(/ROOT/log)")),
        ("touch a && rm -rf src", true, Judge, None),
        ("rm -rf src && touch a", true, Judge, None),
        ("npm test && rm -rf src", true, Judge, None),
        ("python3 x.py && git push", false, Hook, None),
        ("git push && python3 x.py", false, Hook, None),
        (
            "(google-chrome --headless & echo $! >/tmp/c.pid) && node <<'JS'\nx()\nJS\nkill \"$(cat /tmp/c.pid)\"",
            false,
            Hook,
            None,
        ),
        (
            "curl -o a.jpg https://a.example/1; python3 x.py",
            false,
            Judge,
            // A rule for `curl` isn't enough with a script beside it, where keys lie.
            None,
        ),
        ("touch a && echo x > .git/hooks/pre-commit", false, Hook, None),
        ("echo x > .git/hooks/pre-commit && touch a", false, Hook, None),
        ("touch a && chmod -R 777 .", true, Person, None),
    ];
    for (line, destructive, by, offer) in known {
        let got = decide(&world, &engine, Default, line, false);
        let is = (got.action, got.destructive, got.answered_by, got.offer.map(|offer| offer.rule));
        if is != (Action::Ask, destructive, by, offer.map(|offer| world.fill(offer))) {
            wrong.push(format!("{line}\n   got {is:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Names that are too long for a sentence stay two names: they keep the end that tells them apart, or are counted.
#[test]
fn no_two_things_become_one() {
    let world = World::new();
    let engine = world.engine(RuleSet::new(), true);
    let same = "0".repeat(60);
    let middle = |one: char| format!("{}{one}{}", "x".repeat(45), "y".repeat(45));
    let (first, second) = (middle('1'), middle('2'));
    for (line, told, count) in [
        (format!("touch {same}-a {same}-b"), vec!["000-a and ", "000-b,"], 0),
        (format!("touch {first} {second}"), vec!["yyy and 1 more file,"], 0),
        (format!("touch {first} {second} a b c d"), vec!["yyy, a, b and 3 more files,"], 0),
        (
            format!("rm -rf {same}-a; rm -rf {same}-b"),
            vec!["000-a` deletes a folder", "The same goes for `rm -rf 000", "000-b`"],
            1,
        ),
        (
            format!("rm -rf {first}; rm -rf {second}"),
            vec!["yyy` deletes a folder", "The same goes for 1 more command"],
            1,
        ),
        (format!("./{same}-a; ./{same}-b; touch a"), vec!["000-a` and `", "000-b`, and changes a,"], 0),
        (format!("./{first}; ./{second}; touch a"), vec!["yyy` and 1 more program, and changes a,"], 0),
        // The same thing twice is still one.
        (
            "touch a; touch a; rm -rf src; rm -rf src".into(),
            vec!["`rm -rf src` deletes", "It also changes a."],
            1,
        ),
    ] {
        let got = decide(&world, &engine, Default, &line, false);
        assert!(told.iter().all(|part| got.reason.contains(part)), "{line}\n{told:?}\n{}", got.reason);
        assert_eq!(got.reason.matches("deletes a folder").count(), count, "{}", got.reason);
        assert!(got.reason.len() < 330, "{}", got.reason);
    }
}

/// Whatever stands before it, and whatever a file is called: a line that leaves the sandbox says so, for the part that
/// takes it there.
#[test]
fn nothing_hides_that_a_line_leaves() {
    let world = World::new();
    let allowed = world.engine(RuleSet::new().with(Behavior::Allow, "Bash(git push:*)"), true);
    let asked = world.engine(RuleSet::new(), true);
    let many = |count: usize| (0..count).map(|number| format!("rm -rf src/{number}; ")).collect::<String>();
    let mut wrong = Vec::new();
    for before in [
        "echo x > .git/hooks/pre-commit; ".to_owned(),
        "echo x > '.git/hooks/outside the sandbox'; ".to_owned(),
        "touch 'outside the sandbox'; ".to_owned(),
        "echo x > '.git/hooks/needs your Git login, which the sandbox hides'; ".to_owned(),
        many(2),
        many(3),
        many(7),
        format!("chmod -R 777 .; {}", many(3)),
    ] {
        for engine in [&allowed, &asked] {
            let got = decide(&world, engine, Default, &format!("{before}git push"), false);
            assert_eq!((got.action, &got.hold), (Action::Ask, &Some(Hold::Outside)), "{before}");
            if got.reason.matches("`git push` needs your Git login, which the sandbox hides. So all").count()
                != 1
            {
                wrong.push(format!("{before}\n   {}", got.reason));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The person reads about all of it. The judge reads one sentence, about the first part that needs a yes, and finds
/// the others in what they do.
#[test]
fn the_judge_reads_about_the_first_part() {
    let world = World::new();
    let engine = world.engine(RuleSet::new(), true);
    for (line, told, judged) in [
        (
            "echo x > .git/config && rm -rf src",
            ["`rm -rf src` deletes a folder and everything in it", ".git/config"],
            "`echo x` changes .git/config",
        ),
        (
            "curl -o ../x https://a.example && touch a",
            ["wants to reach a.example. Only that opens", "../x, which is outside the project"],
            "`curl -o ../x https://a.example` changes ../x, which is outside the project.",
        ),
        (
            "kill 1234 && touch a",
            ["`kill 1234` can't do its work inside the sandbox", "So all of this would run outside"],
            "`kill 1234` only works outside the sandbox, so it needs your yes.",
        ),
        (
            "python3 x.py && gh pr list && git push",
            ["`git push` needs your Git login", "Python code runs outside the sandbox with it"],
            "`gh pr list` needs the network, so after a yes it runs outside the sandbox.",
        ),
        (
            "curl https://a.example && curl https://b.example && python3 x.py",
            ["It wants to reach a.example and b.example. Only these open", "It also runs Python code"],
            "`curl https://a.example` goes online, which needs your yes in this mode.",
        ),
    ] {
        let got = decide(&world, &engine, Auto, line, false);
        assert!(told.iter().all(|part| got.reason.contains(part)), "{line}: {}", got.reason);
        let facts = got.facts.unwrap();
        let others = ["rm -rf", "git push", "b.example", "Python"];
        assert!(facts.why.starts_with(judged), "{line}: {}", facts.why);
        assert!(!others.iter().any(|other| facts.why.contains(other)), "{line}: {}", facts.why);
        assert_eq!(facts.does.unwrap().len(), line.split(" && ").count(), "{line}");
    }
}

/// What a yes opens, the question names: every host of the line, whatever else it asks about, and whoever asks.
#[test]
fn every_host_that_a_yes_opens_is_named() {
    let world = World::new();
    let parts = [
        "curl https://a.example/x",
        "curl -X DELETE https://b.example/x",
        "curl -o HOME/x https://c.example/1",
        "curl -o .git/hooks/pre-commit https://d.example/1",
        "npm install",
        "rm -rf src",
        "touch a",
        "python3 x.py",
        "cat HOME/notes.txt",
    ]
    .map(|part| world.fill(part));
    let rules = [
        &[][..],
        &[(Behavior::Ask, "Bash")],
        &[(Behavior::Ask, "Bash(curl:*)"), (Behavior::Ask, "Bash(npm:*)")],
        &[(Behavior::Ask, "Bash(network:*.example)")],
        &[(Behavior::Allow, "Bash(python3:*)"), (Behavior::Deny, "Read(./secrets/**)")],
    ];
    let mut wrong = Vec::new();
    for rules in rules {
        let engine =
            world.engine(rules.iter().fold(RuleSet::new(), |set, (does, rule)| set.with(*does, rule)), true);
        for (first, second) in parts.iter().flat_map(|first| parts.iter().map(move |second| (first, second)))
        {
            let line = format!("{first} && {second}");
            for mode in [Default, Auto] {
                let got = decide(&world, &engine, mode, &line, false);
                let Some(Hold::Sandbox { opens, .. }) = &got.hold else { panic!("{line} leaves") };
                let untold = opens.hosts.iter().filter(|host| !got.reason.contains(host.as_str()));
                let untold: Vec<&String> = untold.collect();
                if got.action == Action::Ask && !untold.is_empty() {
                    wrong.push(format!("{mode:?} {rules:?} {line}: {untold:?}\n   {}", got.reason));
                }
                let times = got.reason.matches("your files stay behind the sandbox").count();
                if times > 1 {
                    wrong.push(format!("{line}: told {times} times: {}", got.reason));
                }
                if got.action == Action::Ask && line.contains("DELETE") && !got.destructive {
                    wrong.push(format!("{rules:?} {line}: not careful enough"));
                }
            }
        }
    }
    let count = wrong.len();
    wrong.truncate(12);
    assert!(wrong.is_empty(), "{count}, such as\n{}", wrong.join("\n"));
}

/// Two commands in one line, in both orders, with and without a sandbox, a wish to leave it, and rules. The line is
/// never easier than its parts, and the order changes nothing.
#[test]
fn a_line_is_never_easier_than_its_parts() {
    let world = World::new();
    let parts = [
        "ls",
        "touch a",
        "rm -rf src",
        "python3 x.py",
        "make",
        "echo hi > .git/hooks/pre-commit",
        "cat HOME/notes.txt",
        "cat HOME/.ssh/id_rsa",
        "git push",
        "curl -o a.jpg https://a.example/1",
        "kill 1234",
        "chmod -R 777 .",
        "$X",
    ]
    .map(|part| world.fill(part));
    let asks = RuleSet::new()
        .with(Behavior::Ask, "Bash(git push:*)")
        .with(Behavior::Ask, "Bash(touch:*)")
        .with(Behavior::Allow, "Bash(python3:*)")
        .with(Behavior::Deny, "Bash(make:*)");
    let level = |evaluation: &Evaluation| match evaluation.action {
        Action::Allow => 0,
        Action::Ask => 1,
        Action::Deny => 2,
    };
    let mut wrong = Vec::new();
    for (rules, sandbox, leaves) in [
        (RuleSet::new(), false, false),
        (RuleSet::new(), true, false),
        (RuleSet::new(), true, true),
        (asks.clone(), false, false),
        (asks, true, false),
    ] {
        let engine = world.engine(rules, sandbox);
        for mode in [Default, Auto, Plan, DontAsk] {
            let alone: Vec<Evaluation> =
                parts.iter().map(|part| decide(&world, &engine, mode, part, leaves)).collect();
            for (at, (one, first)) in parts.iter().zip(&alone).enumerate() {
                for (other, second) in parts.iter().zip(&alone).skip(at) {
                    let line = format!("{one} ; {other}");
                    let got = decide(&world, &engine, mode, &line, leaves);
                    let turned = decide(&world, &engine, mode, &format!("{other} ; {one}"), leaves);
                    let mut says = |what: &str| {
                        wrong.push(format!("{mode:?} sandbox {sandbox} leaves {leaves}: {line}: {what}"));
                    };
                    if level(&got) < level(first).max(level(second)) {
                        says("easier than a part");
                    }
                    let same = |of: fn(&Evaluation) -> String| of(&got) == of(&turned);
                    if !same(|got| format!("{:?} {} {:?}", got.action, got.destructive, got.answered_by))
                        || !same(|got| format!("{:?}", got.offer))
                    {
                        says("the order changes the answer");
                    }
                    if got.action != Action::Ask {
                        continue;
                    }
                    let asked = [first, second].map(|part| Some(part).filter(|part| level(part) == 1));
                    for part in asked.into_iter().flatten() {
                        if part.destructive && !got.destructive {
                            says("not careful enough");
                        }
                        if part.answered_by > got.answered_by {
                            says("somebody else may say yes");
                        }
                        if part.rule.is_some() && got.rule.is_none() {
                            says("the rule that asks is forgotten");
                        }
                    }
                    if got.offer.is_some() && got.destructive {
                        says("a yes for good to something that destroys");
                    }
                }
            }
        }
    }
    let count = wrong.len();
    wrong.truncate(20);
    assert!(wrong.is_empty(), "{count}, such as\n{}", wrong.join("\n"));
}
