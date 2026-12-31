//! The limits of docs/performance.md. Run in the `limits` profile.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a test may panic, and says what it measured")]

mod common;

use std::time::{Duration, Instant};

use blinkcode_config::Behavior;
use blinkcode_permissions::RuleSet;
use blinkcode_protocol::PermissionMode;
use common::World;

/// A normal decision takes under 200 µs, with the rules of a person who has many.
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
                std::hint::black_box(world.run(&engine, PermissionMode::Default, line));
                started.elapsed()
            });
            (best.min().unwrap(), line.as_str())
        })
        .collect();
    times.sort();
    let at = |percent: usize| times[(times.len() - 1) * percent / 100];
    println!("half {:?}, 95% {:?}, slowest {:?}", at(50).0, at(95).0, at(100));
    assert!(at(50).0 < Duration::from_micros(200) && at(95).0 < Duration::from_micros(200), "{:?}", at(95));
    assert!(at(100).0 < Duration::from_millis(2), "{:?}", at(100));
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
