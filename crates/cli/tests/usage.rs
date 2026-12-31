//! `blinkcode usage` by period, against the session files the program wrote itself.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::path::{Path, PathBuf};

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const DAY: u64 = 24 * 60 * 60 * 1000;

fn chunk(delta: Value, reason: Value) -> Value {
    json!({"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]})
}

/// An answer that took so many tokens and so much money, and asks for these tools.
fn answer(tools: &[(&str, Value)], input: u64, output: u64, cost: Value) -> Reply {
    let calls: Vec<Value> = tools
        .iter()
        .enumerate()
        .map(|(at, (name, input))| {
            json!({"index": at, "id": format!("c{at}{name}"), "type": "function",
                "function": {"name": name, "arguments": input.to_string()}})
        })
        .collect();
    let (delta, reason) = if calls.is_empty() {
        (json!({"content": "Done."}), "stop")
    } else {
        (json!({"tool_calls": calls}), "tool_calls")
    };
    let usage = json!({"prompt_tokens": input, "completion_tokens": output, "cost": cost});
    Reply::chunks(vec![
        chunk(delta, Value::Null),
        chunk(json!({}), json!(reason)),
        json!({"choices": [], "usage": usage}),
    ])
}

fn logs(folder: &Path) -> Vec<PathBuf> {
    let paths = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    let mut all: Vec<PathBuf> = paths
        .flat_map(|path| if path.is_dir() { logs(&path) } else { vec![path] })
        .filter(|path| path.extension().is_some_and(|ending| ending == "jsonl"))
        .collect();
    all.sort();
    all
}

/// Moves a session back in time, as if it had happened then.
fn long_ago(file: &Path, days: u64) {
    let text = std::fs::read_to_string(file).unwrap();
    let older = text.lines().map(|line| {
        let mut line: Value = serde_json::from_str(line).unwrap();
        if let Some(at) = line["at"].as_u64() {
            line["at"] = json!(at - days * DAY);
        }
        line.to_string() + "\n"
    });
    let older: String = older.collect();
    std::fs::write(file, older).unwrap();
}

fn sums(rows: &Value) -> (f64, u64, u64) {
    let rows = rows.as_array().unwrap();
    let of = |name: &str| rows.iter().map(|row| row[name].as_u64().unwrap()).sum();
    (rows.iter().map(|row| row["usd"].as_f64().unwrap()).sum(), of("input_tokens"), of("output_tokens"))
}

/// F-0077: every grouping adds up to the same, and that is what the calls cost.
#[tokio::test]
async fn each_grouping_adds_up_to_what_the_files_say() {
    let stage = Stage::new([]).await;
    let file = stage.write("a.txt", "one\n");
    let read = || ("Read", json!({"file_path": file}));
    let list = ("Glob", json!({"pattern": "*"}));
    let push = |reply: Reply| stage.model.push(reply);
    push(answer(&[read(), list], 101, 7, json!(0.03)));
    push(answer(&[], 200, 9, json!(0.02)));
    assert_eq!(stage.run(&["-p", "one"]).await.code, Some(0));
    let first = logs(stage.home.path()).remove(0);

    // A copy has the first two calls in its file, and they were paid for once.
    push(answer(&[], 300, 1, json!(0.04)));
    assert_eq!(stage.run(&["-p", "two", "--continue", "--fork-session"]).await.code, Some(0));

    let other = tempfile::tempdir().unwrap();
    push(answer(&[], 40, 4, json!(0.5)));
    let mut elsewhere = stage.command(&["-p", "three", "--model", "other/model"]);
    elsewhere.current_dir(other.path());
    assert_eq!(stage.end(elsewhere, None).await.code, Some(0));

    let report = async |args: &[&str]| {
        let mut command = stage.command(&[&["usage", "--json"], args].concat());
        // Neither a sign-in nor a network is needed.
        command.env_remove("BLINK_API_KEY").env("BLINK_APIS_URL", "http://127.0.0.1:9");
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        serde_json::from_str::<Value>(&ended.stdout).unwrap()
    };
    let all = report(&["--days", "7"]).await;
    let wanted = (0.59, 641, 21);
    let near = |found: (f64, u64, u64)| (found.0 - wanted.0).abs() < 1e-9 && (found.1, found.2) == (641, 21);
    assert!(near(sums(&json!([all["total"]]))), "{all}");
    for group in ["by_day", "by_project", "by_model", "by_tool"] {
        assert!(near(sums(&all[group])), "{group}: {all}");
    }
    let row = |group: &str, name: &str| {
        let rows = all[group].as_array().unwrap();
        rows.iter().find(|row| row[&group[3..]] == name).unwrap_or_else(|| panic!("{name}: {all}")).clone()
    };
    assert_eq!(row("by_model", "other/model")["usd"], 0.5);
    let (reads, lists) = (row("by_tool", "Read"), row("by_tool", "Glob"));
    assert_eq!((&reads["usd"], &lists["usd"]), (&json!(0.015), &json!(0.015)), "an equal part for each");
    assert_eq!((&reads["input_tokens"], &lists["input_tokens"]), (&json!(51), &json!(50)));
    assert_eq!(all["by_project"].as_array().unwrap().len(), 2);

    // What is older than the period is left out, and a longer period has it on its own day.
    long_ago(&first, 10);
    let week = report(&["--days", "7"]).await;
    assert!((week["total"]["usd"].as_f64().unwrap() - 0.54).abs() < 1e-9, "{week}");
    let month = report(&["--days", "30"]).await;
    assert!(near(sums(&month["by_day"])), "{month}");
    assert_eq!(month["by_day"].as_array().unwrap().len(), 2, "{month}");
}

#[tokio::test]
async fn the_dearest_comes_first_and_a_call_without_a_price_is_said() {
    let stage = Stage::new([]).await;
    stage.model.push(answer(&[], 10, 1, json!(0.01)));
    stage.run(&["-p", "a", "--model", "cheap/model"]).await;
    stage.model.push(answer(&[], 10, 1, json!(2.0)));
    stage.run(&["-p", "b", "--model", "dear/model"]).await;
    stage.model.push(answer(&[], 10, 1, Value::Null));
    stage.run(&["-p", "c", "--model", "unknown/model"]).await;
    let ended = stage.run(&["usage", "--by", "model"]).await;
    let first: Vec<&str> = ended.stdout.lines().map(|line| line.split_whitespace().next().unwrap()).collect();
    assert_eq!(first, ["dear/model", "cheap/model", "unknown/model", "Total"], "{}", ended.stdout);
    assert!(ended.stdout.contains("$2.01"), "{}", ended.stdout);
    assert!(ended.stderr.contains("without a known price: 1"), "{}", ended.stderr);
}

/// F-0013: the account's numbers are in `keys.rs`; without a network this computer's own are left.
#[tokio::test]
async fn without_a_network_the_last_session_is_shown() {
    let stage = Stage::new([]).await;
    stage.model.push(answer(&[], 1_000, 200, json!(0.25)));
    assert_eq!(stage.run(&["-p", "go"]).await.code, Some(0));
    let mut command = stage.command(&["usage"]);
    command.env("BLINK_APIS_URL", "http://127.0.0.1:9").env("BLINK_APP_URL", "http://127.0.0.1:9");
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(7), "{}", ended.stderr);
    assert!(ended.stderr.contains("can't be shown"), "{}", ended.stderr);
    assert!(ended.stdout.contains("$0.25, 1200 tokens"), "{}", ended.stdout);
}
