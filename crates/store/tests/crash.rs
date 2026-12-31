//! Kill the writer at random moments, thousands of times. Whatever it said was saved is
//! there, in order, and the session goes on.

#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a panic is a failed test")]

mod common;

use std::{
    env,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    time::Duration,
};

use blinkcode_api::{FileChange, FileJournal};
use blinkcode_store::{ChangeLimits, SessionId, Store};
use common::*;

const DATA: &str = "BLINKCODE_TEST_CRASH_DATA";
const ROOT: &str = "BLINKCODE_TEST_CRASH_ROOT";
const ID: &str = "BLINKCODE_TEST_CRASH_ID";

/// The program that gets killed. It does nothing in a normal run.
#[test]
fn child_that_writes_until_it_is_killed() {
    let (Ok(data), Ok(id)) = (env::var(DATA), env::var(ID)) else { return };
    let session = Store::open(data).unwrap().resume(&id.parse().unwrap()).unwrap();
    let mut out = std::io::stdout().lock();
    for i in 0..u64::MAX {
        // Short ones, and long ones that go into the file beside the session.
        let text = if i % 5 == 4 { noise(20_000, i) } else { format!("message {i}") };
        let seq = add(&session, user(&text));
        writeln!(out, "saved {seq}").unwrap();
        out.flush().unwrap();
    }
}

/// Starting a program is slow on Windows, and what is tested here is the same code.
const FEWER: u64 = if cfg!(windows) { 10 } else { 1 };
const FILES: [&str; 3] = ["a.txt", "b.txt", "sub/c.txt"];

/// The same for files: writes one number into three files, as one change, again and again.
#[test]
fn child_that_edits_until_it_is_killed() {
    let (Ok(data), Ok(id), Ok(root)) = (env::var(DATA), env::var(ID), env::var(ROOT)) else { return };
    let store = Store::open(data).unwrap();
    let session = store.resume(&id.parse().unwrap()).unwrap();
    let journal = store.journal(&session, vec![root.clone().into()], ChangeLimits::default()).unwrap();
    let mut out = std::io::stdout().lock();
    for i in 0..u64::MAX {
        let changes = FILES.map(|file| {
            let path = std::path::Path::new(&root).join(file);
            let _ = std::fs::File::open(&path).map(|file| journal.read(&path, &file));
            FileChange {
                path,
                content: (i % 7 != 6).then(|| format!("{} {i}", std::process::id()).into_bytes()),
            }
        });
        journal.apply("c", changes.into()).unwrap();
        writeln!(out, "saved {i}").unwrap();
        out.flush().unwrap();
    }
}

/// STATE-011, STATE-059: three files changed as one are the same three after any crash.
#[test]
fn a_change_of_three_files_survives_300_kills_whole() {
    let place = Place::new();
    let session = place.start();
    let id: SessionId = session.id().clone();
    drop(session);
    for round in 0..300 / FEWER {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "child_that_edits_until_it_is_killed", "--nocapture"])
            .env(DATA, place.store.data())
            .env(ID, id.as_str())
            .env(ROOT, &place.project)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.by_ref().map(Result::unwrap).any(|l| l.contains("saved")), "round {round}");
        std::thread::sleep(Duration::from_micros(round * 7919 % 6000));
        child.kill().unwrap();
        child.wait().unwrap();
        let session = place.store.resume(&id).unwrap();
        place.store.journal(&session, vec![place.project.clone()], ChangeLimits::default()).unwrap();
        let now = FILES.map(|file| std::fs::read_to_string(place.project.join(file)).ok());
        assert!(now.iter().all(|one| *one == now[0]), "round {round}: {now:?}");
        let names = std::fs::read_dir(&place.project).unwrap().flatten().map(|e| e.file_name());
        let left: Vec<_> = names.filter(|n| n.to_string_lossy().contains("tmp")).collect();
        assert!(left.is_empty(), "round {round}: {left:?}");
    }
}

fn kill_and_check(rounds: u64, seed: u64) {
    let place = Place::new();
    let session = place.start();
    let id: SessionId = session.id().clone();
    drop(session);
    let mut last = 1;
    let mut half_lines = 0;
    for round in 0..rounds / FEWER {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "child_that_writes_until_it_is_killed", "--nocapture"])
            .env(DATA, place.store.data())
            .env(ID, id.as_str())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        // Let it begin, then stop it somewhere in the middle of its work.
        let first = lines.by_ref().map(Result::unwrap).find(|l| l.contains("saved")).unwrap();
        let mut saved: u64 = first.rsplit(' ').next().unwrap().parse().unwrap();
        assert!(saved > last, "round {round}: {saved} after {last}");
        let wait = (round * 7919 + seed * 104_729) % 1500;
        std::thread::sleep(Duration::from_micros(wait));
        child.kill().unwrap();
        for line in lines.map_while(Result::ok) {
            if let Some(seq) = line.strip_prefix("saved ").and_then(|n| n.parse().ok()) {
                saved = seq;
            }
        }
        child.wait().unwrap();

        let reader = place.store.read(&id).unwrap();
        last = reader.last_seq();
        assert!(last >= saved, "round {round}: {saved} was saved, the file ends at {last}");
        assert_eq!(reader.len() as u64, last, "round {round}: every number is there once");
        assert!(reader.recovery().missing.is_empty(), "round {round}");
        assert!(reader.recovery().broken.iter().all(|line| line.half_written), "round {round}");
        half_lines = reader.recovery().broken.len();
        for record in reader.records(reader.len().saturating_sub(8)..reader.len()).unwrap() {
            assert!(record.known().is_some());
            reader.whole(&record).unwrap();
        }
    }
    println!("{rounds} rounds, {last} events, {half_lines} half lines");
}

/// STATE-001, STATE-008, STATE-151, STATE-152, STATE-153. Four at a time, 2,000 in all.
#[test]
fn killed_500_times_a() {
    kill_and_check(500, 1);
}
#[test]
fn killed_500_times_b() {
    kill_and_check(500, 2);
}
#[test]
fn killed_500_times_c() {
    kill_and_check(500, 3);
}
#[test]
fn killed_500_times_d() {
    kill_and_check(500, 4);
}
