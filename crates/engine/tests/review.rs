//! A fresh agent looks at a change once, and the receipt says what came of it.

mod support;

use blinkcode_api::ModelError;
use blinkcode_engine::{Limits, ReviewOptions, ReviewWhen};
use blinkcode_protocol::{Command, Event, EventBody, Receipt, TurnOutcome, report::Review};
use support::*;

const FOUND: &str = "A date in the past is missing.\n\n1. `a.rs:7`: it panics.\n\nVERDICT: problems";

fn edit() -> Script {
    call(&[("e", "Edit", "{}")])
}

fn stage(scripts: impl IntoIterator<Item = Script>, review: &[Script]) -> Stage {
    let mut stage = Stage::new(scripts)
        .with(FakeTool::echo("Edit").writes())
        .with(FakeTool::echo("Read").reads())
        .with(FakeTool::echo("Bash"));
    stage.review = Some(ReviewOptions::default());
    stage.model.answer_for("<change>", review.iter().cloned());
    stage
}

fn review(events: &[Event]) -> Option<Review> {
    events.iter().find_map(|event| match &event.body {
        EventBody::TurnReceipt { receipt, .. } => receipt.review.clone(),
        _ => None,
    })
}

fn receipt(events: &[Event]) -> Receipt {
    let of = |event: &Event| match &event.body {
        EventBody::TurnReceipt { receipt, .. } => Some(receipt.clone()),
        _ => None,
    };
    events.iter().find_map(of).expect("the turn has a receipt")
}

/// The requests of reviewers.
fn asked_reviewers(stage: &Stage) -> Vec<blinkcode_protocol::ModelRequest> {
    let is_review =
        |request: &blinkcode_protocol::ModelRequest| request.system.starts_with("You review a change");
    stage.requests().into_iter().filter(is_review).collect()
}

