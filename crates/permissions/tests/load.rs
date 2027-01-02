//! The limits of docs/performance.md. Run in the `limits` profile.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a test may panic, and says what it measured")]

mod common;

use std::{
    collections::HashMap,
    fs,
    hint::black_box,
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use blinkcode_config::Behavior;
use blinkcode_permissions::{Action, RuleSet};
use blinkcode_protocol::PermissionMode;
use common::World;

/// For a computer that does [`something_fixed`] in this time. GitHub's machines differ by more than two
/// times, and a slower one gets that much more, so what fails here is our code and not the machine.
const LIMIT: Duration = Duration::from_micros(200);
const FIXED: Duration = Duration::from_nanos(25_500);

/// What a decision is made of, without any code of ours: short texts are made, taken apart, compared
/// and looked up, and the system is asked about files. The best of many, as below.
fn something_fixed(world: &World) -> Duration {
    let files = ["README.md", "src/main.rs", "docs/a.md", "not/there"].map(|name| world.root.join(name));
    let round = || {
        let mut known: HashMap<String, usize> = HashMap::new();
        for number in 0..150 {
            let text = format!("Bash(tool{number} build:*)");
            let length = text.split([' ', ':']).map(str::len).sum::<usize>();
            *known.entry(text.to_lowercase()).or_default() += length;
        }
        let found = files.iter().filter(|file| fs::symlink_metadata(file).is_ok()).count();
        (known, found)
    };
    let times = (0..500).map(|_| {
        let started = Instant::now();
        black_box(round());
        started.elapsed()
    });
    times.min().unwrap()
}

/// 95 of 100 decisions take under 200 µs, with the rules of a person who has many.
#[test]
#[ignore = "measures time"]
fn a_decision_takes_no_time() {
    let world = World::new();
    let mut rules = ["Bash(git:*)", "Bash(npm run:*)", "Bash(cargo:*)", "Read(**)"]
        .into_iter()
        .fold(RuleSet::new(), |rules, rule| rules.with(Behavior::Allow, rule));
    for number in 0..100 {
        rules = rules
            .with(Behavior::Allow, &format!("Bash(tool{number} build:*)"))
            .with(Behavior::Deny, &format!("Read(./private{number}/**)"));
    }
    let engine = world.engine(rules, true);
    // Nobody works in a project that was made in this very second. Of a folder that has just changed nothing is kept.
    std::thread::sleep(Duration::from_secs(4));
    let lines: Vec<String> = include_str!("lines/everyday.txt")
        .lines()
        .filter_map(|line| line.split_once(" | "))
        .map(|(_, command)| world.fill(command))
        .collect();
    let mut times: Vec<(Duration, &str)> = lines
        .iter()
        .map(|line| {
            let best = (0..20).map(|_| {
                let started = Instant::now();
                black_box(world.run(&engine, PermissionMode::Default, line));
                started.elapsed()
            });
            (best.min().unwrap(), line.as_str())
        })
        .collect();
    times.sort();
    let at = |percent: usize| times[(times.len() - 1) * percent / 100];
    println!("half {:?}, 95% {:?}, slowest {:?}", at(50).0, at(95).0, at(100));
    let fixed = something_fixed(&world);
    let slower = (fixed.as_secs_f64() / FIXED.as_secs_f64()).max(1.0);
    let limit = LIMIT.mul_f64(slower);
    println!("something fixed takes {fixed:?} here, so the limit is {limit:?}");
    assert!(at(95).0 < limit, "{:?}", at(95));
    assert!(at(100).0 < limit * 10, "{:?}", at(100));
}

/// Before each command the refused files of the project are looked up. That adds no more than
/// 10 ms, in a project with 100,000 files too.
#[test]
#[ignore = "measures time"]
fn refused_files_are_found_at_once() {
    let world = World::new();
    let refuse = |rules: &[&str]| {
        let set = rules.iter().fold(RuleSet::new(), |set, rule| set.with(Behavior::Deny, rule));
        world.engine(set, true)
    };
    for folder in 0..1_000 {
        let folder = world.root.join(format!("packages/p{}/src/m{folder}", folder % 50));
        std::fs::create_dir_all(&folder).unwrap();
        for file in 0..100 {
            std::fs::write(folder.join(format!("part{file}.ts")), "").unwrap();
        }
    }
    let deep = world.root.join("packages/p7/.env");
    std::fs::write(&deep, "x").unwrap();
    for rules in
        [&["Read(.env)"][..], &["Read(**/.env)", "Read(**/*.p12)", "Read(secrets/**)", "Read(~/.aws/**)"]]
    {
        let engine = refuse(rules);
        let started = Instant::now();
        assert_eq!(engine.refused_files().files, [world.root.join(".env"), deep.clone()]);
        println!("the first time: {:?}", started.elapsed());
        // What has just changed is read again.
        std::thread::sleep(Duration::from_secs(4));
        engine.refused_files();
        let best = (0..10).map(|_| {
            let started = Instant::now();
            std::hint::black_box(engine.refused_files());
            started.elapsed()
        });
        let best = best.min().unwrap();
        println!(
            "refused files with {} rules: {best:?}, unseen {:?}",
            rules.len(),
            engine.refused_files().unseen.is_some()
        );
        assert!(best < Duration::from_millis(10), "{best:?}");
    }
}

/// What Git has is read once from a large index, and a change of it is seen at once.
#[test]
#[ignore = "measures time"]
fn a_large_index_is_read_once() {
    let world = World::new();
    fs::remove_dir_all(world.root.join(".git")).unwrap();
    let git = |args: &[&str], input: &str| {
        let mut git = Command::new("git");
        git.args(args).current_dir(&world.root).stdin(Stdio::piped()).stdout(Stdio::null());
        let mut git = git.spawn().unwrap();
        git.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        assert!(git.wait().unwrap().success(), "{args:?}");
    };
    let line = |kind: &str, name: &str| format!("{kind} {} 0\t{name}\n", "1".repeat(40));
    let add = |lines: &str| git(&["update-index", "--add", "--index-info"], lines);
    git(&["init", "-q"], "");
    let files = (0..100_000)
        .map(|at| line("100644", &format!("packages/p{}/src/m{}/part{at}.ts", at % 50, at % 999)));
    add(&files.collect::<String>());
    add(&line("160000", "module"));
    let rules = ["Read(**/.env)", "Read(**/*.p12)", "Read(secrets/**)", "Read(~/.aws/**)"];
    let set = rules.iter().fold(RuleSet::new(), |set, rule| set.with(Behavior::Deny, rule));
    let engine = world.engine(set, true);
    let decide = || {
        let started = Instant::now();
        let action = world.run(&engine, PermissionMode::Default, "git diff").action;
        (started.elapsed(), action)
    };
    // While it has just changed it is read every time.
    let first = decide();
    assert_eq!(first.1, Action::Allow);
    std::thread::sleep(Duration::from_secs(4));
    decide();
    let later = (0..10).map(|_| decide()).min_by_key(|(took, _)| *took).unwrap();
    println!("an index with 100,000 files: the first time {:?}, later {:?}", first.0, later.0);
    // Each time the whole index is searched for other repositories, whose settings could start something.
    assert!(later.0 < Duration::from_millis(20), "{later:?}");

    // A repository that belongs to it and comes later, and a file that Git has from now on.
    fs::create_dir_all(world.root.join("module")).unwrap();
    git(&["init", "-q", "module"], "");
    git(&["-C", "module", "update-index", "--add", "--index-info"], &line("100644", "deep/.env"));
    assert_eq!(decide().1, Action::Ask, "the other repository has one");
    fs::remove_dir_all(world.root.join("module")).unwrap();
    assert_eq!(decide().1, Action::Allow);
    std::thread::sleep(Duration::from_secs(4));
    decide();
    add(&line("100644", "secrets/a.txt"));
    assert_eq!(decide().1, Action::Ask, "now Git has it");
}

/// A rule with many steps is compared with each command once for each step, however many ways lead through the line.
#[test]
#[ignore = "measures time"]
fn a_rule_with_many_steps_takes_no_longer_and_longer() {
    let world = World::new();
    for joint in ["; ", " | "] {
        let rule = format!("Bash({})", ["a*"; 6].join(joint));
        let engine = world.engine(RuleSet::new().with(Behavior::Deny, &rule), true);
        let line = vec!["a 1"; 100].join(joint);
        for mode in [PermissionMode::Bypass, PermissionMode::AcceptEdits] {
            let started = Instant::now();
            let got = world.run(&engine, mode, &line);
            let took = started.elapsed();
            println!("{rule} {mode:?}: {took:?}");
            assert_eq!(got.action, Action::Deny, "{rule}");
            assert!(took < Duration::from_millis(100), "{rule} took {took:?}");
        }
    }
}
