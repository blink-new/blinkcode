//! Limits of `docs/performance.md`: a repository of a million files, and a gigabyte of output.
//!
//! Seconds depend on the machine, so each limit is a multiple of the plainest way to do the
//! same work, measured in the same run. The seconds are printed.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    io::Read,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use ignore::{WalkBuilder, WalkState};
use serde_json::json;
use support::Bench;

const FOLDERS: usize = 1_000;
const FILES: usize = 1_000;
/// The best of a few rounds is what the code can do; the others show what else was running.
const ROUNDS: usize = 3;

/// Do `work` for every folder, on all cores.
fn every_folder(root: &Path, work: impl Fn(&Path) + Sync) {
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let work = &work;
    std::thread::scope(|scope| {
        for part in 0..threads {
            scope.spawn(move || {
                for folder in (part..FOLDERS).step_by(threads) {
                    work(&root.join(format!("d{:02}/f{folder:04}", folder % 100)));
                }
            });
        }
    });
}

/// The same walk without a search. With `read`, every file is also opened and read once,
/// which no search can do without.
fn plain_walk(root: &Path, read: bool) -> Duration {
    let start = Instant::now();
    let bytes = AtomicU64::new(0);
    let mut walk = WalkBuilder::new(root);
    walk.hidden(false).require_git(false).filter_entry(|entry| entry.file_name() != ".git");
    walk.build_parallel().run(|| {
        let mut buffer = vec![0; 64 * 1024];
        let bytes = &bytes;
        Box::new(move |entry| {
            let entry = entry.unwrap();
            if read && entry.file_type().unwrap().is_file() {
                let mut file = std::fs::File::open(entry.path()).unwrap();
                while let count @ 1.. = file.read(&mut buffer).unwrap() {
                    bytes.fetch_add(count as u64, Ordering::Relaxed);
                }
            }
            WalkState::Continue
        })
    });
    assert_eq!(read, bytes.into_inner() > 0);
    start.elapsed()
}

#[tokio::test]
#[ignore = "a limit: run with --release"]
async fn a_million_files_are_searched_as_fast_as_they_can_be_read() {
    let bench = Bench::new();
    let root = bench.root();
    let start = Instant::now();
    // Links are much quicker to make than files, and are found, opened and read the same way.
    every_folder(&root, |folder| {
        std::fs::create_dir_all(folder).unwrap();
        let first = folder.join("m0.rs");
        std::fs::write(&first, "fn nothing() {}\n").unwrap();
        for file in 1..FILES {
            std::fs::hard_link(&first, folder.join(format!("m{file}.rs"))).unwrap();
        }
    });
    bench.write("d42/f0042/needle.rs", "fn needle() {}\n");
    println!("made in {:?}", start.elapsed());

    let time = |name: &'static str, input: serde_json::Value, wanted: &'static str| {
        let bench = &bench;
        async move {
            let start = Instant::now();
            let found = bench.ok(name, input).await;
            assert!(found.contains(wanted), "{found}");
            start.elapsed()
        }
    };
    let mut best = [Duration::MAX; 5];
    for _ in 0..ROUNDS {
        let round = [
            plain_walk(&root, true),
            time("Grep", json!({"pattern": "needle"}), "needle.rs").await,
            plain_walk(&root, false),
            time("Glob", json!({"pattern": "needle*"}), "needle.rs").await,
            time("Glob", json!({"pattern": "d42/**/*.rs"}), "of 10001 files").await,
        ];
        best = std::array::from_fn(|index| best[index].min(round[index]));
    }
    let [read, grep, walk, glob, deep] = best;
    let times = |a: Duration, b: Duration| a.as_secs_f64() / b.as_secs_f64();
    println!("read all {read:?}, Grep {grep:?}: {:.2} times", times(grep, read));
    println!("walk {walk:?}, Glob {glob:?}: {:.2} times", times(glob, walk));
    println!("Glob in one of a hundred folders {deep:?}: {:.2} times", times(deep, walk));
    every_folder(&root, |folder| std::fs::remove_dir_all(folder).unwrap());

    // Healthy runs lie between 1.23 and 1.51 for Grep, and between 1.24 and 1.43 for Glob. Work for
    // each file shows here first: one path built anew for each made Glob a third slower and more.
    assert!(times(grep, read) < 1.8, "Grep {grep:?}, reading {read:?}");
    assert!(times(glob, walk) < 1.8, "Glob {glob:?}, walking {walk:?}");
    assert!(times(deep, walk) < 0.3, "Glob in one folder {deep:?}, walking all {walk:?}");
}

/// 1 GB from a command is read about as fast as a simple program could keep it, and never held.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a limit: run with --release"]
async fn a_gigabyte_of_output_costs_no_memory() {
    use std::io::{BufRead, BufReader, Write};
    const COMMAND: &str = "yes 'a line of forty bytes, more or less....' | head -c 1000000000";
    let bench = Bench::new();
    let start = Instant::now();
    let text = bench.ok("Bash", json!({"command": COMMAND})).await;
    let took = start.elapsed();
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let peak = status.lines().find(|line| line.starts_with("VmHWM")).unwrap();
    let peak: u64 = peak.split_whitespace().nth(1).unwrap().parse().unwrap();

    // Line by line as text into a file: the least that has to be done.
    let start = Instant::now();
    let mut command = std::process::Command::new("bash");
    let mut child = command.args(["-c", COMMAND]).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut from = BufReader::with_capacity(64 * 1024, child.stdout.take().unwrap());
    let mut to = std::io::BufWriter::new(std::fs::File::create(bench.root().join("plain")).unwrap());
    let mut line = Vec::new();
    while from.read_until(b'\n', &mut line).unwrap() > 0 {
        to.write_all(String::from_utf8_lossy(&line).into_owned().as_bytes()).unwrap();
        line.clear();
    }
    child.wait().unwrap();
    let plain = start.elapsed();

    let times = took.as_secs_f64() / plain.as_secs_f64();
    println!(
        "1 GB of output: {took:?}, {times:.2} times a plain copy ({plain:?}), {} MB at most",
        peak / 1024
    );
    assert!(text.len() < 31_000);
    assert!(peak < 200 * 1024, "{peak} KB");
    assert!(times < 3.0, "{took:?} against {plain:?}");
}