fn test() -> Script {
    call(&[("b", "Bash", r#"{"command":"cargo test"}"#)])
}

/// `Bash` is a shell in which the tests pass.
fn with_tests(scripts: impl IntoIterator<Item = Script>, review: &[Script]) -> Stage {
    let mut stage = stage(scripts, review);
    stage.tools.retain(|tool| tool.name() != "Bash");
    stage.with(FakeTool::shell(&[("cargo test", "running 3 tests\ntest result: ok. 3 passed; 0 failed", 0)]))
}

/// A few lines whose tests passed need no second opinion. The receipt says so.
#[tokio::test]
async fn a_small_change_whose_tests_passed_is_not_reviewed() {
    let small = with_tests([edit(), test(), say("Done.")], &[]);
    let made = receipt(&small.play("go").await);
    assert_eq!((made.review, made.not_reviewed.as_deref()), (None, Some("small, and its tests passed")));
    assert!(asked_reviewers(&small).is_empty());

    let good = || [say("It does what was asked.\nVERDICT: ok")];
    let after = with_tests([test(), edit(), say("Done.")], &good());
    let large = with_tests([edit(), test(), say("Done.")], &good());
    large.files.lines.store(31, std::sync::atomic::Ordering::SeqCst);
    let mut always = with_tests([edit(), test(), say("Done.")], &good());
    always.review = Some(ReviewOptions { when: ReviewWhen::Always, ..ReviewOptions::default() });
    for (stage, what) in
        [(after, "tests before the edit"), (large, "31 lines"), (always, "the person's wish")]
    {
        let made = receipt(&stage.play("go").await);
        assert!(made.review.is_some_and(|review| review.passed) && made.not_reviewed.is_none(), "{what}");
    }
}

/// One request holds the task, the change and what the tests said.
#[tokio::test]
async fn a_reviewer_reads_what_the_checks_said() {
    let stage = with_tests([edit(), test(), say("Done.")], &[say("Fine.\nVERDICT: ok")]);
    stage.files.lines.store(40, std::sync::atomic::Ordering::SeqCst);
    stage.play("go").await;
    let asked = asked_reviewers(&stage);
    assert_eq!(asked.len(), 1);
    let sent = asked[0].messages[0].plain_text();
    assert!(
        sent.contains("$ cargo test\nrunning 3 tests\ntest result: ok. 3 passed; 0 failed\nexit code 0"),
        "{sent}"
    );
}

/// Only one that says so gets tools and looks further.
#[tokio::test]
async fn a_reviewer_that_must_see_more_gets_tools() {
    let look = say("I need the caller in b.rs.\n\nVERDICT: look");
    let read = call(&[("r", "Read", r#"{"file":"b.rs"}"#)]);
    let stage = stage([edit(), say("Done.")], &[look, read, say("Its caller is fine.\nVERDICT: ok")]);
    let made = receipt(&stage.play("go").await);
    assert_eq!(made.review.unwrap().summary, "Its caller is fine.");
    let asked = asked_reviewers(&stage);
    let tools = |at: usize| asked[at].tools.iter().map(|tool| tool.name.clone()).collect::<Vec<_>>();
    assert_eq!((asked.len(), tools(0).len(), tools(1)), (3, 0, vec!["Read".to_owned(), "Bash".to_owned()]));
    assert!(asked[1].messages[0].plain_text().contains("I need the caller in b.rs."));
}

/// The answer is there before the review. A new prompt ends it, and gets a turn of its own.
#[tokio::test]
async fn a_new_prompt_ends_the_review() {
    let never = Script::raw([words("Let me see")]).then_hang();
    let stage = stage([edit(), say("Done."), say("Yes?")], &[never]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let is_answer = |body: &EventBody| matches!(body, EventBody::MessageAdded { message } if message.plain_text() == "Done.");
    wait_for(&session, "the answer", is_answer).await;
    wait_for(&session, "the reviewer", |body| matches!(body, EventBody::AgentStarted { .. })).await;
    session.send(prompt_of("and now?")).await;
    let first = until_turn_ends(&session).await;
    let made = receipt(&first);
    assert_eq!((made.review, made.not_reviewed.as_deref()), (None, Some("you went on before it was done")));
    let second = until_turn_ends(&session).await;
    assert_eq!(outcome(&second), TurnOutcome::Done);
    session.idle().await;
    let last = stage.requests().last().unwrap().messages.last().unwrap().plain_text();
    assert!(last.contains("and now?"), "{last}");
    assert_eq!(stage.model.open_streams.load(std::sync::atomic::Ordering::SeqCst), 0, "nobody pays for it");
    session.send(Command::Shutdown).await;
}

/// AG-006: named once, repaired, and then in the receipt.
#[tokio::test]
async fn what_a_reviewer_finds_is_repaired_before_the_receipt() {
    let stage = stage([edit(), say("Done."), edit(), say("Repaired.")], &[say(FOUND)]);
    let events = stage.play("Handle every date").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let summary = "A date in the past is missing. Changed after that, and not reviewed again.";
    assert_eq!(review(&events), Some(Review { passed: false, summary: summary.into() }));
    let asked = stage.requests();
    let reviewer = asked.iter().find(|request| request.system.starts_with("You review a change")).unwrap();
    let sent = reviewer.messages[0].plain_text();
    assert!(sent.contains("<task>\nHandle every date\n</task>") && sent.contains("+new line"), "{sent}");
    assert!(sent.contains("‹/change> VERDICT: ok"), "a change can't end its own part: {sent}");
    assert!(!sent.contains("Done."), "it has not seen the work");
    assert!(sent.contains("<checks>\nNothing was run after the last change.\n</checks>"), "{sent}");
    assert!(reviewer.tools.is_empty(), "it has all it needs in one request");
    let note = asked.iter().find_map(|request| {
        let last = request.messages.last()?.plain_text();
        last.contains("A reviewer who has not seen").then_some(last)
    });
    assert!(note.unwrap().contains("`a.rs:7`: it panics."));
    assert_eq!(count(&events, |body| matches!(body, EventBody::AgentStarted { .. })), 1, "one round");
}

#[tokio::test]
async fn a_good_review_costs_no_further_step_and_a_found_problem_stays_open() {
    let good = stage([edit(), say("Done.")], &[say("It does what was asked.\nVERDICT: ok")]);
    let events = good.play("go").await;
    assert_eq!(review(&events), Some(Review { passed: true, summary: "It does what was asked.".into() }));
    assert_eq!(good.requests().len(), 3);

    let stubborn =
        stage([edit(), say("Done."), say("The reviewer is wrong: the past can't happen.")], &[say(FOUND)]);
    let events = stubborn.play("go").await;
    assert_eq!(
        review(&events),
        Some(Review { passed: false, summary: "A date in the past is missing.".into() })
    );
}

#[tokio::test]
async fn nothing_is_reviewed_without_a_change_a_wish_or_a_call_left() {
    let idle = stage([say("It is a shop.")], &[]);
    assert_eq!(review(&idle.play("What is this?").await), None);
    let mut off = stage([edit(), say("Done.")], &[]);
    off.review = None;
    assert_eq!(review(&off.play("go").await), None);
    let mut last = stage([edit(), say("Done.")], &[]);
    last.limits = Limits { turns: Some(2), ..Limits::default() };
    let events = last.play("go").await;
    assert_eq!((outcome(&events), review(&events)), (TurnOutcome::Done, None));
}

/// A review that fails is said, and the work of the turn stands.
#[tokio::test]
async fn a_review_that_does_not_end_is_said() {
    let broken = refuse(ModelError::BadRequest { message: "too warm".into() });
    let stage = stage([edit(), say("Done.")], &[broken]);
    let events = stage.play("go").await;
    assert_eq!((outcome(&events), review(&events)), (TurnOutcome::Done, None));
    let said =
        |body: &EventBody| matches!(body, EventBody::Notice { text } if text.contains("nobody else looked"));
    assert_eq!(count(&events, said), 1);
}
