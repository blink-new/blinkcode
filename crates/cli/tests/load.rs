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
    // The mode depends on the sandbox, which is tried out beside the rest and remembered.
    for args in [&["-p", "hi"][..], &["-p", "hi", "--permission-mode", "default"]] {
        let mut times = Vec::new();
        for _ in 0..21 {
            stage.model.push(Reply::text("Hi."));
            let start = Instant::now();
            let ended = stage.run(args).await;
            assert_eq!(ended.code, Some(0), "{}", ended.stderr);
            let asked =
                stage.model.requests().into_iter().rfind(|request| request.path.ends_with("completions"));
            times.push(asked.unwrap().at - start);
        }
        let middle = middle(times);
        println!("start to first request with {args:?}: {middle:?} in the middle");
        assert!(middle < Duration::from_millis(30), "{middle:?}");
    }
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

/// The whole program: settings, sign-in and the session file must not hold the first frame up.
#[test]
#[cfg(unix)]
#[ignore = "a limit: run with --release"]
fn the_first_frame_is_there_within_50_ms() {
    use blinkcode_testkit::{Answers, Terminal, TerminalOptions};
    let home = tempfile::tempdir().unwrap();
    // Somebody who is signed in, and no network, as on a train.
    let nowhere = "http://127.0.0.1:9";
    let environment: Vec<(String, String)> = [
        ("HOME", home.path().to_str().unwrap()),
        ("BLINK_API_KEY", support::KEY),
        ("BLINK_APIS_URL", nowhere),
        ("BLINK_APP_URL", nowhere),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .to_vec();
    for (what, answers) in
        [("with answers", Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")), ("without", Answers::none())]
    {
        let mut times: Vec<Duration> = (0..21)
            .map(|_| {
                let options = TerminalOptions {
                    program: env!("CARGO_BIN_EXE_blinkcode").into(),
                    args: Vec::new(),
                    cwd: home.path().into(),
                    env: environment.clone(),
                    rows: 40,
                    cols: 120,
                };
                let terminal = Terminal::start_with(options, answers.clone()).unwrap();
                terminal.wait_for("Ask for anything").unwrap()
            })
            .collect();
        times.sort();
        println!("start to first frame, {what}: {:?} in the middle, {:?} at most", times[10], times[20]);
        assert!(times[10] < Duration::from_millis(50), "{what}: {:?}", times[10]);
    }
}

/// The variable with which tests stand in for the company's folder must mean nothing in a program
/// people get: with it anybody could take the company's rules away.
#[tokio::test]
#[ignore = "about the optimised build: run with --release"]
async fn a_released_program_takes_the_companys_folder_from_nobody() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    let company = stage.home.path().join("company");
    std::fs::create_dir(&company).unwrap();
    std::fs::write(company.join("managed.json"), "broken").unwrap();
    let mut command = stage.command(&["-p", "hi"]);
    command.env("BLINKCODE_TEST_SYSTEM_FOLDER", &company);
    let ended = stage.end(command, None).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""), "the folder was read");
}

/// MODEL-041: a server says nothing for ten seconds in the middle of its answer. The limit is 1% of
/// a core.
#[tokio::test]
#[cfg(target_os = "linux")]
#[ignore = "a limit: run with --release"]
async fn waiting_for_a_silent_server_takes_no_processor() {
    let stage = Stage::new([Reply::text("one two three").hangs_after(1)]).await;
    let mut child = stage.command(&["-p", "go"]).spawn().unwrap();
    while stage.asked().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // What the start itself took is not what is measured.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let stat = format!("/proc/{}/stat", child.id().unwrap());
    let used = || {
        let stat = std::fs::read_to_string(&stat).unwrap();
        // Behind the name of the program, which can hold anything: user and system time are fields
        // 14 and 15 of all, in hundredths of a second.
        let rest = stat.rsplit_once(") ").unwrap().1;
        rest.split(' ').skip(11).take(2).map(|field| field.parse::<u64>().unwrap()).sum::<u64>()
    };
    let before = used();
    tokio::time::sleep(Duration::from_secs(10)).await;
    let hundredths = used() - before;
    println!("silent server: {hundredths} hundredths of a second in ten seconds");
    assert!(child.try_wait().unwrap().is_none(), "it still waits");
    child.kill().await.unwrap();
    assert!(hundredths <= 10, "{hundredths}");
}
