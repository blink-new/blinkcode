//! Work that goes on by itself until a goal is reached.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use support::*;

/// A goal nobody can reach ends the run and says why. One that is open goes on by itself.
#[tokio::test]
async fn a_goal_goes_on_and_ends_when_nobody_could_reach_it() {
    let answers =
        ["I look at it first.\nGOAL: open", "It was proved in 1882 that nobody can.\nGOAL: impossible"];
    let stage = Stage::new(answers.map(Reply::text)).await;
    let ended = stage.run(&["-p", "/goal square the circle"]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(1), 2), "{}", ended.stderr);
    assert!(ended.stderr.contains("The goal gets $10.00"), "its limits come first: {}", ended.stderr);
    assert!(ended.stderr.contains("The goal is not reached: It was proved in 1882 that nobody can."));
    let second = last_text(&stage.asked()[1]);
    assert!(second.contains("Round 2 of the goal.") && second.contains("square the circle"), "{second}");
}

/// MODEL-271: it stops at its budget. Later it goes on when the person says so, with what was
/// spent before still counted.
#[tokio::test]
async fn a_goal_never_passes_its_budget_and_can_go_on_later() {
    let stage = Stage::new([Reply::text("Never sent.")]).await;
    let ended = stage.run(&["-p", "/goal max $0.001 all tests pass", "--output-format", "json"]).await;
    let result = ended.result();
    assert_eq!((ended.code, stage.asked().len()), (Some(6), 0), "{result}");
    assert!(result["error"]["message"].as_str().unwrap().contains("budget"), "{result}");
    let id = result["session_id"].as_str().unwrap();
    let quiet = stage.run(&["-p", "Hello", "--resume", id]).await;
    assert_eq!(
        (quiet.stdout.as_str(), stage.asked().len()),
        ("Never sent.\n", 1),
        "it doesn't go on by itself"
    );
    stage.model.push(Reply::text("Nobody can.\nGOAL: impossible"));
    let ended = stage.run(&["-p", "/goal go on", "--resume", id]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(1), 2), "{}", ended.stderr);
    assert!(last_text(&stage.asked()[1]).contains("all tests pass"));
}
