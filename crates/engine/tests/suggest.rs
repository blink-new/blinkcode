//! The next prompt, guessed after an answer: who is asked, what they get to read, what it costs, and when nothing comes.
#![allow(clippy::unwrap_used, reason = "a test that can't go on should fail")]

mod support;

use std::time::Duration;

use blinkcode_engine::Limits;
use blinkcode_protocol::{Command, Effort, EventBody, FinishReason, Purpose, TurnOutcome, Usage};
use support::*;

/// Begins what the small model reads.
const READS: &str = "Their prompts, oldest first:";

/// The small model answers with these, one after the other.
fn guesses(stage: &Stage, scripts: impl IntoIterator<Item = Script>) {
    when(stage, READS, scripts);
}

async fn answered(stage: &Stage, prompt: &str) -> blinkcode_engine::Session {
    let session = stage.start();
    session.send(prompt_of(prompt)).await;
    until_turn_ends(&session).await;
    session
}

fn is_paid(body: &EventBody) -> bool {
    matches!(body, EventBody::UsageUpdated { purpose: Some(Purpose::Suggestion), model, .. } if model == SMALL)
}

fn is_guess(body: &EventBody) -> bool {
    matches!(body, EventBody::Suggested { .. })
}

/// F-0212: a few words of the conversation, one rule and nothing else. What comes of it is no part of anything.
#[tokio::test]
async fn a_small_model_guesses_from_a_few_words() {
    let stage = Stage::new([say("Fixed. It is not committed yet."), say("Done.")]);
    guesses(&stage, [say("commit it").costs(0.002)]);
    let session = answered(&stage, "fix the typo").await;
    session.send(Command::SuggestNext).await;
    let guess = wait_for(&session, "a guess", is_guess).await;
    assert!(matches!(guess.body, EventBody::Suggested { text } if text == "commit it"));
    let request = requests_with(&stage, READS).remove(0);
    assert_eq!((request.model.as_str(), request.effort), (SMALL, Some(Effort::Off)));
    assert_eq!((request.max_output_tokens, request.conversation), (Some(80), None));
    assert!(request.tools.is_empty() && request.messages.len() == 1 && request.system.contains("NONE"));
    assert_eq!(
        request.messages[0].plain_text(),
        format!(
            "{READS}\n- fix the typo\n\nThe end of the agent's last answer:\nFixed. It is not committed yet."
        )
    );
    // One for each answer.
    session.send(Command::SuggestNext).await;
    session.send(prompt_of("thanks")).await;
    until_turn_ends(&session).await;
    assert_eq!(requests_with(&stage, READS).len(), 1);
    let last = stage.requests().pop().unwrap();
    assert!(!last.messages.iter().any(|message| message.plain_text().contains("commit it")));
    let saved = stage.disk.events.lock().unwrap();
    assert!(
        !saved.iter().any(|event| is_guess(&event.body)) && saved.iter().any(|event| is_paid(&event.body))
    );
}

/// Silence is right most of the time. It costs the same, and that is counted.
#[tokio::test]
async fn what_is_no_prompt_is_not_shown() {
    for script in [
        say("NONE"),
        say("Thanks!"),
        say("/clear"),
        say("fix it"),
        Script::new([words("and then look at all the")], FinishReason::Length),
        call(&[("c1", "Bash", "{}")]),
        refuse(busy("too many people")),
    ] {
        let stage = Stage::new([say("Fixed."), say("Yes.")]);
        guesses(&stage, [script]);
        let session = answered(&stage, "Fix it!").await;
        session.send(Command::SuggestNext).await;
        while requests_with(&stage, READS).is_empty() {
            tokio::task::yield_now().await;
        }
        session.send(prompt_of("go on")).await;
        let events = until_turn_ends(&session).await;
        assert!(!events.iter().any(|event| is_guess(&event.body)), "{events:#?}");
        // Once, whatever came of it, and nobody hears of an error.
        assert_eq!(requests_with(&stage, READS).len(), 1);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event.body, EventBody::Error { .. } | EventBody::Notice { .. }))
        );
    }
}

/// Only after an answer to a person, for a person, and with money that the work itself doesn't need.
#[tokio::test]
async fn most_turns_lead_to_no_guess() {
    let usual = || Stage::new([say("Fixed."), say("Yes.")]);
    let nobody = Stage { attended: false, ..usual() };
    let broken = Stage::new([
        refuse(blinkcode_api::ModelError::Refused { message: "no".into(), about_content: false }),
        say("Yes."),
    ]);
    let empty = Stage { limits: Limits { usd: Some(0.0103), ..Limits::default() }, ..usual() };
    for (stage, why) in [(nobody, "nobody"), (broken, "broken"), (empty, "empty")] {
        guesses(&stage, [say("commit it")]);
        let session = stage.start();
        // Nothing was said yet.
        session.send(Command::SuggestNext).await;
        session.send(prompt_of("fix it")).await;
        until_turn_ends(&session).await;
        session.send(Command::SuggestNext).await;
        session.idle().await;
        assert!(requests_with(&stage, READS).is_empty(), "{why}");
    }
}

/// Whoever writes on waits for no guess, and the cost of it is never in that of their turn.
#[tokio::test]
async fn a_prompt_ends_it() {
    let stage = Stage::new([say("Fixed."), say("Yes.").costs(0.01)]);
    let slow =
        Script::raw([words("com")]).with_usage(Usage { input: 100, output: 1, ..Usage::default() }, None);
    guesses(&stage, [slow.then_hang()]);
    let session = answered(&stage, "fix it").await;
    session.send(Command::SuggestNext).await;
    while requests_with(&stage, READS).is_empty() {
        tokio::task::yield_now().await;
    }
    session.send(prompt_of("and the docs")).await;
    let events = until_turn_ends(&session).await;
    let at = |fits: fn(&EventBody) -> bool| events.iter().position(|event| fits(&event.body));
    let begins = at(|body| matches!(body, EventBody::TurnStarted { .. })).unwrap();
    assert!(at(is_paid).unwrap() < begins && at(is_guess).is_none(), "{events:#?}");
    let receipt = events.iter().find_map(|event| match &event.body {
        EventBody::TurnReceipt { receipt, .. } => receipt.cost,
        _ => None,
    });
    assert!((receipt.unwrap().usd - 0.01).abs() < 1e-9, "{receipt:?}");
    assert_eq!(outcome(&events), TurnOutcome::Done);
}

/// Somebody writes, or it takes too long: nothing comes any more, and what was used is counted.
#[tokio::test(start_paused = true)]
async fn a_late_guess_is_none() {
    for is_dropped in [true, false] {
        let stage = Stage::new([say("Fixed.")]);
        guesses(&stage, [Script::raw([words("commit it")]).then_hang()]);
        let session = answered(&stage, "fix it").await;
        let began = tokio::time::Instant::now();
        session.send(Command::SuggestNext).await;
        while requests_with(&stage, READS).is_empty() {
            tokio::task::yield_now().await;
        }
        if is_dropped {
            session.send(Command::DropSuggestion).await;
        }
        wait_for(&session, "its cost", is_paid).await;
        let took = began.elapsed();
        assert!(
            if is_dropped { took < Duration::from_secs(1) } else { took >= Duration::from_secs(4) },
            "{took:?}"
        );
        session.idle().await;
        while let Some(event) = session.try_next_event() {
            assert!(!is_guess(&event.body));
        }
    }
}
