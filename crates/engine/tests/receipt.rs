//! What a turn proves: from exit codes and files, never from what the model says.

mod support;

use blinkcode_engine::Limits;
use blinkcode_protocol::{Command, Event, EventBody, GoalEnd, Receipt, TurnOutcome};
use serde_json::json;
use support::*;

const SHELL: &[(&str, &str, i32)] = &[
    ("cargo test", "test result: ok. 12 passed; 0 failed", 0),
    ("cargo test | tail -1", "test result: ok. 12 passed; 0 failed", 0),
    ("cargo test broken", "test result: FAILED. 11 passed; 1 failed", 101),
    ("sed -i s/a/b/ a", "", 0),
];

fn bash(id: &str, command: &str) -> Script {
    call(&[(id, "Bash", &json!({"command": command}).to_string())])
}

fn edit() -> Script {
    call(&[("e", "Edit", "{}")])
}

fn stage(scripts: impl IntoIterator<Item = Script>) -> Stage {
    Stage::new(scripts).with(FakeTool::shell(SHELL)).with(FakeTool::echo("Edit").writes())
}

fn receipt(events: &[Event]) -> Receipt {
    let at = events
        .iter()
        .position(|event| matches!(event.body, EventBody::TurnReceipt { .. }))
        .expect("the turn has a receipt");
    assert!(matches!(events[at + 1].body, EventBody::TurnFinished { .. }), "just before the end");
    match &events[at].body {
        EventBody::TurnReceipt { receipt, .. } => receipt.clone(),
        _ => unreachable!(),
    }
}

/// Council: a finished turn ends with what was checked, and with which exit code.
#[tokio::test]
async fn a_receipt_shows_the_check_and_the_price() {
    let stage =
        stage([edit().costs(0.01), bash("b", "cargo test").costs(0.02), say("All tests pass.").costs(0.01)]);
    let events = stage.play("fix it").await;
    let made = receipt(&events);
    assert_eq!(made.checks.len(), 1);
    assert_eq!((made.checks[0].command.as_str(), made.checks[0].exit_code), ("cargo test", 0));
    assert_eq!(made.checks[0].summary.as_deref(), Some("12 passed"));
    assert!(made.unproved.is_empty());
    let cost = made.cost.unwrap();
    assert!((cost.usd - 0.04).abs() < 1e-9 && cost.reported);
    assert_eq!(stage.requests().len(), 3, "nothing to ask about");
    let begin = events.iter().find(|event| matches!(event.body, EventBody::TurnStarted { .. })).unwrap();
    assert_eq!(*stage.files.counted_from.lock().unwrap(), [begin.seq]);
}

/// AGENT-038
#[tokio::test]
async fn a_claim_without_a_check_is_asked_about_once_and_then_shown() {
    let stage =
        stage([say("All 14 files updated, tests pass."), bash("b", "cargo test"), say("All tests pass.")]);
    let made = receipt(&stage.play("update the files").await);
    assert_eq!((made.checks.len(), made.unproved.len()), (1, 0));
    let note = stage.requests()[1].messages.last().unwrap().plain_text();
    assert!(
        note.contains("You wrote \"All 14 files updated, tests pass.\"") && note.contains("no command"),
        "{note}"
    );

    let stubborn = stage_that_insists();
    let events = stubborn.play("update the files").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert_eq!(receipt(&events).unproved, ["Tests pass, really"]);
    assert_eq!(stubborn.requests().len(), 2, "told once");
}

fn stage_that_insists() -> Stage {
    stage([say("Tests pass."), say("Tests pass, really.")])
}

#[tokio::test]
async fn a_check_before_the_last_change_proves_nothing() {
    let mut stage = stage([
        bash("b", "cargo test"),
        bash("changing", "sed -i s/a/b/ a"),
        say("All tests pass."),
        say("I did not run the tests again."),
    ]);
    *stage.files.changing.lock().unwrap() = Some("changing".into());
    stage.attended = false;
    let made = receipt(&stage.play("go").await);
    assert!(made.checks.is_empty(), "{made:?}");
    assert!(made.unproved.is_empty(), "it took its claim back: {made:?}");
    assert_eq!(made.files.changed, 1);
    let note = stage.requests()[3].messages.last().unwrap().plain_text();
    assert!(note.contains("after the last change"), "{note}");
}

#[tokio::test]
async fn a_result_that_is_hidden_or_bad_is_no_proof() {
    let failed = stage([bash("b", "cargo test broken"), say("The tests pass."), say("They do not.")]);
    let made = receipt(&failed.play("go").await);
    let note = failed.requests()[2].messages.last().unwrap().plain_text();
    assert!(note.contains("exit code 101"), "{note}");
    assert_eq!(made.checks.iter().map(|check| check.exit_code).collect::<Vec<_>>(), [101]);
    assert_eq!(made.unproved, ["The tests pass"], "nothing says that this was wrong, so it stays marked");

    // This shell doesn't say how the steps of a line ended.
    let hidden = stage([bash("b", "cargo test | tail -1"), say("The tests pass.")]);
    let made = receipt(&hidden.play("go").await);
    assert_eq!(hidden.requests().len(), 2, "a second run would show no more");
    assert!(made.checks.is_empty() && made.unproved.is_empty(), "{made:?}");
    assert_eq!(made.unknown, ["whether the tests passed, because the command hides it"]);
}

