//! Work that goes on by itself until a goal is reached.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::json;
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

/// F-0269: with one test that fails it goes on, whatever the agent says, and it is reached when a
/// command shows it.
#[cfg(unix)]
#[tokio::test]
async fn a_goal_goes_on_until_the_tests_pass() {
    let stage = Stage::new([]).await;
    let tests = "if [ -e fixed ]; then echo '3 passed in 0.01s'\nelse echo '1 failed, 2 passed in 0.01s'; exit 1; fi\n";
    stage.write("run_tests.sh", tests);
    let bash = |command: &str| Reply::tool_calls(&[("b", "Bash", json!({ "command": command }))]);
    stage.model.push(bash("sh ./run_tests.sh"));
    stage.model.push(Reply::text("It is done.\nGOAL: reached"));
    // Our exit code says otherwise, so there is a second round.
    stage.model.push(bash("touch fixed; sh ./run_tests.sh"));
    stage.model.push(bash("sh ./run_tests.sh"));
    stage.model.push(Reply::text("Now it is.\nGOAL: reached"));
    let ended = stage.run(&["-p", "/goal all tests pass", "--output-format", "json"]).await;
    let result = ended.result();
    assert_eq!((ended.code, stage.asked().len()), (Some(0), 5), "{result} {}", ended.stderr);
    let second = last_text(&stage.asked()[2]);
    assert!(second.contains("Round 2 of the goal.") && second.contains("run_tests.sh"), "{second}");
    assert_eq!(result["receipt"]["checks"][0]["exit_code"], 0, "{result}");
}

/// AGENT-269: a goal that gets nowhere ends after three rounds in a row, and not at its budget. A round that says
/// "open" and does nothing gets nowhere. Neither does one that repeats a check, takes its change back, or goes back
/// to what an earlier round had.
#[cfg(unix)]
#[tokio::test]
async fn a_goal_that_gets_nowhere_ends_after_three_rounds() {
    type Commands = fn(usize) -> &'static [&'static str];
    let cases: [(&str, Commands, usize); 5] = [
        ("says open and does nothing", |_| &[], 3),
        ("repeats a check that is green", |_| &["sh ./run_tests.sh"], 4),
        ("repeats a check that fails", |_| &["sh ./run_tests.sh fail"], 4),
        ("takes its change back", |_| &["echo 11 > price.txt", "echo 12 > price.txt"], 3),
        (
            "goes back and forth",
            |round| if round % 2 == 0 { &["echo 11 > price.txt"] } else { &["echo 12 > price.txt"] },
            4,
        ),
    ];
    for (what, commands, rounds) in cases {
        let stage = Stage::new([]).await;
        stage.write("price.txt", "12\n");
        // As with real ones, each run takes another time.
        let tests = "took=0.$(od -An -N4 -tu4 /dev/urandom | tr -d ' ')s\n\
                     if [ -z \"$1\" ]; then echo \"3 passed in $took\"\nelse echo \"1 failed, 2 passed in $took\"; exit 1; fi\n";
        stage.write("run_tests.sh", tests);
        let mut asked = 0;
        for round in 0..8 {
            for command in commands(round) {
                stage.model.push(Reply::tool_calls(&[("b", "Bash", json!({ "command": command }))]));
                asked += usize::from(round < rounds);
            }
            stage.model.push(Reply::text("I am not sure yet.\nGOAL: open"));
            asked += usize::from(round < rounds);
        }
        stage.model.push(Reply::text("Never sent.\nGOAL: impossible"));
        let ended = stage.run(&["-p", "/goal max $1 the prices are right"]).await;
        assert_eq!(stage.asked().len(), asked, "{what}: {}", ended.stderr);
        if what.contains("check") {
            let last = stage.asked().pop().unwrap()["messages"].to_string();
            let times = last.split("passed in ").skip(1).filter_map(|text| text.split('s').next());
            let times: std::collections::BTreeSet<_> = times.collect();
            assert_eq!(times.len(), rounds, "each run printed a time of its own: {times:?}");
        }
        assert!(ended.stderr.contains("3 rounds in a row brought nothing new"), "{what}: {}", ended.stderr);
        assert!(ended.stderr.contains("If it waits for something, `/loop` looks again"), "{}", ended.stderr);
        assert_ne!(ended.code, Some(0), "{what}");
    }
}

/// As long as each round brings something, it goes on.
#[cfg(unix)]
#[tokio::test]
async fn a_goal_that_gets_on_is_not_ended() {
    let stage = Stage::new([]).await;
    for round in 0..6 {
        let command = format!("echo {round} >> done.txt");
        stage.model.push(Reply::tool_calls(&[("b", "Bash", json!({ "command": command }))]));
        // Two rounds that only look are no reason to end it.
        stage.model.push(Reply::text("GOAL: open"));
        stage.model.push(Reply::text("I looked.\nGOAL: open"));
        stage.model.push(Reply::text("I looked again.\nGOAL: open"));
    }
    stage.model.push(Reply::text("That is all.\nGOAL: impossible"));
    let ended = stage.run(&["-p", "/goal max $1 six lines"]).await;
    assert_eq!(stage.asked().len(), 25, "{}", ended.stderr);
    assert!(ended.stderr.contains("That is all."), "{}", ended.stderr);
}
