//! A text that the model writes for a page of the screen, beside the conversation.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::sync::Arc;

use blinkcode_api::ModelError;
use blinkcode_engine::Session;
use blinkcode_protocol::{Command, EventBody, Message, TurnOutcome};
use support::*;
use tokio::sync::Notify;

async fn ask(session: &Session, question: &str) {
    assert!(session.send(Command::Draft { question: question.into() }).await);
}

async fn drafted(session: &Session) -> (String, String, bool) {
    let event = wait_for(session, "a draft", |body| matches!(body, EventBody::Drafted { .. })).await;
    let EventBody::Drafted { question, answer, is_error } = event.body else { unreachable!() };
    (question, answer, is_error)
}

/// Waits until so many requests have gone out.
async fn until_asked(stage: &Stage, times: usize) {
    let all = async {
        while stage.requests().len() < times {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(HANGS, all).await.expect("the request goes out");
}

/// Before the first prompt, with the question alone. It costs what it costs, and the conversation knows nothing of it.
#[tokio::test]
async fn a_draft_is_one_question_and_no_part_of_the_conversation() {
    let mut stage = Stage::new([say("one")]).with(FakeTool::echo("Read").reads());
    stage.opening = Some("<environment>\nDate: x\n</environment>".into());
    when(&stage, "Write an agent", [say("name: lint")]);
    let session = stage.start();
    ask(&session, "Write an agent").await;
    assert_eq!(drafted(&session).await, ("Write an agent".into(), "name: lint".into(), false));
    let request = stage.requests()[0].clone();
    assert_eq!((request.system.as_str(), request.tools.len()), ("", 0));
    assert_eq!(request.messages, [Arc::new(Message::user("Write an agent"))]);
    assert_eq!((request.conversation, session.spent().calls), (None, 1));

    session.send(prompt_of("go")).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    let saved = format!("{:?}{:?}", stage.requests()[1], stage.disk.events.lock().unwrap());
    assert!(!saved.contains("Write an agent") && !saved.contains("name: lint"), "{saved}");
}

/// A turn that runs goes on, and doesn't hold it up.
#[tokio::test]
async fn a_draft_comes_beside_a_running_turn() {
    let gate = Arc::new(Notify::new());
    let stage =
        Stage::new([call(&[("b", "Bash", "{}")]), say("done")]).with(FakeTool::echo("Bash").waits_for(&gate));
    when(&stage, "Write an agent", [say("name: lint")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    wait_for(&session, "the command", |body| matches!(body, EventBody::ToolStarted { .. })).await;
    ask(&session, "Write an agent").await;
    assert_eq!(drafted(&session).await.1, "name: lint");
    gate.notify_one();
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
}

/// A new one, an empty one and an interrupt end it, and then nothing is said. What came of it is paid for.
#[tokio::test]
async fn nobody_waits_for_a_draft_that_was_ended() {
    let stage = Stage::new([say("pushed")]);
    let slow = || say("name: sl").without_end().then_hang();
    when(&stage, "first", [slow()]);
    when(&stage, "second", [slow()]);
    when(&stage, "third", [slow()]);
    when(&stage, "last", [say("name: last")]);
    let session = stage.start();
    // Its first round is over, and the next one is an hour away.
    session.send(Command::Loop { words: "1h push the work".into() }).await;
    until_turn_ends(&session).await;
    for (at, question) in ["first", "second", "third"].into_iter().enumerate() {
        ask(&session, question).await;
        until_asked(&stage, at + 2).await;
        match question {
            "second" => ask(&session, " ").await,
            "third" => assert!(session.send(Command::Interrupt).await),
            _ => {}
        }
    }
    ask(&session, "last").await;
    let mut events = Vec::new();
    while !events.iter().any(|body| matches!(body, EventBody::Drafted { .. })) {
        events.push(session.next_event().await.unwrap().body);
    }
    assert!(
        matches!(events.last(), Some(EventBody::Drafted { question, .. }) if question == "last"),
        "{events:?}"
    );
    let ended = |body: &EventBody| matches!(body, EventBody::Unscheduled { .. });
    assert!(!events.iter().any(ended), "the interrupt ends the draft, and not the loop: {events:?}");
}

/// Why there is none is an answer too.
#[tokio::test]
async fn a_draft_that_fails_says_why() {
    let stage = Stage::new([]);
    when(&stage, "Write an agent", [refuse(ModelError::BadRequest { message: "no such model".into() })]);
    let session = stage.start();
    ask(&session, "Write an agent").await;
    let (_, answer, is_error) = drafted(&session).await;
    assert!(
        is_error && answer.starts_with("There is no answer: ") && answer.contains("no such model"),
        "{answer}"
    );
}
