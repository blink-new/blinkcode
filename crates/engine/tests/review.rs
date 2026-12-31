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

/// A mistake in three lines passes the tests too, so small changes are reviewed as well, unless
/// the person says otherwise. Then the receipt says that nobody looked.
#[tokio::test]
async fn a_small_change_is_reviewed_unless_the_person_wants_only_large_ones() {
    let good = || [say("It does what was asked.\nVERDICT: ok")];
    let small = with_tests([edit(), test(), say("Done.")], &good());
    let made = receipt(&small.play("go").await);
    assert!(made.review.is_some_and(|review| review.passed) && made.not_reviewed.is_none());

    let only_large = |scripts: [Script; 3], review: &[Script]| {
        let mut stage = with_tests(scripts, review);
        stage.review = Some(ReviewOptions { when: ReviewWhen::Large, ..ReviewOptions::default() });
        stage
    };
    let small = only_large([edit(), test(), say("Done.")], &[]);
    let made = receipt(&small.play("go").await);
    assert_eq!((made.review, made.not_reviewed.as_deref()), (None, Some("small, and its tests passed")));
    assert!(asked_reviewers(&small).is_empty());
    let unproved = only_large([test(), edit(), say("Done.")], &good());
    let large = only_large([edit(), test(), say("Done.")], &good());
    large.files.lines.store(31, std::sync::atomic::Ordering::SeqCst);
    for (stage, what) in [(unproved, "tests before the edit"), (large, "31 lines")] {
        let made = receipt(&stage.play("go").await);
        assert!(made.review.is_some_and(|review| review.passed) && made.not_reviewed.is_none(), "{what}");
    }
}

/// It hears that the last step is the last. An answer there counts, and none is no review.
#[tokio::test]
async fn a_review_ends_after_ten_steps() {
    let look = || call(&[("r", "Read", r#"{"file":"b.rs"}"#)]);
    let looks = |count: usize| (0..count).map(|_| look()).collect::<Vec<_>>();
    let endless = stage([edit(), say("Done.")], &looks(10));
    let events = endless.play("go").await;
    let made = receipt(&events);
    assert_eq!((made.review, made.not_reviewed.as_deref()), (None, Some("Nothing found in 10 steps")));
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let asked = asked_reviewers(&endless);
    assert_eq!(asked.len(), 10);
    let hears =
        |at: usize| format!("{:?}", asked[at].messages.last().unwrap()).contains("This is your last step");
    assert_eq!((hears(8), hears(9)), (false, true));

    let just = stage([edit(), say("Done.")], &[looks(9), vec![say("It is fine.\nVERDICT: ok")]].concat());
    let made = receipt(&just.play("go").await);
    assert!(made.review.is_some_and(|review| review.passed) && made.not_reviewed.is_none());
}

/// The folder of a reviewer can't be written, so a test that writes a file fails there. That says
/// nothing against the work. A run that passes speaks for it.
#[tokio::test]
async fn a_test_that_fails_only_for_the_reviewer_is_no_proof() {
    let run = |id: &str, command: &str| call(&[(id, "Bash", &format!("{{\"command\":\"{command}\"}}"))]);
    let good = "test result: ok. 3 passed; 0 failed";
    for (code, output, checks) in [(101, "test result: FAILED. 2 passed; 1 failed", 1), (0, good, 2)] {
        let review = [run("r", "cargo test -p shop"), say("It is right.\nVERDICT: ok")];
        let mut stage = stage([edit(), run("b", "cargo test"), say("All tests pass.")], &review);
        stage.tools.retain(|tool| tool.name() != "Bash");
        let lines = vec![("cargo test", good, 0), ("cargo test -p shop", output, code)];
        let stage = stage.with(FakeTool::shell(lines.leak()));
        let made = receipt(&stage.play("go").await);
        assert_eq!((made.checks.len(), &made.unproved), (checks, &Vec::new()), "exit code {code}: {made:?}");
        assert!(made.review.unwrap().passed);
    }
}

/// For measuring: the one who did the work gets all of it once more, and what the checks said.
#[tokio::test]
async fn the_agent_can_look_at_its_own_change_again() {
    let mut stage = with_tests([edit(), test(), say("Done."), edit(), say("Done, with old dates.")], &[]);
    stage.review = Some(ReviewOptions { by_itself: true, ..ReviewOptions::default() });
    let made = receipt(&stage.play("go").await);
    assert_eq!(made.not_reviewed.as_deref(), Some("The agent looked at its own change again"));
    assert!(made.review.is_none() && asked_reviewers(&stage).is_empty());
    let asked = stage.requests();
    assert_eq!(asked.len(), 5, "once, also after another edit");
    let sent = asked[3].messages.last().unwrap().plain_text();
    let said = "$ cargo test\nrunning 3 tests\ntest result: ok. 3 passed; 0 failed\nexit code 0";
    assert!(sent.contains("+new line") && sent.contains(said), "{sent}");
    assert!(sent.contains("‹/change> VERDICT: ok"), "a change can't end its own part: {sent}");
    assert_eq!(asked[3].messages[..3], asked[2].messages[..3], "all of it is in the cache already");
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
    let mut first = until_turn_ends(&session).await;
    let made = receipt(&first);
    assert_eq!((made.review, made.not_reviewed.as_deref()), (None, Some("you went on before it was done")));
    let second = until_turn_ends(&session).await;
    assert_eq!(outcome(&second), TurnOutcome::Done);
    session.idle().await;
    first.extend(second);
    let is_end = |body: &EventBody| matches!(body, EventBody::AgentFinished { ok: false, .. });
    if count(&first, is_end) == 0 {
        wait_for(&session, "the end of the reviewer", is_end).await;
    }
    let last = stage.requests().last().unwrap().messages.last().unwrap().plain_text();
    assert!(last.contains("and now?"), "{last}");
    assert_eq!(stage.model.open_streams.load(std::sync::atomic::Ordering::SeqCst), 0, "nobody pays for it");
    session.send(Command::Shutdown).await;
}

/// Esc ends the reviewer with the turn. When the turn has ended, nobody is at work any more.
#[tokio::test]
async fn the_reviewer_ends_before_the_turn_that_is_stopped() {
    let never = Script::raw([words("Let me see")]).then_hang();
    let stage = stage([edit(), say("Done.")], &[never]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    wait_for(&session, "the reviewer", |body| matches!(body, EventBody::AgentStarted { .. })).await;
    session.send(Command::Interrupt).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Interrupted);
    let is_end = |body: &EventBody| matches!(body, EventBody::AgentFinished { ok: false, stopped: true, .. });
    assert_eq!(count(&events, is_end), 1, "{events:?}");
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
    let tools: Vec<&str> = reviewer.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(tools, ["Read", "Bash"], "it looks, and changes nothing");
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
