//! The limits of docs/performance.md, with generated load. Run in an optimised build:
//! `cargo nextest run -p blinkcode-store --cargo-profile limits --run-ignored only`

#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a panic is a failed test")]

mod common;

use std::{
    fs,
    time::{Duration, Instant},
};

use blinkcode_protocol::EventBody;
use blinkcode_store::{ChangeLimits, OnConflict, RewindScope};
use common::*;

/// The quickest of a few, which is the one other programs disturbed least.
fn best<T>(times: usize, mut run: impl FnMut() -> T) -> Duration {
    (0..times)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(run());
            start.elapsed()
        })
        .min()
        .unwrap()
}

#[track_caller]
fn within(what: &str, took: Duration, limit: Duration) {
    println!("{what}: {took:?} (limit {limit:?})");
    assert!(took <= limit, "{what} took {took:?}, the limit is {limit:?}");
}

/// STATE-023, STATE-078, STATE-178: 100,000 events and 1 GB of tool output.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn a_huge_session_opens_and_scrolls_at_once() {
    let place = Place::new();
    let session = place.start();
    let base = noise(1 << 20, 7);
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    let mut bytes = 0;
    for i in 0..25_000usize {
        let id = format!("call_{i}");
        let from = (i * 31) % (base.len() - 45_000);
        let output = format!("{i} {}", &base[from..from + 43_000]);
        bytes += output.len();
        let begin = Instant::now();
        add(
            &session,
            if i % 50 == 0 { user(&format!("prompt {i}")) } else { assistant(&format!("answer {i}")) },
        );
        add(&session, tool_started(&call(&id, "cargo test")));
        add(&session, tool_finished(&id, &output));
        add(&session, spent("m", 3, Some(0.001)));
        slowest = slowest.max(begin.elapsed());
    }
    assert!(bytes > 1 << 30, "{bytes}");
    println!("written in {:?}, slowest four events {slowest:?}", start.elapsed());
    let id = session.id().clone();
    let path = file_of(&place, &session);
    drop(session);
    let size = |ending: &str| fs::metadata(path.with_extension(ending)).unwrap().len() >> 20;
    println!("on disk: {} MB of lines, {} MB of long texts", size("jsonl"), size("big"));

    within("open", best(5, || place.store.read(&id).unwrap().len()), Duration::from_millis(200));
    let reader = place.store.read(&id).unwrap();
    assert_eq!(reader.len(), 100_001);
    let mut at = 0;
    let screen = best(200, || {
        at = (at + 48_611) % 99_900;
        reader.records(at..at + 60).unwrap()
    });
    within("a screen anywhere", screen, Duration::from_millis(8));
    let record = &reader.records(99_999..100_000).unwrap()[0];
    let Some(EventBody::ToolFinished { .. }) = record.known() else { panic!("{record:?}") };
    let slice = best(20, || reader.long_text(&record.long[0], 20_000..24_000).unwrap());
    within("a piece of a long output", slice, Duration::from_millis(8));
    within("everything to go on", best(3, || reader.replay(None).unwrap()), Duration::from_secs(1));
    within("resume", best(3, || place.store.resume(&id).unwrap()), Duration::from_millis(400));

    fs::remove_file(path.with_extension("idx")).unwrap();
    within(
        "open without its offsets",
        best(3, || place.store.read(&id).unwrap()),
        Duration::from_millis(400),
    );
}

/// STATE-023: one result of 1 GB.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn one_result_of_a_gigabyte_is_read_in_pieces() {
    let place = Place::new();
    let session = place.start();
    let piece = noise(1 << 20, 8);
    let huge: String = std::iter::repeat_n(piece.as_str(), 1024).collect();
    let start = Instant::now();
    add(&session, tool_finished("a", &huge));
    println!("written in {:?}", start.elapsed());
    let id = session.id().clone();
    drop(session);
    drop(huge);
    within("open", best(5, || place.store.read(&id).unwrap()), Duration::from_millis(20));
    let reader = place.store.read(&id).unwrap();
    let text = reader.records(1..2).unwrap()[0].long[0].clone();
    let middle = 700u64 << 20;
    assert_eq!(reader.long_text(&text, middle..middle + 100).unwrap(), piece[..100]);
    within(
        "a piece",
        best(20, || reader.long_text(&text, middle..middle + 9000).unwrap()),
        Duration::from_millis(8),
    );
}

