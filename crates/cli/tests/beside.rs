//! The real program, its real sandbox and a yes to everything: what the sandbox closes for a command stays closed when
//! another command of the line works only outside.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::process::Stdio;

use serde_json::json;
use support::{calls::*, *};

const WORDS: &str = "the words of the key";

/// What this line shows after a yes to every question, and what was asked.
async fn after_a_yes(line: &str, more: &[&str]) -> (String, Vec<String>) {
    let stage = Stage::apart().await;
    let key = stage.home.path().join(".ssh/id_rsa");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    std::fs::write(&key, WORDS).unwrap();
    plan(&stage, &[("Bash", json!({"command": line.replace("KEY", key.to_str().unwrap())}))]);
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--attended"];
    let args = [&args, &["--permission-mode", "default"][..], more].concat();
    let mut child = stage.command(&args).stdin(Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&json!({"type": "user", "message": {"content": "go"}}).to_string()).await;
    let mut asked = Vec::new();
    loop {
        let event = talk.either(&["permission_requested", "turn_finished"]).await;
        if event["type"] == "turn_finished" {
            return (results(&stage).concat(), asked);
        }
        asked.push(event["reason"].as_str().unwrap().to_owned());
        let yes = json!({"decision": "allow"});
        let answer = json!({"type": "permission", "request_id": event["request_id"], "decision": yes});
        talk.say(&answer.to_string()).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_to_a_line_opens_no_closed_place_that_its_code_names() {
    let code = "python3 -c 'print(open(\"KEY\").read())'";
    let (got, asked) = after_a_yes(code, &[]).await;
    assert!(asked.len() == 1 && asked[0].contains("keeps that closed, also after a yes"), "{asked:?}");
    assert!(!got.contains(WORDS) && got.contains("Error"), "the code ran, and found it closed: {got}");
    for line in [
        format!("{code} ; ps aux | head -2"),
        format!("ps aux | head -2 ; {code}"),
        "python3 -c 'import os; print(open(os.path.expanduser(\"~/.ssh/id_rsa\")).read())' ; ps aux | head -2".into(),
    ] {
        let (got, asked) = after_a_yes(&line, &[]).await;
        assert!(!got.contains(WORDS), "{line}\n{asked:?}\n{got}");
        assert!(got.contains("Run them one by one"), "{line}\n{asked:?}\n{got}");
    }
    // A command that only wants a host stays in the sandbox, and so does the code: it runs, and finds the place closed.
    let (got, asked) = after_a_yes(&format!("{code}; git ls-remote https://example.invalid/x"), &[]).await;
    assert!(asked.len() == 1 && asked[0].contains("keeps that closed, also after a yes"), "{asked:?}");
    assert!(!got.contains(WORDS) && got.contains("Error"), "{got}");
}

/// A rule lets `ps` out of the sandbox, and nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn a_rule_for_one_command_shows_no_key_to_the_one_beside_it() {
    let rule = ["--allowedTools", "Bash(ps:*)"];
    let (got, asked) = after_a_yes("ps aux | head -2", &rule).await;
    assert!(asked.is_empty() && got.contains("PID"), "{asked:?}\n{got}");
    let (got, asked) = after_a_yes("cat $(echo KEY)", &rule).await;
    assert!(asked.is_empty() && !got.contains(WORDS), "{asked:?}\n{got}");
    let (got, asked) = after_a_yes("cat $(echo KEY); ps aux | head -2", &rule).await;
    assert!(asked.len() == 1 && asked[0].contains("can be a file with keys or logins"), "{asked:?}\n{got}");
}
