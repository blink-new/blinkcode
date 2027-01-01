//! A session goes on in another process, in the middle of its work.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::sync::Arc;

use blinkcode_engine::{HandedOver, Resume, Session};
use blinkcode_protocol::{Command, Event, EventBody, Message, TurnOutcome};
use support::*;
use tokio::sync::Notify;

/// What the other process gets through a pipe, and what stands in the session file.
async fn take_over(stage: &mut Stage, handed: HandedOver, turn: u64) -> Session {
    let line = serde_json::to_string(&handed).unwrap();
    stage.handed = Some(serde_json::from_str(&line).unwrap());
    let messages: Vec<Message> = stage
        .disk
        .events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::MessageAdded { message } => Some(message.clone()),
            _ => None,
        })
        .collect();
    stage.resume = Some(Resume { messages, turn, ..Resume::default() });
    stage.start()
}

async fn rest_of(session: &Session) -> Vec<Event> {
    let mut events = Vec::new();
    while let Some(event) = session.next_event().await {
        events.push(event);
    }
    events
}

/// The call that runs comes to its end, and the other process begins with the next request. The
/// receipt at the end is for all of it: what changed, what proved it, and what it cost.
#[tokio::test]
async fn a_turn_goes_on_in_another_process_with_its_next_step() {
    let gate = Arc::new(Notify::new());
    let shell = FakeTool::shell(&[("cargo test", "test result: ok. 3 passed; 0 failed", 0)]);
    let mut stage = Stage::new([
        call(&[("e", "Edit", "{}")]),
        call(&[("b", "Bash", r#"{"command":"cargo test"}"#)]),
        say("Done. All tests pass."),
    ])
    .with(FakeTool::echo("Edit").writes())
    .with(shell.waits_for(&gate));
    let first = stage.start();
    first.send(prompt_of("go")).await;
    let is_test =
        |body: &EventBody| matches!(body, EventBody::ToolStarted { call, .. } if call.name == "Bash");
    wait_for(&first, "the tests", is_test).await;
    first.send(prompt_of("and tell me")).await;
    let (handed, ()) = tokio::join!(first.hand_over(), async {
        tokio::task::yield_now().await;
        gate.notify_one();
    });
    let handed = handed.unwrap();
    assert!(handed.is_at_work && !handed.has_goal);
    assert_eq!(handed.prompts.len(), 1, "typed, and not read yet");
    let rest = rest_of(&first).await;
    let is_end =
        |body: &EventBody| matches!(body, EventBody::TurnFinished { .. } | EventBody::TurnReceipt { .. });
    assert_eq!(count(&rest, is_end), 0, "it hasn't ended: {rest:?}");
    assert_eq!(stage.requests().len(), 2);

    let second = take_over(&mut stage, handed, 1).await;
    let events = until_turn_ends(&second).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let asked = stage.requests();
    assert_eq!(asked.len(), 3);
    assert_eq!(asked[2].messages[..3], asked[1].messages[..3], "the same conversation, so the cache holds");
    assert!(asked[2].messages.last().unwrap().plain_text().contains("and tell me"));
    assert_eq!((stage.tools[0].count(), stage.tools[1].count()), (1, 1), "nothing ran twice");
    let receipt = events.iter().find_map(|event| match &event.body {
        EventBody::TurnReceipt { receipt, .. } => Some(receipt.clone()),
        _ => None,
    });
    let receipt = receipt.unwrap();
    assert_eq!((receipt.checks[0].command.as_str(), &receipt.unproved), ("cargo test", &Vec::new()));
    assert!((receipt.cost.unwrap().usd - 0.03).abs() < 1e-9, "all three calls: {receipt:?}");
}

/// A loop ends with its session, but this one goes on. So does its count of what it cost.
#[tokio::test]
async fn a_loop_goes_along() {
    let mut stage = Stage::new([say("It is red."), say("Hello.")]);
    let first = stage.start();
    first.send(Command::Loop { words: "10m check the build".into() }).await;
    until_turn_ends(&first).await;
    first.idle().await;
    let handed = first.hand_over().await.unwrap();
    assert!(!handed.is_at_work);
    let rest = rest_of(&first).await;
    assert_eq!(count(&rest, |body| matches!(body, EventBody::Unscheduled { .. })), 0, "{rest:?}");

    let second = take_over(&mut stage, handed, 1).await;
    second.send(Command::Schedule { words: String::new() }).await;
    let list = wait_for(&second, "the list", |body| matches!(body, EventBody::Schedules { .. })).await;
    let EventBody::Schedules { list } = list.body else { panic!("{list:?}") };
    assert_eq!((list.len(), list[0].prompt.as_str(), list[0].rounds), (1, "check the build", 1));
    assert!((list[0].spent_usd - 0.01).abs() < 1e-9, "{list:?}");
}

/// With nothing at work the other process waits for the person, as this one did.
#[tokio::test]
async fn a_session_at_rest_rests_there_too() {
    let mut stage = Stage::new([say("Hello."), say("Still here.")]);
    let first = stage.start();
    first.send(prompt_of("hi")).await;
    until_turn_ends(&first).await;
    let handed = first.hand_over().await.unwrap();
    assert!(!handed.is_at_work && handed.prompts.is_empty());
    assert!(first.hand_over().await.is_none(), "it is gone");
    let second = take_over(&mut stage, handed, 1).await;
    second.idle().await;
    assert_eq!(stage.requests().len(), 1);
    second.send(prompt_of("and now?")).await;
    assert_eq!(outcome(&until_turn_ends(&second).await), TurnOutcome::Done);
}
