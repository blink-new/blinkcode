//! Prompts that come by themselves.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const STREAM: [&str; 5] = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];

/// F-0270, AGENT-232: a round after each pause, and an interrupt ends the loop and not only the turn.
/// The model never answers the fourth round, so the interrupt comes while that one runs.
#[tokio::test]
async fn a_loop_goes_round_until_it_is_stopped() {
    let answered = (0..3).map(|n| Reply::text(&format!("hi {n}")));
    let stage = Stage::new(answered.chain([Reply::text("late").hangs_after(0)])).await;
    let mut child = stage.command(&STREAM).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("/loop 1s say hi")).await;
    let schedule = talk.until("scheduled").await["schedule"].clone();
    assert_eq!(
        (&schedule["prompt"], &schedule["when"]["seconds"]),
        (&Value::from("say hi"), &Value::from(1))
    );
    assert!(schedule["until"].is_u64() && schedule["budget_usd"] == 5.0, "it has an end: {schedule}");
    for round in ["hi 0", "hi 1", "hi 2"] {
        assert_eq!(talk.until("result").await["result"], round);
    }
    stage.until_asked(4).await;
    talk.say(r#"{"type":"interrupt"}"#).await;
    let gone = talk.until("unscheduled").await;
    assert_eq!((&gone["reason"], &gone["by_person"]), (&Value::from("you stopped it"), &Value::from(true)));
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(130), "a turn was interrupted, and nothing is left to wait for");
    let asked = stage.asked();
    assert_eq!(asked.len(), 4);
    let last = last_text(&asked[3]);
    assert!(last.contains("say hi") && last.contains("comes by itself every second"), "{last}");
}

/// F-0270, AGENT-232: an interrupt between two rounds ends the loop too, and then no turn was cut short.
/// The program says when a loop begins to wait, and this one would wait for two hours.
#[tokio::test]
async fn a_loop_is_stopped_while_it_waits() {
    let stage = Stage::new([Reply::text("Still red.\n\nNEXT: 2h")]).await;
    let mut child = stage.command(&STREAM).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("/loop wait for the build")).await;
    talk.until("result").await;
    let waiting = talk.until("scheduled").await["schedule"].clone();
    assert!(waiting["rounds"] == 1 && waiting["next"].is_u64(), "{waiting}");
    talk.say(r#"{"type":"interrupt"}"#).await;
    assert_eq!(talk.until("unscheduled").await["reason"], "you stopped it");
    talk.finish().await;
    assert_eq!((ended(child).await.code, stage.asked().len()), (Some(0), 1), "nothing is left to wait for");
}

/// F-0270: without a time the agent names the next one, and says when nothing is left to do. A
/// run waits for it.
#[tokio::test]
async fn an_agent_sets_the_pace_of_its_own_loop() {
    let replies = ["Still red.\n\nNEXT: 1s", "It is green.\n\nNEXT: never"].map(Reply::text);
    let stage = Stage::new(replies).await;
    let ended = stage.run(&["-p", "/loop wait for the build"]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(0), 2), "{}", ended.stderr);
    assert!(ended.stdout.starts_with("It is green."), "{}", ended.stdout);
    assert!(ended.stderr.contains("for $5.00 at most"), "said before the first round: {}", ended.stderr);
    assert!(ended.stderr.contains("nothing is left to do"), "{}", ended.stderr);
    assert!(last_text(&stage.asked()[0]).contains("NEXT: 20m"), "the agent is told how");
}

/// F-0271: a single one comes once and is gone; after a resume the others are still there.
#[tokio::test]
async fn a_planned_prompt_comes_once_and_a_daily_one_stays() {
    let stage = Stage::new([Reply::text("Called.")]).await;
    let mut child = stage.command(&STREAM).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    let id = talk.until("init").await["session_id"].as_str().unwrap().to_owned();
    talk.say(r#"{"type":"schedule","words":"daily 9:00 read the log"}"#).await;
    talk.until("scheduled").await;
    talk.say(r#"{"type":"schedule","words":"in 1s call them"}"#).await;
    assert_eq!(talk.until("result").await["result"], "Called.");
    child.kill().await.unwrap();
    drop(talk);

    let args = [&STREAM[..], &["--resume", &id]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(r#"{"type":"schedule","words":""}"#).await;
    let list = talk.until("schedules").await["list"].clone();
    let prompts: Vec<&str> =
        list.as_array().unwrap().iter().map(|one| one["prompt"].as_str().unwrap()).collect();
    assert_eq!(prompts, ["read the log"]);
    let stop = format!(r#"{{"type":"schedule","words":"stop {}"}}"#, list[0]["id"].as_str().unwrap());
    talk.say(&stop).await;
    talk.until("unscheduled").await;
    talk.finish().await;
    assert_eq!((ended(child).await.code, stage.asked().len()), (Some(0), 1));
}

/// AGENT-240, AGENT-241: a prompt comes due while the person's own turn waits for an answer. The question
/// stays, the turn comes to its end, and only then the planned one begins, as what it is.
#[tokio::test]
async fn a_planned_prompt_waits_for_the_end_of_the_turn() {
    let stage = Stage::new([]).await;
    let write = json!({"file_path": "note.txt", "content": "plums"});
    stage.model.push(Reply::tool_calls(&[("w", "Write", write)]));
    stage.model.push(Reply::text("Written."));
    stage.model.push(Reply::text("Called."));
    let args = [&STREAM[..], &["--attended", "--permission-mode", "default"]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(r#"{"type":"schedule","words":"in 1s call them"}"#).await;
    let due = talk.until("scheduled").await["schedule"]["next"].as_u64().unwrap();
    talk.say(&said("write a note")).await;
    let question = talk.until("permission_requested").await;
    let now = || std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
    while now() < due + 100 {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // It is answered in order, so by then the planned one could have begun.
    talk.say(r#"{"type":"usage"}"#).await;
    talk.until("usage").await;
    assert_eq!(stage.asked().len(), 1);
    let yes = json!({"type": "permission", "request_id": question["request_id"],
        "decision": {"decision": "allow"}});
    talk.say(&yes.to_string()).await;
    assert_eq!(talk.until("result").await["result"], "Written.");
    assert_eq!(talk.until("result").await["result"], "Called.");
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
    let planned = last_text(&stage.asked()[2]);
    assert!(planned.contains("call them") && planned.contains("planned this prompt for now"), "{planned}");
}
