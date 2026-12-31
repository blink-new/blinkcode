//! Answers to permission questions that come late, twice, or for another question.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const ASKS: [&str; 8] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--attended",
    "--permission-mode",
    "default",
];

/// A command that has to ask, and that shows how often it ran.
fn note(file: &str) -> Reply {
    let input = json!({"command": format!("echo ran >> {file}"), "unconfined_reason": "I want to"});
    Reply::tool_calls(&[("0", "Bash", input)])
}

fn yes(question: &Value) -> String {
    json!({"type": "permission", "request_id": question["request_id"], "decision": {"decision": "allow"}})
        .to_string()
}

fn command_of(question: &Value) -> &str {
    question["call"]["arguments"].as_str().unwrap()
}

/// SAFE-081, SAFE-113, SAFE-082, SAFE-106: two questions are open at once. A yes counts for the one it
/// names, and only once. After an interrupt a yes that was on its way starts nothing.
#[tokio::test]
async fn a_yes_counts_once_and_only_for_the_question_it_names() {
    let stage = Stage::new([]).await;
    let task =
        |id: &'static str, prompt: &str| (id, "Task", json!({"description": "part", "prompt": prompt}));
    stage.model.push(Reply::tool_calls(&[task("1", "Dig."), task("2", "Plant.")]));
    stage.model.answer_to("Dig.", note("dug.txt"));
    stage.model.answer_to("Plant.", note("planted.txt"));
    // The one that gets its yes goes on until the interrupt.
    let long = Reply::text("Never whole.").with_pause(std::time::Duration::from_secs(600));
    stage.model.answer_to("exit code", long);
    let mut child = stage.command(&ASKS).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    let older = talk.until_anybody("permission_requested").await;
    let newer = talk.until_anybody("permission_requested").await;
    assert_ne!(older["request_id"], newer["request_id"]);
    assert_eq!(older["call"]["id"], newer["call"]["id"], "the calls themselves have the same id");
    talk.say(&yes(&older)).await;
    talk.say(&yes(&older)).await;
    let resolved = talk.until_anybody("permission_resolved").await;
    assert_eq!((&resolved["request_id"], &resolved["allowed"]), (&older["request_id"], &json!(true)));
    talk.until_anybody("tool_finished").await;

    talk.say(r#"{"type":"interrupt"}"#).await;
    let resolved = talk.until_anybody("permission_resolved").await;
    assert_eq!((&resolved["request_id"], &resolved["allowed"]), (&newer["request_id"], &json!(false)));
    talk.until("result").await;
    talk.say(&yes(&newer)).await;
    stage.model.push(Reply::text("Fine."));
    talk.say(&said("And now?")).await;
    talk.until("result").await;
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));

    let is_older = |file: &str| command_of(&older).contains(file);
    let (ran, stopped) =
        if is_older("dug.txt") { ("dug.txt", "planted.txt") } else { ("planted.txt", "dug.txt") };
    assert_eq!(stage.read(ran), "ran\n", "once, though the yes came twice");
    assert!(!stage.project.path().join(stopped).exists(), "nobody said yes to this one in time");
}

/// AGENT-253, STATE-188: with the question open the person goes to plan mode, which forbids the call.
/// The question goes away as refused, and a yes that was on its way opens nothing.
#[tokio::test]
async fn a_mode_that_forbids_a_call_ends_its_question() {
    let stage = Stage::new([note("made.txt"), Reply::text("Then I only plan.")]).await;
    let mut child = stage.command(&ASKS).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    let question = talk.until("permission_requested").await;
    talk.say(r#"{"type":"set_permission_mode","mode":"plan"}"#).await;
    talk.say(&yes(&question)).await;
    let resolved = talk.until("permission_resolved").await;
    assert_eq!((&resolved["request_id"], &resolved["allowed"]), (&question["request_id"], &json!(false)));
    assert_eq!(talk.until("result").await["result"], "Then I only plan.");
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
    assert!(!stage.project.path().join("made.txt").exists());
    let told = last_text(&stage.asked()[1]);
    assert!(told.contains("Not allowed, so it was not run."), "{told}");
}
