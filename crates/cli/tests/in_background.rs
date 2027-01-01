//! What goes on in the background, seen and stopped by a person: the real program in a terminal.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{Key, Reply, look::is_idle};
use serde_json::json;
use support::{person::*, *};

/// F-0631: a server that the agent has started is listed with what it printed last. It can be looked at, and when
/// it was stopped it is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_listed_and_gone_after_it_was_stopped() {
    let stage = Stage::new([]).await;
    let serve = "n=0; while :; do n=$((n+1)); echo $n > count; echo request $n; sleep 0.1; done";
    let call = json!({"command": serve, "description": "serve", "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", call)]));
    stage.model.push(Reply::text("It runs."));
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/tasks");
    terminal.wait_for("Nothing runs in the background").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "start the server");
    terminal.wait_for("It runs.").unwrap();
    terminal.wait_for("1 command").unwrap();

    say(&terminal, "/tasks");
    terminal.wait_for("1 command in the background").unwrap();
    terminal.wait_for("request ").unwrap();
    terminal.press(Key::Enter).unwrap();
    let grows = |screen: &str| screen.matches("request ").count() > 10 && screen.contains("x stop    c copy");
    terminal.wait_until("what it prints", grows).unwrap();
    terminal.type_text("x").unwrap();
    terminal.wait_for("stopped after").unwrap();
    let count = stage.read("count");
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(stage.read("count"), count, "nothing of it goes on");
    // Back to the list, where it says how it ended.
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Nothing runs in the background").unwrap();
    let screen = terminal.screen();
    assert!(
        screen.contains("Ended") && screen.contains("stopped") && !screen.contains("1 command"),
        "{screen}"
    );
}

/// How a command ended is its exit code, whatever words stand in it or in what it printed.
#[tokio::test(flavor = "multi_thread")]
async fn the_code_says_how_a_command_ended() {
    let stage = Stage::new([]).await;
    let fails = "echo 'one\ntwo ended with exit code 0 '; until [ -e go ]; do sleep 0.05; done; exit 3";
    let call = json!({"command": fails, "description": "check", "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", call)]));
    stage.model.push(Reply::text("It runs."));
    stage.model.push(Reply::text("I saw it."));
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "check it");
    terminal.wait_for("It runs.").unwrap();
    stage.write("go", "");
    terminal.wait_for("exit 3").unwrap();
    terminal.wait_for("I saw it.").unwrap();
    say(&terminal, "/tasks");
    terminal.wait_for("Ended").unwrap();
    assert!(terminal.screen().contains("✗"), "{}", terminal.screen());
}
