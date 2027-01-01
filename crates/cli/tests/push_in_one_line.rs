//! A `git push` beside other commands in one line, with full access, and in a script of which nobody knows that it pushes.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::process::Stdio;

use serde_json::{Value, json};
use support::{calls::*, *};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Came {
    Ran,
    Asked,
    Refused,
}
use Came::{Asked, Ran, Refused};

/// What came of each line in one session, with the reason of a question. Each question gets a no.
async fn try_all(stage: &Stage, env: &[(&str, &str)], lines: &[&str]) -> Vec<(Came, String)> {
    let calls: Vec<(&str, Value)> = lines.iter().map(|line| ("Bash", json!({"command": line}))).collect();
    plan(stage, &calls);
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--attended"];
    let args = [&args[..], &["--permission-mode", "bypassPermissions"]].concat();
    let mut command = stage.command(&args);
    let mut child = command.envs(env.iter().copied()).stdin(Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&json!({"type": "user", "message": {"content": "go"}}).to_string()).await;
    let mut asked: Vec<(String, String)> = Vec::new();
    loop {
        let event = talk.either(&["permission_requested", "turn_finished"]).await;
        if event["type"] == "turn_finished" {
            break;
        }
        let line = event["access"]["command"].as_str().unwrap().to_owned();
        asked.push((line, event["reason"].as_str().unwrap().to_owned()));
        let no = json!({"decision": "deny"});
        let answer = json!({"type": "permission", "request_id": event["request_id"], "decision": no});
        talk.say(&answer.to_string()).await;
    }
    let results = results(stage);
    assert_eq!(results.len(), lines.len(), "{results:#?}");
    let came = lines.iter().zip(results).map(|(line, result)| {
        if let Some((_, reason)) = asked.iter().find(|(known, _)| known == line) {
            return (Asked, reason.clone());
        }
        (if result.starts_with("Not allowed") { Refused } else { Ran }, result)
    });
    came.collect()
}

/// Full access: a push beside other commands in one line, to a folder outside the project and over the network.
#[tokio::test(flavor = "multi_thread")]
async fn a_push_gets_out_whatever_stands_before_it() {
    let stage = Stage::apart().await;
    let far = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ =
                stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    });
    let make = format!(
        "git init -q --bare {0}/r.git && git init -q -b main . && git config user.name a && git config user.email a@b.c && \
         printf '#!/bin/sh\necho checked\n' > check.sh && chmod +x check.sh && git add check.sh && git commit -qm one && \
         git remote add origin {0}/r.git && git remote add net http://127.0.0.1:{port}/r.git",
        far.path().display()
    );
    assert!(
        std::process::Command::new("sh")
            .args(["-c", &make])
            .current_dir(stage.project.path())
            .status()
            .unwrap()
            .success()
    );
    let before = [
        "",
        "git status -sb && ",
        "./check.sh && ",
        "./check.sh; ",
        "npm test; ",
        "date +%N > b.txt && git add b.txt && git commit -qm two && ",
        "./check.sh; s=$?; if [ \"$s\" -ne 0 ]; then exit \"$s\"; fi; ",
    ];
    let mut lines = Vec::new();
    for (at, first) in before.iter().enumerate() {
        lines.push(format!("{first}git push origin HEAD:refs/heads/b{at}"));
        lines.push(format!("{first}git push net HEAD:refs/heads/b{at}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    // Out of the sandbox the folder gets a new branch, and the server answers that it has no such repository.
    let held: Vec<String> = lines
        .iter()
        .zip(try_all(&stage, &[], &lines).await)
        .filter(|(_, (came, result))| {
            *came != Ran || !(result.contains("[new branch]") || result.contains("not found"))
        })
        .map(|(line, (came, result))| {
            format!(
                "{came:?}: {line}\n    {}",
                result
                    .lines()
                    .filter(|l| l.contains("fatal") || l.contains("unpack failed"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        })
        .collect();
    assert!(
        held.is_empty(),
        "{} of {} pushes stayed in the sandbox:\n{}",
        held.len(),
        lines.len(),
        held.join("\n")
    );
}

/// Nobody knows what a script does, so it runs in the sandbox. When that is why it failed, the model reads so, and how the
/// same command works.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_that_pushes_names_the_sandbox() {
    let stage = Stage::apart().await;
    let far = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
    let far = far.path().canonicalize().unwrap();
    let make = format!(
        "git init -q --bare {0}/r.git && git init -q -b main . && git config user.name a && git config user.email a@b.c && \
         echo one > a.txt && git add a.txt && git commit -qm one && git remote add origin {0}/r.git && \
         git remote add net http://192.0.2.1/r.git",
        far.display()
    );
    let made =
        std::process::Command::new("sh").args(["-c", &make]).current_dir(stage.project.path()).status();
    assert!(made.unwrap().success());
    for remote in ["origin", "net"] {
        stage.write(
            &format!("{remote}.sh"),
            &format!("echo deploying\ngit push {remote} HEAD:refs/heads/new\n"),
        );
    }
    stage.write(
        "fails.sh",
        "echo 'Could not resolve host: github.com is only a text'; echo 2 tests failed; exit 1\n",
    );
    let lines = ["sh origin.sh", "sh net.sh", "sh origin.sh 2>&1 | tail -4", "sh fails.sh"];
    for mode in ["default", "bypass"] {
        let calls: Vec<_> = lines.iter().map(|line| ("Bash", json!({"command": line}))).collect();
        plan(&stage, &calls);
        stage.end(stage.command(&["-p", "go", "--permission-mode", mode]), None).await;
        let got = results(&stage);
        let place = format!("because of the sandbox, where a command can't write to {}/r.git", far.display());
        assert!(got[0].contains(&format!("[This failed {place}")), "{mode}: {}", got[0]);
        assert!(
            got[1].contains("[This failed because of the sandbox, which has no network."),
            "{mode}: {}",
            got[1]
        );
        assert!(got[2].contains(&format!("[A part of this failed {place}")), "{mode}: {}", got[2]);
        for told in &got[..3] {
            assert!(told.contains("call it again with unconfined_reason"), "{mode}: {told}");
        }
        // macOS counts nothing, so there the words have to do.
        assert!(!cfg!(target_os = "linux") || !got[3].contains("sandbox"), "{mode}: {}", got[3]);
    }
}
