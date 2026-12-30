//! The limits of docs/performance.md. Run in the `limits` profile.
#![cfg(unix)]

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
