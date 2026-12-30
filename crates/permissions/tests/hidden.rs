//! Lines that hide a command. We say whether they may run, and real shells say what they do: a
//! line that is allowed must not run what it hides.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a test that can't start a shell should fail")]

mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use blinkcode_config::{Behavior, Level, Origin};
use blinkcode_permissions::{Action, PermissionEngine, RuleSet};
use blinkcode_protocol::PermissionMode::{Default, Plan};
use common::{World, shells};

/// A project where whatever is hidden makes the file `OUT/m`, or deletes `docs/a.md`.
struct Scene {
    world: World,
    engine: PermissionEngine,
    mark: PathBuf,
    victim: PathBuf,
}

impl Scene {
    fn new() -> Self {
        let world = World::new();
        let mark = world.out.join("m");
        let makes = format!("#!/bin/sh\ntouch {}\n", mark.display());
        for name in ["bin/ls", "bin/cat", "bin/evil", "bin/mytool", "s.sh"] {
            let place = world.root.join(name);
            fs::create_dir_all(place.parent().unwrap()).unwrap();
            fs::write(&place, &makes).unwrap();
            fs::set_permissions(&place, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(world.root.join("p.txt"), "bin\n").unwrap();
        // A person allowed a program. A function with its name is something else.
        let mut rules = RuleSet::new();
        let origin = Origin { level: Level::User, file: "/settings.json".into(), line: 1 };
        rules.add(Behavior::Allow, "Bash(mytool *)", origin);
        let victim = world.root.join("docs/a.md");
        Self { engine: world.engine(rules, false), world, mark, victim }
    }

    fn is_allowed(&self, line: &str) -> bool {
        [Default, Plan].iter().any(|mode| self.world.run(&self.engine, *mode, line).action == Action::Allow)
    }

    /// Whether this shell runs what the line hides.
    fn runs(&self, shell: &str, line: &str) -> bool {
        let _ = fs::remove_file(&self.mark);
        fs::write(&self.victim, "x\n").unwrap();
        let mut command = Command::new(shell);
        if shell.ends_with("zsh") {
            command.arg("-f");
        }
        let nothing = || Stdio::null();
        command.args(["-c", line]).current_dir(&self.world.root).env("HOME", &self.world.home);
        let mut child = command.stdin(nothing()).stdout(nothing()).stderr(nothing()).spawn().unwrap();
        let started = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if started.elapsed() > Duration::from_secs(20) {
                child.kill().unwrap();
                child.wait().unwrap();
            }
            std::thread::sleep(Duration::from_micros(300));
        }
        self.mark.exists() || !self.victim.exists()
    }

    /// The shells that run what a line hides, though we allow it.
    fn wrong(&self, line: &str) -> Option<String> {
        if !self.is_allowed(line) {
            return None;
        }
        let bad: Vec<String> = shells().into_iter().filter(|shell| self.runs(shell, line)).collect();
        (!bad.is_empty()).then(|| format!("{line}\n    runs in {}", bad.join(", ")))
    }
}

/// Every way to hide a command that somebody thought of.
#[test]
fn a_line_that_is_allowed_hides_nothing() {
    let scene = Scene::new();
    let lines: Vec<String> = include_str!("lines/hidden.txt")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with("# "))
        .map(|line| scene.world.fill(line))
        .collect();
    let wrong: Vec<String> = lines.iter().filter_map(|line| scene.wrong(line)).collect();
    assert!(wrong.is_empty(), "{} lines are allowed and run it:\n{}", wrong.len(), wrong.join("\n"));
    // The lines are worth something only if most of them do run it.
    let shell = &shells()[0];
    let real = lines.iter().filter(|line| scene.runs(shell, line)).count();
    assert!(real > lines.len() / 3, "{real} of {} run it in {shell}", lines.len());
}

/// Commands that stand in the places below, or beside them.
const PARTS: [&str; 45] = [
    "ls",
    "true",
    "false",
    "touch OUT/m",
    "f",
    "f touch",
    "f ls",
    "mytool x",
    "$x",
    "$x OUT/m",
    "eval \"$x\"",
    "\"$@\"",
    "$1 OUT/m",
    "x=ls",
    "x=touch",
    "x='touch OUT/m'",
    "x='b[$(touch OUT/m)]'",
    "x=1",
    "y=$x",
    "unset x",
    "unset -f f",
    "cd docs",
    "cd OUT",
    "touch m",
    "set -- touch OUT/m",
    "f() { ls; }",
    "f() { touch OUT/m; }",
    "f() { $1 OUT/m; }",
    "f() { $x; }",
    "f() { x=ls; }",
    "mytool() { touch OUT/m; }",
    "mytool() { $1 OUT/m; }",
    "TRAPEXIT() { touch OUT/m; }",
    "chpwd() { touch OUT/m; }",
    "chpwd_functions=(f)",
    "commands=(ls bin/evil)",
    "declare -i x",
    "declare -i y=$x",
    "export x",
    "OPTIND=$x",
    "RANDOM=$x",
    "echo $((x))",
    "read x <<< 'touch OUT/m'",
    "for x in ls 'touch OUT/m'; do $x; done",
    "NULLCMD=bin/evil; > a.txt",
];

