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
    let why = "`sh ./run_tests.sh` failed when it ran last, so the goal is still open";
    assert!(ended.stderr.contains(why), "the person reads why it goes on: {}", ended.stderr);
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

fn goal_words(words: &str) -> String {
    json!({"type": "goal", "words": words}).to_string()
}

/// F-0269: a check that passed for an earlier goal proves nothing about the next one.
#[cfg(unix)]
#[tokio::test]
async fn a_goal_is_proved_only_by_checks_of_its_own() {
    let stage = Stage::new([]).await;
    stage.write("run_tests.sh", "echo '3 passed in 0.01s'\n");
    stage.model.push(Reply::tool_calls(&[("b", "Bash", json!({"command": "sh ./run_tests.sh"}))]));
    stage.model.push(Reply::text("They pass.\nGOAL: reached"));
    stage.model.push(Reply::text("It is friendly.\nGOAL: reached"));
    stage.model.push(Reply::text("I read it. Nothing can check that.\nGOAL: reached"));
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&goal_words("all tests pass")).await;
    let first = talk.until("goal_ended").await;
    assert_eq!((&first["end"], &first["proved"]), (&json!("reached"), &json!(true)), "{first}");
    talk.say(&goal_words("the text is friendly")).await;
    let why = talk.until("notice").await;
    assert!(
        why["text"].as_str().unwrap().starts_with("No command has shown that the goal is reached"),
        "{why}"
    );
    let second = talk.until("goal_ended").await;
    assert_eq!((&second["end"], &second["proved"]), (&json!("reached"), &json!(false)), "{second}");
    talk.finish().await;
    ended(child).await;
    assert!(last_text(&stage.asked()[3]).contains("no command has shown it"), "it is asked once for a check");
}

/// The same for what was tested while the goal rested, here after a new start of the program.
#[cfg(unix)]
#[tokio::test]
async fn what_was_checked_while_a_goal_rested_proves_nothing_about_it() {
    let stage = Stage::new([]).await;
    stage.write("run_tests.sh", "echo '3 passed in 0.01s'\n");
    let ended_first =
        stage.run(&["-p", "/goal max $0.001 the text is friendly", "--output-format", "json"]).await;
    let id = ended_first.result()["session_id"].as_str().unwrap().to_owned();
    assert!(stage.asked().is_empty(), "its budget ends it before the first request");
    stage.model.push(Reply::tool_calls(&[("b", "Bash", json!({"command": "sh ./run_tests.sh"}))]));
    stage.model.push(Reply::text("They pass."));
    stage.model.push(Reply::text("It is friendly.\nGOAL: reached"));
    stage.model.push(Reply::text("I read it. Nothing can check that.\nGOAL: reached"));
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--resume", &id];
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("Run the tests")).await;
    talk.until("result").await;
    talk.say(&goal_words("go on")).await;
    let why = talk.until("notice").await;
    assert!(
        why["text"].as_str().unwrap().starts_with("No command has shown that the goal is reached"),
        "{why}"
    );
    let over = talk.until("goal_ended").await;
    assert_eq!((&over["end"], &over["proved"]), (&json!("reached"), &json!(false)), "{over}");
    talk.finish().await;
    ended(child).await;
}

