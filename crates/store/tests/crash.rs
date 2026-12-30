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

use blinkcode_store::{SessionId, Store};
use common::*;

const DATA: &str = "BLINKCODE_TEST_CRASH_DATA";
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

fn kill_and_check(rounds: u64, seed: u64) {
    let place = Place::new();
    let session = place.start();
    let id: SessionId = session.id().clone();
    drop(session);
    let mut last = 1;
    let mut half_lines = 0;
    for round in 0..rounds {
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
