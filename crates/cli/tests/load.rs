//! Limits of `docs/performance.md` that belong to the program itself.
#![allow(clippy::unwrap_used)]

use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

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

/// The whole program: settings, sign-in and the session file must not hold the first frame up.
#[test]
#[cfg(unix)]
#[ignore = "a limit: run with --release"]
fn the_first_frame_is_there_within_50_ms() {
    use blinkcode_testkit::{Answers, Terminal, TerminalOptions};
    let home = tempfile::tempdir().unwrap();
    for (what, answers) in
        [("with answers", Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")), ("without", Answers::none())]
    {
        let mut times: Vec<Duration> = (0..21)
            .map(|_| {
                let options = TerminalOptions {
                    program: env!("CARGO_BIN_EXE_blinkcode").into(),
                    args: Vec::new(),
                    cwd: home.path().into(),
                    env: vec![("HOME".into(), home.path().display().to_string())],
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
