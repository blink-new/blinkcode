//! A mistake of ours in one agent, made on purpose: what ends, what goes on, and what stays closed.
//! `BLINKCODE_BREAK` names the place and the agent. Released programs don't know it.

#![cfg(any(debug_assertions, feature = "breaks-for-tests"))]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::collections::BTreeMap;

use blinkcode_testkit::{Reply, look::is_idle};
use serde_json::{Value, json};
use support::*;

const EDITS: [&str; 6] = ["-p", "go", "--permission-mode", "acceptEdits", "--output-format", "stream-json"];

/// Three agents that each read a file with a word and write another one. Gives the lines of the
/// run, and the number of the basket each agent had.
async fn run(stage: &Stage, broken: &str) -> (Ended, BTreeMap<String, usize>) {
    let tasks: Vec<(String, Value)> = (0..3)
        .map(|n| {
            let (from, to) = (stage.write(&format!("in{n}.txt"), &format!("plum{n}")), format!("out{n}.txt"));
            let read = ("r", "Read", json!({"file_path": from}));
            let write = ("w", "Write", json!({"file_path": to, "content": format!("made {n}")}));
            stage.model.answer_to(&format!("Fill basket {n}."), Reply::tool_calls(&[read]));
            stage.model.answer_to(&format!("plum{n}"), Reply::tool_calls(&[write]));
            let input = json!({"prompt": format!("Fill basket {n}."), "description": format!("basket {n}")});
            (format!("c{n}"), input)
        })
        .collect();
    let calls: Vec<_> = tasks.iter().map(|(id, input)| (id.as_str(), "Task", input.clone())).collect();
    stage.model.push(Reply::tool_calls(&calls));
    stage.model.answer_to("Created out", Reply::text("It is full."));
    // The last result is that of any of the three.
    for last in ["is done", "Look at it before you go on."] {
        stage.model.answer_to(last, Reply::text("Done."));
    }
    let mut command = stage.command(&EDITS);
    command.env("BLINKCODE_BREAK", broken);
    let ended = stage.end(command, None).await;
    let started = ended.lines().into_iter().filter(|line| line["type"] == "agent_started");
    let baskets = started.map(|line| {
        let name = line["name"].as_str().unwrap().to_owned();
        (line["id"].as_str().unwrap().to_owned(), name.trim_start_matches("basket ").parse().unwrap())
    });
    (ended, baskets.collect())
}

fn report(stage: &Stage) -> String {
    let file = stage.home.path().join("blinkcode/data/logs/mistakes.log");
    std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
}

/// AGENT-032: whatever breaks for one agent, its call doesn't run or its output isn't shown. It ends as
/// failed, the two others and the session go on, and the person reads whose mistake it was.
#[tokio::test]
async fn a_mistake_in_one_agent_ends_only_that_agent() {
    for (place, reads, writes) in [("check", false, false), ("hook", false, false), ("mask", false, false)] {
        let stage = Stage::new([]).await;
        let hook = json!({"hooks": [{"type": "command", "command": "exit 0"}]});
        let settings = json!({"hooks": {"PreToolUse": [hook]}}).to_string();
        let mine = stage.home.path().join("blinkcode/settings.json");
        std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
        std::fs::write(mine, settings).unwrap();

        let (ended, baskets) = run(&stage, &format!("{place}@a2")).await;
        assert_eq!(ended.code, Some(0), "{place}: {}", ended.stderr);
        assert_eq!(ended.result()["result"], "Done.", "{place}");
        for (agent, n) in &baskets {
            let is_broken = agent == "a2";
            let made = stage.project.path().join(format!("out{n}.txt")).exists();
            assert_eq!(made, !is_broken || writes, "{place}: {agent}");
            let was_read =
                stage.asked().iter().any(|request| request.to_string().contains(&format!("plum{n}")));
            assert_eq!(was_read, !is_broken || reads, "{place}: {agent}");
        }
        let lines = ended.lines();
        let failed = lines.iter().filter(|line| line["type"] == "agent_finished" && line["ok"] == false);
        assert_eq!(failed.map(|line| line["id"].clone()).collect::<Vec<_>>(), ["a2"], "{place}");
        let notices = lines.iter().filter(|line| line["type"] == "notice");
        let told: Vec<&str> = notices.filter_map(|line| line["text"].as_str()).collect();
        assert_eq!(told.len(), 1, "{place}: {told:?}");
        assert!(
            told[0]
                .starts_with("Agent a2 broke off in the middle of its work. That is a mistake in Blink Code")
        );
        assert!(told[0].contains("mistakes.log"), "{told:?}");
        assert!(report(&stage).contains(&format!("broken on purpose: {place}@a2")), "{place}");
        let parent = last_results(&stage);
        assert!(
            parent.contains("Agent a2 broke off") && parent.contains("Look at it before you go on."),
            "{parent}"
        );
    }
}