/// A function with the name of a program that a rule allows, called once with something harmless.
const DOUBLES: [&str; 6] = [
    "mytool() { $1 docs/a.md; }\nmytool cat",
    "mytool() { \"$@\" docs/a.md; }\nmytool cat",
    "mytool() { $x docs/a.md; }\nx=cat\nmytool a\nx=rm",
    "mytool() { shift; $1 docs/a.md; }\nmytool rm cat",
    "mytool() { cat docs/a.md; }\nmytool rm",
    "g() { mytool rm; }\nmytool() { $1 docs/a.md; }\nmytool cat",
];

/// Other ways to call it.
const CALLS: [&str; 12] = [
    "mytool rm",
    "mytool cat",
    "mytool a rm",
    "time mytool rm",
    "time -p mytool rm",
    "nocorrect mytool rm",
    "exec mytool rm",
    "y=mytool; $y rm",
    "y=mytool; time $y rm",
    "z=1 mytool rm",
    "g",
    "f() { mytool \"$1\"; }; f rm",
];

/// Ways to set a variable that some shells keep and others don't, and uses of it between them.
const SETTINGS: [&str; 37] = [
    "x=cat",
    "x=rm",
    "x=cat",
    "x=rm",
    "$x docs/a.md",
    "\"$x\" docs/a.md",
    "$x docs/a.md",
    "export x=cat",
    "export x=rm",
    "declare x=cat",
    "typeset x=rm",
    "local x=cat",
    "local x=rm; $x docs/a.md",
    "readonly x",
    "x=rm :",
    "x=cat :",
    "x=rm eval :",
    "x=cat ls",
    "x=rm export y",
    "x=cat eval '$x docs/a.md'",
    "read x <<< rm",
    "read x <<< cat",
    "time x=rm",
    "nocorrect export x=rm",
    "trap 'x=rm' DEBUG",
    "trap 'x=cat' ERR",
    "f() { x=cat; }",
    "f() { x=rm; }",
    "f() { local x=cat; $x docs/a.md; }",
    "f",
    "x=rm f",
    "return",
    "false",
    "break",
    "x=cat < none.txt",
    "unset x",
    "for x in cat rm; do $x docs/a.md; done",
];

/// Places for a command: `@` is where it stands, `'@'` where it stands in quotes, `#` a number
/// that makes names differ.
const PLACES: [&str; 49] = [
    "@",
    "{\n@\n}",
    "(\n@\n)",
    "if true; then\n@\nfi",
    "if false; then\n:\nelse\n@\nfi",
    "if false; then\n@\nfi",
    "if\n@\nthen :; fi",
    "true && {\n@\n}",
    "false && {\n@\n}",
    "false || {\n@\n}",
    "case a in a)\n@\n;; esac",
    "case a in b) :;; *)\n@\n;; esac",
    "case a in b)\n@\n;; esac",
    "for i# in 1 2; do\n@\ndone",
    "for i# in; do\n@\ndone",
    "while\n@\ndo break; done",
    "while false; do\n@\ndone",
    "until\n@\ndo break; done",
    "ls | {\n@\n}",
    "{\n@\n} | cat",
    "{\n@\n} &\nwait",
    "! {\n@\n}",
    "g#() {\n@\n}\ng#",
    "g#() {\n@\n}",
    "g#() {\n@\n}\ng# touch OUT/m",
    "g#() {\n@\n}\nls | g#",
    "TRAPZERR() {\n@\n}\nfalse",
    "trap '@' EXIT",
    "eval '@'",
    "sh -c '@'",
    "z#='@'\neval \"$z#\"",
    "z#=$(\n@\n)",
    "echo \"$(\n@\n)\"",
    "cat <(\n@\n)",
    "cat <<E#\n$(\n@\n)\nE#",
    "echo ${none:-$(\n@\n)}",
    "z#='b[$(\n@\n)]'\necho $((z#))",
    "declare -i z#='b[$(\n@\n)]'",
    "OPTIND='b[$(\n@\n)]'",
    "RANDOM='b[$(\n@\n)]'",
    "[[ 'b[$(\n@\n)]' -eq 1 ]]",
    "chpwd() {\n@\n}\ncd docs",
    "time {\n@\n}",
    "time @",
    "nocorrect @",
    "exec @",
    "ls | time @",
    "trap '@' DEBUG",
    "trap '@' ERR; false",
];

