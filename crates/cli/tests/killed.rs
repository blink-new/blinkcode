//! A program that was killed right after a prompt: what was said is there, wherever somebody looks for it.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::{Reply, Terminal, look::has_begun};
use support::*;

/// A session that ended, and a newer one that was killed as soon as its first prompt was on its way.
async fn killed() -> Stage {
    let stage = Stage::new([Reply::text("Older answer."), Reply::text("Newer answer.")]).await;
    assert_eq!(stage.run(&["-p", "the older work"]).await.code, Some(0));
    let mut terminal = person::open(&stage, &[], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    person::say(&terminal, "the newer work");
    stage.until_asked(2).await;
    let id = terminal.process_id().unwrap().to_string();
    let mut kill = if cfg!(windows) {
        let mut kill = std::process::Command::new("taskkill");
        kill.args(["/F", "/PID"]);
        kill
    } else {
        let mut kill = std::process::Command::new("kill");
        kill.arg("-9");
        kill
    };
    assert!(kill.arg(&id).output().unwrap().status.success());
    terminal.wait_for_exit().unwrap();
    stage.model.push(Reply::text("Went on."));
    stage
}

/// What was said last goes on, and never the session before it, also in a script.
#[tokio::test(flavor = "multi_thread")]
async fn continue_goes_on_with_the_session_that_was_killed() {
    let stage = killed().await;
    let ended = stage.run(&["-p", "--continue", "go on"]).await;
    assert_eq!(ended.stdout, "Went on.\n", "{}", ended.stderr);
    let sent = stage.asked().last().unwrap().to_string();
    assert!(sent.contains("the newer work") && !sent.contains("the older work"), "{sent}");

    let stage = killed().await;
    let terminal = person::open(&stage, &["--continue"], &[]);
    let screen = terminal.wait_for("the newer work").unwrap();
    assert!(!screen.contains("the older work"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_and_searches_have_the_session_that_was_killed() {
    let has_both = |terminal: &Terminal| {
        let both = |screen: &str| screen.contains("the newer work") && screen.contains("the older work");
        terminal.wait_until("both sessions", both).unwrap();
    };
    let stage = killed().await;
    let terminal = person::open(&stage, &[], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.type_text("/resume ").unwrap();
    has_both(&terminal);

    let stage = killed().await;
    has_both(&person::open(&stage, &["--resume"], &[]));

    for args in [&["sessions", "list"][..], &["sessions", "list", "--all"], &["sessions", "list", "newer"]] {
        let ended = killed().await.run(args).await;
        assert!(ended.stdout.contains("the newer work"), "{args:?}: {}{}", ended.stdout, ended.stderr);
    }
}
