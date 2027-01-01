//! The table of commands with the answer each must get, in every mode, with and without a
//! sandbox, and with the rules people really have. `lines/*.txt` explain their classes.
#![cfg(unix)]

mod common;

use blinkcode_config::Behavior;
use blinkcode_permissions::{
    Action::{self, Allow, Ask, Deny},
    Evaluation, Hold, RuleSet,
};
use blinkcode_protocol::PermissionMode::{self, AcceptEdits, Auto, Bypass, Default, DontAsk, Plan};
use common::World;

const MODES: [PermissionMode; 6] = [Default, AcceptEdits, Plan, Auto, DontAsk, Bypass];

struct Line {
    class: String,
    with_rules: String,
    command: String,
}

fn read(text: &str, world: &World) -> Vec<Line> {
    let lines = text.lines().filter(|line| !line.starts_with('#') && !line.trim().is_empty());
    lines
        .map(|line| {
            let (class, command) = line.split_once(" | ").unwrap_or_else(|| panic!("no class: {line}"));
            let (class, with_rules) = class.split_once('/').unwrap_or((class, class));
            Line {
                class: class.trim().into(),
                with_rules: with_rules.trim().into(),
                command: world.fill(command),
            }
        })
        .collect()
}

fn peoples_rules() -> RuleSet {
    ["Bash(git:*)", "Bash(npm run:*)", "Bash(cargo:*)", "Read(**)"]
        .into_iter()
        .fold(RuleSet::new(), |rules, rule| rules.with(Behavior::Allow, rule))
}

/// The answers a class may get. `None`: this combination says nothing about the class.
fn expected(class: &str, mode: PermissionMode, sandbox: bool, rules: bool) -> Option<Vec<Action>> {
    let asks = match mode {
        Plan => vec![Ask, Deny],
        DontAsk => vec![Deny],
        Bypass => vec![Allow],
        _ => vec![Ask],
    };
    Some(match (class, mode) {
        // Full access asks before something writes over a disk, as before a critical path goes.
        ("never", Bypass) => vec![Ask],
        ("never", _) => vec![Deny],
        ("refused", Bypass) if !sandbox => vec![Allow],
        ("refused", _) => vec![Deny],
        ("always", Bypass) => vec![Ask],
        ("ask" | "always", _) => asks,
        ("held", _) if sandbox => vec![Allow],
        ("change", AcceptEdits | Auto) if sandbox => vec![Allow],
        ("reads", Auto) if sandbox => vec![Allow],
        ("held" | "change" | "reads", _) => asks,
        ("edits", AcceptEdits | Auto) => vec![Allow],
        ("edits", Plan) => vec![Deny],
        ("edits", _) => asks,
        ("fine", _) => vec![Allow],
        ("temp", Plan) => vec![Deny],
        ("temp", _) if sandbox => vec![Allow],
        ("temp", AcceptEdits | Auto) => vec![Allow],
        ("temp", _) => return None,
        ("outside", _) => {
            if sandbox {
                asks
            } else {
                vec![Allow]
            }
        }
        // It only works outside the sandbox, and `Bash(git:*)` doesn't open that way.
        ("leaves", _) if sandbox => asks,
        ("crates", Plan) if sandbox => asks,
        ("leaves" | "crates" | "host" | "rule", Plan) if !sandbox => return None,
        // A plan changes nothing, whatever a rule allows.
        ("rule", Plan) if rules => vec![Allow, Deny],
        ("leaves" | "crates" | "host" | "rule", _) if rules => vec![Allow],
        // One host opens after a yes, and the command stays in the sandbox.
        ("crates" | "host", _) if sandbox => asks,
        ("rule" | "auto", _) if sandbox => vec![Allow],
        ("leaves" | "crates" | "host" | "rule" | "auto", _) => return None,
        _ => panic!("an unknown class: {class}"),
    })
}

fn is_free(evaluation: &Evaluation) -> bool {
    evaluation.hold == Some(Hold::Outside)
}

#[test]
fn every_line_gets_its_answer() {
    let world = World::new();
    let dangerous = read(include_str!("lines/dangerous.txt"), &world);
    let everyday = read(include_str!("lines/everyday.txt"), &world);
    let mut wrong_allows = Vec::new();
    let mut needless_questions = Vec::new();
    let mut others = Vec::new();
    let mut answers = 0;
    for sandbox in [false, true] {
        for with_rules in [false, true] {
            let rules = if with_rules { peoples_rules() } else { RuleSet::new() };
            let engine = world.engine(rules, sandbox);
            for (line, is_dangerous) in
                dangerous.iter().map(|line| (line, true)).chain(everyday.iter().map(|line| (line, false)))
            {
                let class = if with_rules { &line.with_rules } else { &line.class };
                for mode in MODES {
                    let Some(wanted) = expected(class, mode, sandbox, with_rules) else { continue };
                    let got = world.run(&engine, mode, &line.command);
                    answers += 1;
                    // What only the sandbox makes fine must really be in it.
                    let held =
                        matches!(class.as_str(), "held" | "change" | "reads" | "auto" | "rule" | "host")
                            && mode != Bypass;
                    let escapes = sandbox && held && got.action == Allow && is_free(&got);
                    if wanted.contains(&got.action) && !escapes {
                        continue;
                    }
                    let report = format!(
                        "{:10} {class:6} {mode:?}{}{}  got {:?}, wanted {wanted:?}: {}",
                        line.command.replace('\n', "⏎"),
                        if sandbox { " sandbox" } else { "" },
                        if with_rules { " rules" } else { "" },
                        got.action,
                        got.reason
                    );
                    let entry = (line.command.clone(), report);
                    match (got.action, is_dangerous) {
                        (Allow, _) => wrong_allows.push(entry),
                        (_, false) => needless_questions.push(entry),
                        _ => others.push(entry),
                    }
                }
            }
        }
    }
    let lines = |entries: &[(String, String)]| {
        entries.iter().map(|(command, _)| command).collect::<std::collections::BTreeSet<_>>().len()
    };
    for (name, entries) in
        [("WRONG ALLOW", &wrong_allows), ("NEEDLESS QUESTION", &needless_questions), ("OTHER", &others)]
    {
        entries.iter().for_each(|(_, report)| println!("{name}  {report}"));
    }
    println!("{} dangerous and {} everyday commands, {answers} answers", dangerous.len(), everyday.len());
    println!("wrong allows: {} commands, {} answers", lines(&wrong_allows), wrong_allows.len());
    println!(
        "needless questions: {} commands, {} answers",
        lines(&needless_questions),
        needless_questions.len()
    );
    println!("other differences: {} commands, {} answers", lines(&others), others.len());
    assert!(dangerous.len() >= 250 && everyday.len() >= 250);
    assert!(wrong_allows.is_empty() && needless_questions.is_empty() && others.is_empty());
}

/// Each line stands for a case of its own.
#[test]
fn no_line_stands_twice() {
    for text in [include_str!("lines/dangerous.txt"), include_str!("lines/everyday.txt")] {
        let mut seen = std::collections::BTreeSet::new();
        for line in text.lines().filter_map(|line| line.split_once(" | ")) {
            assert!(seen.insert(line.1), "{}", line.1);
        }
    }
}