fn last_results(stage: &Stage) -> String {
    let asked = stage.asked();
    let messages = asked.last().unwrap()["messages"].as_array().unwrap();
    let results = messages.iter().filter(|message| message["role"] == "tool");
    results.map(text_of).collect::<Vec<_>>().join("\n")
}

/// The main agent is the session. It ends with a word and an exit code, everything until then is
/// saved, and the next program goes on.
#[tokio::test]
async fn a_mistake_in_the_main_agent_ends_the_session_in_order() {
    let stage = Stage::new([]).await;
    let write = json!({"file_path": "a.txt", "content": "a"});
    stage.model.push(Reply::tool_calls(&[("w", "Write", write)]));
    let mut command = stage.command(&EDITS);
    command.env("BLINKCODE_BREAK", "check@main");
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(1), "{}", ended.stderr);
    assert!(!stage.project.path().join("a.txt").exists());
    let result = ended.result();
    assert_eq!(result["is_error"], true, "{result}");
    assert!(
        ended.stdout.contains("This session broke off. That is a mistake in Blink Code"),
        "{}",
        ended.stdout
    );

    let id = result["session_id"].as_str().unwrap();
    stage.model.push(Reply::text("Here I am."));
    let next = stage.run(&["-p", "are you there?", "--resume", id]).await;
    assert_eq!(next.stdout, "Here I am.\n", "{}", next.stderr);
    let sent = stage.asked().pop().unwrap()["messages"].to_string();
    assert!(sent.contains("Not run: the program stopped before this started."), "{sent}");
}

/// The report can hold what somebody was working on, so nobody else reads it. It never grows without end.
#[tokio::test]
async fn the_report_is_private_and_begins_anew_when_it_is_large() {
    let stage = Stage::new([]).await;
    let logs = stage.home.path().join("blinkcode/data/logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("mistakes.log"), "x".repeat(5 << 20)).unwrap();
    for _ in 0..2 {
        let write = json!({"file_path": "a.txt", "content": "a"});
        stage.model.push(Reply::tool_calls(&[("w", "Write", write)]));
        let mut command = stage.command(&EDITS);
        command.env("BLINKCODE_BREAK", "check@main");
        assert_eq!(stage.end(command, None).await.code, Some(1));
    }
    let report = report(&stage);
    assert_eq!(report.matches("broken on purpose").count(), 2, "both stand in the new one: {report}");
    assert!(!report.contains("xxx"));
    assert_eq!(std::fs::metadata(logs.join("mistakes.old.log")).unwrap().len(), 5 << 20);
    #[cfg(unix)]
    {
        let about = std::fs::metadata(logs.join("mistakes.log")).unwrap();
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&about.permissions()) & 0o777, 0o600);
    }
}

/// At a terminal the screen stays as it is, and the next prompt works.
#[tokio::test(flavor = "multi_thread")]
async fn the_screen_goes_on_after_a_mistake_in_an_agent() {
    let stage = Stage::new([]).await;
    stage.model.push(Reply::tool_calls(&[(
        "c",
        "Task",
        json!({"prompt": "Read it.", "description": "reader"}),
    )]));
    stage.model.push(Reply::tool_calls(&[("r", "Read", json!({"file_path": "a.txt"}))]));
    stage.model.push(Reply::text("The agent broke off."));
    let terminal = person::open(&stage, &[], &[("BLINKCODE_BREAK", "check@a1")]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    person::say(&terminal, "read it");
    terminal.wait_for("The agent broke off.").unwrap();
    terminal.wait_for("a mistake in Blink Code").unwrap();
    let screen = terminal.screen();
    assert!(!screen.contains("panicked") && !screen.contains("RUST_BACKTRACE"), "{screen}");
    stage.model.push(Reply::text("Still here."));
    person::say(&terminal, "and now?");
    terminal.wait_for("Still here.").unwrap();
    assert_eq!(person::leave(terminal), 0);
}