/// A goal that waits for a turn at work rests when that turn is stopped or fails, and can go on.
#[tokio::test]
async fn a_goal_that_waits_rests_when_the_turn_before_it_does_not_end_well() {
    let stage = Stage::new([]).await;
    let long = || Reply::text("never whole ").with_pause(std::time::Duration::from_secs(600));
    let refused = || Reply::error(400, json!({"error": {"message": "No."}}));
    for (reply, stops, end) in [(long(), true, "stopped"), (refused(), false, "failed")] {
        let gate = std::sync::Arc::new(tokio::sync::Barrier::new(2));
        let before = stage.asked().len();
        stage.model.push(if stops { reply } else { reply.waits_at(&gate) });
        let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
        let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let mut talk = Talk::with(&mut child);
        talk.say(&said("Tell me a long story")).await;
        stage.until_asked(before + 1).await;
        talk.say(&goal_words("square the circle")).await;
        talk.until("goal").await;
        if stops {
            talk.say(r#"{"type":"interrupt"}"#).await;
        } else {
            gate.wait().await;
        }
        let rests = talk.until("goal_ended").await;
        assert_eq!(rests["end"], end, "{rests}");
        stage.model.push(Reply::text("Nobody can.\nGOAL: impossible"));
        talk.say(&goal_words("go on")).await;
        let over = talk.until("goal_ended").await;
        assert_eq!(over["end"], "impossible", "{over}");
        talk.finish().await;
        ended(child).await;
    }
}

/// Whoever asks how it is used gets the answer, and no goal called "--help" that works for eight hours.
#[tokio::test]
async fn a_question_for_help_starts_nothing() {
    let stage = Stage::new([]).await;
    let limits = |command: &str| match command {
        "/goal" => ["/goal for 2h max $3 npm test passes", "name that command", "after 8h or $10"],
        "/loop" => ["/loop 5m for 2h max $3 check the build", "every 5 minutes", "after 24h or $5"],
        _ => ["/schedule 17:30 write the summary", "Each may spend $5", "after 30 days"],
    };
    for command in ["/goal", "/loop", "/schedule"] {
        for word in ["--help", "-h", "help", " Help "] {
            let ended = stage.run(&["-p", &format!("{command} {word}")]).await;
            for said in limits(command) {
                assert!(ended.stderr.contains(said), "{command} {word}: {}", ended.stderr);
            }
            assert!(!ended.stderr.contains("at most."), "nothing is planned: {}", ended.stderr);
        }
    }
    assert!(stage.asked().is_empty());
}

/// What other agents call stopping a goal, or going on with it, starts no work that costs money.
#[tokio::test]
async fn words_of_other_agents_set_no_goal() {
    let stage = Stage::new([]).await;
    for words in ["clear", "off", "cancel", "resume", "Continue"] {
        let ended = stage.run(&["-p", &format!("/goal {words}")]).await;
        assert!(ended.stderr.contains("There is no goal."), "{words}: {}", ended.stderr);
    }
    assert!(stage.asked().is_empty());
}

/// In the first seconds of the very first session the prices are still on their way. What has a budget waits for
/// them, and doesn't end before its first request.
#[tokio::test]
async fn a_goal_waits_for_the_price_that_its_budget_needs() {
    let stage = Stage::new([Reply::text("Nobody can.\nGOAL: impossible")]).await;
    let row = json!({"id": MODEL, "type": "language", "context_window": 200_000, "max_tokens": 8_000,
        "modalities": {"input": ["text"]}, "supported_parameters": ["tools"],
        "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 1.0},
                   {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]});
    let list = Reply::json(json!({"data": [row]})).with_pause(std::time::Duration::from_millis(1_500));
    stage.model.route("/api/v1/ai/models", list);
    let ended = stage.run(&["-p", "/goal square the circle"]).await;
    assert_eq!(stage.asked().len(), 1, "{}", ended.stderr);
    assert!(ended.stderr.contains("The goal is not reached: Nobody can."), "{}", ended.stderr);
}

/// Without a price nobody can keep a budget in dollars. So nothing is sent, and the reason is the true one.
#[tokio::test]
async fn work_with_a_budget_says_that_the_price_is_missing() {
    let stage = Stage::new([]).await;
    let row = json!({"id": MODEL, "type": "language", "context_window": 200_000, "max_tokens": 8_000});
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": [row]})));
    for words in ["/goal square the circle", "/loop 5m Look at the build"] {
        let ended = stage.run(&["-p", words]).await;
        let (_, reason) = ended.stderr.split_once("doesn't allow the next call").unwrap_or_default();
        assert!(reason.contains("has no known price"), "{words}: {}", ended.stderr);
        assert!(
            reason.contains("`models`") && !ended.stderr.contains("used up"),
            "{words}: {}",
            ended.stderr
        );
    }
    assert!(stage.asked().is_empty());
}

/// AGENT-273: a provider that is closed for five hours ends the round at once, with the time. Nobody asks
/// it again every minute, and the goal can go on later.
#[tokio::test]
async fn a_goal_rests_when_a_provider_is_closed_for_hours() {
    let closed = Reply::error(429, json!({"error": {"message": "Usage limit reached"}}));
    let stage = Stage::new([closed.with_header("retry-after", "18000")]).await;
    let ended = stage.run(&["-p", "/goal all tests pass", "--output-format", "json"]).await;
    let result = ended.result();
    assert_eq!(stage.asked().len(), 1, "{result}");
    assert!(
        ended.code != Some(0) && result["error"]["message"].as_str().unwrap().contains("5 hours"),
        "{result}"
    );
    stage.model.push(Reply::text("Nobody can.\nGOAL: impossible"));
    let id = result["session_id"].as_str().unwrap();
    stage.run(&["-p", "/goal go on", "--resume", id]).await;
    assert!(last_text(&stage.asked()[1]).contains("all tests pass"));
}