#[tokio::test]
async fn with_no_call_left_the_claim_is_only_marked() {
    let mut stage = stage([say("Tests pass.")]);
    stage.limits = Limits { turns: Some(1), ..Limits::default() };
    let events = stage.play("go").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert_eq!(receipt(&events).unproved, ["Tests pass"]);
}

#[tokio::test]
async fn an_answer_to_a_question_has_only_a_price() {
    let stage = stage([say("It is a shop.")]);
    let made = receipt(&stage.play("What is this?").await);
    assert!(made.checks.is_empty() && made.unproved.is_empty() && made.cost.is_some());
    assert_eq!(made.usage.input, 1_000);
}

/// With a failing test the goal is not reached, whatever the agent says, and the work goes on by
/// itself until the test passes after the last change.
#[tokio::test]
async fn a_goal_is_reached_when_a_command_shows_it() {
    let run = |id: &str, line: &str| call(&[(id, "Bash", &json!({"command": line}).to_string())]);
    let stage = Stage::new([
        run("a", "cargo test"),
        say("All tests pass.\nGOAL: reached"),
        // The words above are doubted once, before the round ends.
        say("I was wrong, one fails.\nGOAL: reached"),
        call(&[("b", "Edit", "{}")]),
        run("c", "cargo test -q"),
        say("Repaired.\nGOAL: reached"),
    ])
    .with(FakeTool::shell(&[("cargo test", "1 failed", 101), ("cargo test -q", "5 passed", 0)]))
    .with(FakeTool::echo("Edit").writes());
    let session = stage.start();
    session.send(Command::Goal { words: "max $3 all tests pass".into() }).await;
    let is_end = |body: &EventBody| matches!(body, EventBody::GoalEnded { .. });
    let EventBody::GoalEnded { goal, end, reason, proved } = wait_for(&session, "the end", is_end).await.body
    else {
        unreachable!()
    };
    assert_eq!((end, proved), (GoalEnd::Reached, true), "{reason}");
    assert_eq!(reason, "`cargo test -q` passed after the last change");
    assert_eq!((goal.rounds, stage.requests().len()), (2, 6));
    let second = stage.requests()[3].messages.last().unwrap().plain_text();
    assert!(second.contains("`cargo test` failed when it ran last"), "{second}");
    assert!(second.contains("<goal>\nall tests pass\n</goal>"), "{second}");
    session.idle().await;
    assert_eq!(stage.requests().len(), 6, "and then it is over");
}

/// How often each request's last results hold these words.
fn told(stage: &Stage, words: &str) -> Vec<usize> {
    let count = |request| results(request).iter().map(text_of).filter(|text| text.contains(words)).count();
    stage.requests().iter().map(count).collect()
}

/// The first change after a check comes back with a word about it, and the ones after that don't.
#[tokio::test]
async fn a_change_that_nothing_checked_is_said_once_until_the_next_check() {
    let play = || {
        [
            edit(),
            edit(),
            bash("b", "cargo test"),
            bash("c", "sed -i s/a/b/ a"),
            edit(),
            edit(),
            say("Edited."),
        ]
    };
    let mut stage = stage(play());
    stage.info.remind_to_check = true;
    stage.play("fix it").await;
    assert_eq!(told(&stage, "This change is not checked yet"), [0, 1, 0, 0, 0, 1, 0]);

    // Without a shell there is nothing it could run, and it can be switched off.
    let mut no_shell = Stage::new([edit(), say("Edited.")]).with(FakeTool::echo("Edit").writes());
    no_shell.info.remind_to_check = true;
    no_shell.play("fix it").await;
    let off = crate::stage(play());
    off.play("fix it").await;
    assert!(told(&no_shell, "not checked yet").iter().chain(&told(&off, "not checked yet")).all(|n| *n == 0));
}

/// A limit is no surprise: the model hears of it when half is used, and when little is left.
#[tokio::test]
async fn a_limit_is_told_at_half_and_when_little_is_left() {
    let step = |n: usize| bash(&format!("b{n}"), &format!("echo {n}")).costs(0.1);
    let mut stage = Stage::new((0..9).map(step).chain([say("Done.").costs(0.01)]))
        .with(FakeTool::new("Bash", |_, _| Ok(blinkcode_api::ToolOutput::text("ok"))));
    stage.limits = Limits { usd: Some(1.0), ..Limits::default() };
    stage.play("go").await;
    assert_eq!(told(&stage, "of the money for this run is used"), [0, 0, 0, 0, 0, 1, 0, 0, 1, 0]);
    assert_eq!(told(&stage, "$0.80 of $1.00. Bring the work to a good end"), [0, 0, 0, 0, 0, 0, 0, 0, 1, 0]);

    let mut late = crate::stage([bash("b", "cargo test"), bash("c", "cargo test"), say("Done.")]);
    late.max_time = Some(std::time::Duration::from_nanos(1));
    late.play("go").await;
    assert_eq!(told(&late, "of the time for this run is used"), [0, 1, 0]);
}