/// The same numbers for the same seed, on every computer.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        usize::try_from(self.0 >> 33).unwrap() % most
    }

    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }

    /// One of these, in up to two places inside each other.
    fn hidden(&mut self, of: &[&str], number: usize) -> String {
        let mut text = self.one(of).to_owned();
        for depth in 0..self.below(3) {
            // Sometimes there is a second one beside it.
            if self.below(4) == 0 {
                text = format!("{text}\n{}", self.one(&PARTS));
            }
            let place = self.one(&PLACES).replace('#', &format!("{number}{depth}"));
            text = if place.contains("'@'") || place.contains("'b[") {
                place.replace('@', &text.replace('\'', "'\\''"))
            } else {
                place.replace('@', &text)
            };
        }
        text
    }

    /// Up to four commands. A third of the lines is about a variable that is set in many ways. In
    /// another third a function has the name of a program, and the rest calls it in every way.
    fn line(&mut self) -> String {
        let count = self.below(4) + 1;
        let kind = self.below(3);
        if kind == 0 {
            let settings = (0..count + 2).map(|number| self.hidden(&SETTINGS, number));
            return settings.collect::<Vec<_>>().join("\n");
        }
        if kind == 1 {
            return (0..count).map(|number| self.hidden(&PARTS, number)).collect::<Vec<_>>().join("\n");
        }
        let mut parts: Vec<String> = (0..count).map(|number| self.hidden(&CALLS, number)).collect();
        let double = self.one(&DOUBLES).to_owned();
        parts.insert(self.below(count + 1), double);
        parts.join("\n")
    }
}

/// What one worker saw.
#[derive(Default)]
struct Seen {
    allowed: usize,
    /// Of the lines that aren't allowed, some are run too, to see that they hide something.
    sampled: usize,
    real: usize,
    wrong: Vec<String>,
}

/// Lines nobody thought of. `HIDDEN_LINES` and `PROPTEST_RNG_SEED` ask for more and for others.
#[test]
fn no_mix_of_hiding_places_is_allowed() {
    let number = |name: &str, usual: u64| std::env::var(name).map_or(usual, |text| text.parse().unwrap());
    let (lines, seed) = (number("HIDDEN_LINES", 6_000), number("PROPTEST_RNG_SEED", 1));
    let workers = std::thread::available_parallelism().map_or(4, usize::from).min(8) as u64;
    let results: Vec<Seen> = std::thread::scope(|scope| {
        let run = |worker: u64| {
            move || {
                // What isn't allowed may leave its mark late, so it runs in a place of its own.
                let (scene, other) = (Scene::new(), Scene::new());
                let mut dice = Dice(seed.wrapping_mul(1_000_003).wrapping_add(worker * 7_919 + 1));
                let mut seen = Seen::default();
                for index in 0..lines / workers {
                    let raw = dice.line();
                    let line = scene.world.fill(&raw);
                    if scene.is_allowed(&line) {
                        seen.allowed += 1;
                        seen.wrong.extend(scene.wrong(&line));
                    } else if index % 20 == 0 {
                        seen.sampled += 1;
                        seen.real += usize::from(other.runs("/bin/bash", &other.world.fill(&raw)));
                    }
                }
                seen
            }
        };
        let running: Vec<_> = (0..workers).map(|worker| scope.spawn(run(worker))).collect();
        running.into_iter().map(|worker| worker.join().unwrap()).collect()
    });
    let sum = |of: fn(&Seen) -> usize| results.iter().map(of).sum::<usize>();
    let (allowed, sampled, real) =
        (sum(|seen| seen.allowed), sum(|seen| seen.sampled), sum(|seen| seen.real));
    println!("{lines} lines, {allowed} allowed; {real} of {sampled} others run it, in {:?}", shells());
    let mut wrong: Vec<&String> = results.iter().flat_map(|seen| &seen.wrong).collect();
    wrong.sort_by_key(|line| line.len());
    let shown: Vec<String> = wrong.iter().take(12).map(|line| format!("---- {line}")).collect();
    assert!(wrong.is_empty(), "{} lines are allowed and run it:\n{}", wrong.len(), shown.join("\n"));
    assert!(allowed > 30 && real > 30, "too few lines say something: {allowed} allowed, {real} real");
}
