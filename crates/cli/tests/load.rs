//! Limits of `docs/performance.md` that belong to the program itself.
#![allow(clippy::unwrap_used)]

mod support;

use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

/// The limit is 10 ms. The middle one of many starts counts, because a busy machine delays some.
#[test]
#[ignore = "a limit: run with --release"]
fn version_answers_within_10_ms() {
    let mut times: Vec<Duration> = (0..101)
        .map(|_| {
            let start = Instant::now();
            let mut program = Command::new(env!("CARGO_BIN_EXE_blinkcode"));
            assert!(program.arg("--version").stdout(Stdio::null()).status().unwrap().success());
            start.elapsed()
        })
        .collect();
    times.sort();
    println!("--version: {:?} in the middle, {:?} at most", times[50], times[100]);
    assert!(times[50] < Duration::from_millis(10), "{:?}", times[50]);
}

fn middle(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// A repository with some files, as people have them.
fn repository(stage: &Stage) {
    let make = "git init -q -b main . && for i in $(seq 1 500); do echo $i > file$i; done";
    let made = Command::new("sh").args(["-c", make]).current_dir(stage.project.path()).status().unwrap();
    assert!(made.success());
    stage.write("AGENTS.md", &"Use four spaces.\n".repeat(200));
}

/// From the start of the program until the model has the first request.
#[tokio::test]
#[ignore = "a limit: run with --release"]
async fn the_first_request_leaves_within_30_ms() {
    let stage = Stage::new([]).await;
    repository(&stage);
    let mut times = Vec::new();
    for _ in 0..21 {
        stage.model.push(Reply::text("Hi."));
        let start = Instant::now();
        let ended = stage.run(&["-p", "hi"]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let asked = stage.model.requests().into_iter().rfind(|request| request.path.ends_with("completions"));
        times.push(asked.unwrap().at - start);
    }
    let middle = middle(times);
    println!("start to first request: {middle:?} in the middle");
    assert!(middle < Duration::from_millis(30), "{middle:?}");
}

/// From one request to the next, with a file read or changed in between.
#[tokio::test]
#[ignore = "a limit: run with --release"]
async fn a_tool_call_takes_10_ms() {
    let stage = Stage::new([]).await;
    repository(&stage);
    let path = stage.write("big.txt", &"some text of a normal length\n".repeat(2_000));
    for n in 0..60 {
        let call = match n % 3 {
            0 => ("Read", json!({"file_path": path, "limit": 100})),
            1 => {
                let (old, new) = if n % 2 == 0 { ("some", "same") } else { ("same", "some") };
                let old = if n == 1 { "some" } else { old };
                (
                    "Edit",
                    json!({"file_path": path, "old_string": old, "new_string": new, "replace_all": true}),
                )
            }
            _ => (
                "Write",
                json!({"file_path": stage.project.path().join(format!("new{n}")), "content": "x\n"}),
            ),
        };
        stage.model.push(Reply::tool_calls(&[(&format!("c{n}"), call.0, call.1)]));
    }
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked: Vec<Instant> = stage
        .model
        .requests()
        .iter()
        .filter(|request| request.path.ends_with("completions"))
        .map(|request| request.at)
        .collect();
    assert_eq!(asked.len(), 61);
    let middle = middle(asked.windows(2).map(|pair| pair[1] - pair[0]).collect());
    println!("one call to the next request: {middle:?} in the middle");
    assert!(middle < Duration::from_millis(10), "{middle:?}");
}
