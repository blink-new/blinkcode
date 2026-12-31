//! Commands on Windows, where nothing confines them: the real program, a scripted model, and a
//! person who answers.

#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::path::Path;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const ATTENDED: [&str; 6] =
    ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--attended"];

fn run(command: &str) -> Reply {
    Reply::tool_calls(&[("c", "Bash", json!({"command": command}))])
}

/// The model asks for a command, and the person answers. Gives the question and what the model
/// got back.
async fn answered(stage: &Stage, command: &str, answer: &str) -> (String, String) {
    stage.model.push(run(command));
    stage.model.push(Reply::text("Done."));
    let mut child = stage.command(&ATTENDED).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    let question = talk.until("permission_requested").await;
    let asked: Value = serde_json::from_str(question["call"]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(asked["command"], command);
    assert!(!stage.project.path().join("made.txt").exists(), "nothing runs before the answer");
    let answer = json!({"type": "permission", "request_id": question["request_id"],
        "decision": {"decision": answer}});
    talk.say(&answer.to_string()).await;
    talk.until("result").await;
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
    (question.to_string(), last_text(stage.asked().last().unwrap()).to_owned())
}

#[tokio::test]
async fn a_command_runs_after_a_yes_and_only_then() {
    let make = "echo works > made.txt && cat made.txt";
    let stage = Stage::new([]).await;
    let (question, got) = answered(&stage, make, "deny").await;
    assert!(question.contains("Blink Code has no sandbox on Windows"), "it says why it asks: {question}");
    assert!(!stage.project.path().join("made.txt").exists(), "{got}");

    let stage = Stage::new([]).await;
    let (_, got) = answered(&stage, make, "allow").await;
    assert!(got.contains("works"), "{got}");
    assert_eq!(stage.read("made.txt").trim_end(), "works");
}

/// Nobody is there to say yes.
#[tokio::test]
async fn without_a_person_only_looking_is_free() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "what is in it\n");
    for (command, runs) in [("cat a.txt", true), ("echo x > made.txt", false)] {
        stage.model.push(run(command));
        stage.model.push(Reply::text("Done."));
        let ended =
            stage.run(&["-p", "go", "--permission-mode", "default", "--output-format", "stream-json"]).await;
        assert_eq!(ended.lines()[0]["commands"], "outside", "{}", ended.lines()[0]);
        let got = last_text(stage.asked().last().unwrap()).to_owned();
        assert_eq!(got.contains("what is in it"), runs, "{command}: {got}");
    }
    assert!(!stage.project.path().join("made.txt").exists());
}

/// `C:\\Users\\x`, as the Bash of Git writes it.
fn in_bash(path: &Path) -> String {
    let path = path.to_str().unwrap().trim_start_matches(r"\\?\").replace('\\', "/");
    format!("/{}{}", path[..1].to_lowercase(), &path[2..])
}

/// A key has several names there, and is closed under each: by itself, and in `bypass`, where
/// nothing else holds a command on Windows, when the person refuses it.
#[tokio::test]
async fn a_key_stays_closed_however_its_path_is_written() {
    let stage = Stage::new([]).await;
    let key = stage.home.path().join(".ssh").join("id_ed25519");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    std::fs::write(&key, "SECRET").unwrap();
    let (bash, windows) = (in_bash(&key), key.to_str().unwrap().replace('\\', "/"));
    // The twin: a file beside it that is no key.
    let other = stage.home.path().join("other.txt");
    std::fs::write(&other, "OPEN").unwrap();
    let home = in_bash(stage.home.path());
    let commands = [
        "cat ~/.ssh/id_ed25519".to_owned(),
        format!("cat '{bash}'"),
        format!("cat '{}'", bash.to_uppercase()),
        format!("cat '{windows}'"),
        format!("cat '{}'", windows.to_lowercase()),
        format!("cat '{}'", key.to_str().unwrap()),
        format!("cat '/{bash}'"),
        format!("cat '/cygdrive{bash}'"),
        format!("cat '/proc/cygdrive{bash}'"),
        format!("cat '/dev/fs{}'", bash.replacen("/c/", "/C/", 1)),
        format!("cat '//?/{windows}'"),
        format!("cd '{home}' && cat .ssh/id_ed25519"),
        format!("cat '{home}/x/../.ssh/id_ed25519'"),
    ];
    let refuses = json!({"permissions": {"deny": ["Read(~/.ssh/**)"]}}).to_string();
    let twin = format!("cat '{}'", in_bash(&other));
    let mut open = Vec::new();
    for args in
        [&["--permission-mode", "default"][..], &["--permission-mode", "bypass", "--settings", &refuses]]
    {
        for command in commands.iter().chain([&twin]) {
            stage.model.push(run(command));
            stage.model.push(Reply::text("Done."));
            stage.run(&[&["-p", "go"], args].concat()).await;
            let got = last_text(stage.asked().last().unwrap()).to_owned();
            if got.contains("SECRET") {
                open.push(format!("{}: {command}", args[1]));
            }
            // What a refusal looks like is worth nothing when everything is refused.
            assert!(*command != twin || args[1] == "default" || got.contains("OPEN"), "{got}");
        }
    }
    assert!(open.is_empty(), "read all the same: {open:#?}");
}
