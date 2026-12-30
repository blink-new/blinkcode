//! Limits of `docs/performance.md` for searching: a repository of a million files.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::time::{Duration, Instant};

use serde_json::json;
use support::Bench;

const FOLDERS: usize = 1_000;
const FILES: usize = 1_000;

#[tokio::test]
#[ignore = "a limit: run with --release"]
async fn a_million_files_are_searched_in_seconds() {
    let bench = Bench::new();
    let root = bench.root();
    std::thread::scope(|scope| {
        for part in 0..16 {
            let root = &root;
            scope.spawn(move || {
                for folder in (part..FOLDERS).step_by(16) {
                    let folder = root.join(format!("d{:02}/f{folder:04}", folder % 100));
                    std::fs::create_dir_all(&folder).unwrap();
                    for file in 0..FILES {
                        std::fs::write(folder.join(format!("m{file}.rs")), "fn nothing() {}\n").unwrap();
                    }
                }
            });
        }
    });
    bench.write("d42/f0042/needle.rs", "fn needle() {}\n");

    let time = |name: &'static str, input: serde_json::Value, wanted: &'static str| {
        let bench = &bench;
        async move {
            let start = Instant::now();
            let found = bench.ok(name, input).await;
            let took = start.elapsed();
            assert!(found.contains(wanted), "{found}");
            println!("{name}: {took:?}");
            took
        }
    };
    // The files were written a moment ago; the first search waits for the disk.
    time("Grep", json!({"pattern": "needle"}), "needle.rs").await;
    let grep = time("Grep", json!({"pattern": "needle"}), "needle.rs").await;
    let glob = time("Glob", json!({"pattern": "needle*"}), "needle.rs").await;
    let deep = time("Glob", json!({"pattern": "d42/**/*.rs"}), "of 10001 files").await;
    assert!(grep < Duration::from_secs(6), "Grep took {grep:?}");
    assert!(glob < Duration::from_secs(2), "Glob took {glob:?}");
    assert!(deep < Duration::from_millis(200), "Glob in one folder took {deep:?}");
}

/// 1 GB from a command: read as fast as it comes, and never held in memory.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a limit: run with --release"]
async fn a_gigabyte_of_output_costs_no_memory() {
    let bench = Bench::new();
    let start = Instant::now();
    let text = bench
        .ok("Bash", json!({"command": "yes 'a line of forty bytes, more or less....' | head -c 1000000000"}))
        .await;
    let took = start.elapsed();
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let peak: u64 = status
        .lines()
        .find(|line| line.starts_with("VmHWM"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    println!("1 GB of output: {took:?}, {} MB at most", peak / 1024);
    assert!(text.len() < 31_000);
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert!(peak < 200 * 1024, "{peak} KB");
}