/// The part of "our own code adds 5 ms to a model call" that is ours.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn an_event_is_saved_in_no_time() {
    let place = Place::new();
    let session = place.start();
    let mut times: Vec<_> = (0..5000)
        .map(|i| {
            let start = Instant::now();
            add(&session, assistant(&format!("answer {i} {}", "word ".repeat(100))));
            start.elapsed()
        })
        .collect();
    times.sort();
    within("the middle one", times[2500], Duration::from_micros(200));
    within("99 of 100", times[4950], Duration::from_millis(2));
}

/// 50,000 files in 1,000 folders, most of them small, as in a large repository.
fn many_files(root: &std::path::Path) -> usize {
    let text = noise(1 << 20, 9);
    let mut bytes = 0;
    for folder in 0..1000 {
        let dir = root.join(format!("part{}/pkg{folder}/src", folder % 20));
        fs::create_dir_all(&dir).unwrap();
        for i in 0..50 {
            let size = if i == 0 { 90_000 } else { 300 + (folder * 37 + i * 91) % 5000 };
            let from = (folder * 50 + i) * 17 % (text.len() - size);
            fs::write(dir.join(format!("f{i}.rs")), format!("{folder} {i} {}", &text[from..from + size]))
                .unwrap();
            bytes += size;
        }
    }
    bytes
}

/// STATE-078, STATE-179: undo of `rm -rf` of 50,000 files, and what it costs until then.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn a_project_of_50_000_files_is_covered_and_restored_quickly() {
    let place = Place::new();
    println!("{} MB in 50,000 files", many_files(&place.project) >> 20);
    let root = place.project.canonicalize().unwrap();
    let session = place.start();
    let journal = place.store.journal(&session, vec![root.clone()], ChangeLimits::default()).unwrap();
    // What was written a moment ago is read again. An old project is not that new.
    std::thread::sleep(Duration::from_millis(100));
    within(
        "save the project for the first time",
        best(1, || journal.prepare().unwrap()),
        Duration::from_secs(20),
    );
    println!("on disk for undo: {} MB", journal.disk_used().unwrap() >> 20);
    let look = || journal.watch_command("c", Duration::from_secs(9)).unwrap().finish().unwrap();
    within("before and after a command that changes nothing", best(5, look), Duration::from_millis(600));

    let prompt = add(&session, user("x"));
    let watch = journal.watch_command("c", Duration::from_secs(9)).unwrap();
    for part in fs::read_dir(&root).unwrap() {
        fs::remove_dir_all(part.unwrap().path()).unwrap();
    }
    let start = Instant::now();
    let changes = watch.finish().unwrap();
    println!("find out that all is gone: {:?}", start.elapsed());
    assert!(changes.files.len() > 50_000);
    let start = Instant::now();
    let plan = journal.plan_rewind(prompt, RewindScope::Both).unwrap();
    println!("plan: {:?}", start.elapsed());
    let mut took = Duration::MAX;
    let mut back = plan;
    for _ in 0..3 {
        // The round before is still being forced to the disk in the background.
        #[cfg(unix)]
        rustix::fs::sync();
        let start = Instant::now();
        let done = journal.rewind(&back, OnConflict::Stop).unwrap();
        took = took.min(start.elapsed());
        assert_eq!(done.restored.len(), changes.files.len());
        // Delete them all again, which is redo, and once more back.
        let again = journal.plan_rewind(done.event.unwrap(), RewindScope::Files).unwrap();
        let redone = journal.rewind(&again, OnConflict::Stop).unwrap();
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        back = journal.plan_rewind(redone.event.unwrap(), RewindScope::Files).unwrap();
    }
    journal.rewind(&back, OnConflict::Stop).unwrap();
    let clones = std::env::var_os("BLINKCODE_TEST_CLONES").is_some();
    within("restore 50,000 files", took, Duration::from_secs(if clones { 2 } else { 6 }));
    let last = root.join("part19/pkg999/src/f49.rs");
    assert!(fs::read_to_string(last).unwrap().starts_with("999 49 "));
}
