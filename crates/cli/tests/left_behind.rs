//! A program that somebody else started holds the output of one of ours, and the person doesn't notice.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::os::unix::fs::PermissionsExt as _;

use blinkcode_testkit::Reply;
use support::{person::*, *};

/// On a Mac a server that started at the same moment took the pipe of a Git along. Git had ended long ago, and the
/// first prompt stood still for ever. Here each Git leaves somebody behind who has all that it had.
#[tokio::test(flavor = "multi_thread")]
async fn a_git_whose_pipe_somebody_holds_keeps_no_prompt_waiting() {
    let stage = Stage::new([Reply::text("Here I am.")]).await;
    let mut git = std::process::Command::new("git");
    git.args(["init", "-q"]).current_dir(stage.project.path());
    assert!(git.status().unwrap().success());
    let folder = tempfile::tempdir().unwrap();
    let (own, left) = (folder.path().join("git"), folder.path().join("left"));
    let path = std::env::var("PATH").unwrap();
    let script =
        format!("#!/bin/sh\nsleep 300 &\necho $! >> '{}'\nPATH='{path}' exec git \"$@\"\n", left.display());
    std::fs::write(&own, script).unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();

    let path = format!("{}:{path}", folder.path().display());
    let terminal = open(&stage, ASKS, &[("PATH", &path)]);
    say(&terminal, "hello");
    let answered = terminal.wait_for("Here I am.").map(drop);
    let left = std::fs::read_to_string(&left).unwrap();
    for one in left.lines() {
        std::process::Command::new("kill").arg(one).status().unwrap();
    }
    assert!(!left.is_empty(), "no Git was started, so this shows nothing");
    answered.unwrap();
    assert!(
        stage.asked()[0].to_string().contains("Git: branch"),
        "what Git said is there: {}",
        stage.asked()[0]
    );
    assert_eq!(leave(terminal), 0);
}
