//! A job that a real model did, done again from what it said then. The files, the commands and the
//! program are real; only the model's answers are recorded. See `recorded/README.md`.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::process::Command;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const DEEPSEEK: &str = "deepseek/deepseek-v4.1-flash-1214";
/// Where the project was when the answers were recorded.
const THEN: &str = "/home/tester/orders";
const PRICES: &str = include_str!("recorded/wrong-discount/prices.py");
const TESTS: &str = include_str!("recorded/wrong-discount/test_prices.py");
const ANSWERS: [&str; 9] = [
    include_str!("recorded/wrong-discount/1.sse"),
    include_str!("recorded/wrong-discount/2.sse"),
    include_str!("recorded/wrong-discount/3.sse"),
    include_str!("recorded/wrong-discount/4.sse"),
    include_str!("recorded/wrong-discount/5.sse"),
    include_str!("recorded/wrong-discount/6.sse"),
    include_str!("recorded/wrong-discount/7.sse"),
    include_str!("recorded/wrong-discount/8.sse"),
    include_str!("recorded/wrong-discount/9.sse"),
];

fn git(stage: &Stage, args: &[&str]) {
    let mut git = Command::new("git");
    git.args(["-c", "user.name=p", "-c", "user.email=p@example.com"]).args(args);
    git.current_dir(stage.project.path()).env("GIT_CONFIG_GLOBAL", "/dev/null");
    assert!(git.status().unwrap().success(), "git {args:?}");
}

async fn stage() -> Stage {
    let stage = Stage::new([]).await;
    let row = json!({"id": DEEPSEEK, "type": "language", "context_window": 1_048_576, "max_tokens": 262_144,
        "modalities": {"input": ["text"]}, "supported_parameters": ["tools"],
        "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 0.25},
                   {"unit": "output_token", "per": 1_000_000, "usd": 1.0},
                   {"unit": "cache_read_token", "per": 1_000_000, "usd": 0.005}]});
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": [row]})));
    let now = stage.project.path().canonicalize().unwrap();
    for answer in ANSWERS {
        // macOS has no `python` without a number.
        let answer = answer.replace(THEN, now.to_str().unwrap()).replace("python -m", "python3 -m");
        stage.model.push(Reply::recorded(answer));
    }
    stage.write("prices.py", PRICES);
    stage.write("test_prices.py", TESTS);
    git(&stage, &["init", "-q"]);
    git(&stage, &["add", "prices.py", "test_prices.py"]);
    git(&stage, &["commit", "-qm", "Prices of an order"]);
    stage
}

#[tokio::test]
async fn the_wrong_discount_is_repaired_proved_and_reviewed() {
    let stage = stage().await;
    let task = "test_prices.py fails. Please find out why and fix it.";
    let args = ["-p", task, "--model", DEEPSEEK, "--permission-mode", "acceptEdits"];
    let ended = stage.run(&[&args[..], &["--output-format", "stream-json"]].concat()).await;
    let result = ended.result();
    let notices: Vec<_> = ended.lines().into_iter().filter(|line| line["type"] == "notice").collect();
    assert_eq!(
        (ended.code, stage.model.replies_left()),
        (Some(0), 0),
        "{notices:?}\n{result}\n{}",
        ended.stderr
    );

    assert_eq!(stage.read("prices.py"), PRICES.replace("total - percent", "total * (100 - percent) / 100"));
    assert!(result["result"].as_str().unwrap().ends_with("All 3 tests pass."), "{result}");
    let receipt = &result["receipt"];
    // The command really ran: its exit code and its words are those of now, not of the recording.
    let check = &receipt["checks"][0];
    assert_eq!((&check["exit_code"], &check["summary"]), (&json!(0), &json!("3 passed")), "{receipt}");
    assert_eq!((&receipt["unproved"], &receipt["review"]["passed"]), (&json!([]), &json!(true)));
    assert_eq!((&receipt["files"]["changed"], &receipt["files"]["lines_added"]), (&json!(1), &json!(1)));
    // Nine calls at 0.1 plan credits, by the gateway's own word and not by the price list.
    let dollars = receipt["cost"]["usd"].as_f64().unwrap();
    assert!((dollars - 0.225).abs() < 1e-9 && receipt["cost"]["reported"] == true, "{receipt}");
    let usage = &receipt["usage"];
    assert_eq!((&usage["input"], &usage["cache_read"]), (&json!(23_225), &json!(16_896)), "{receipt}");

    let asked = stage.asked();
    let last = |request: &Value| request["messages"].as_array().unwrap().last().unwrap().to_string();
    assert!(last(&asked[1]).contains("test_prices.py"), "the model sees the files the command listed");
    assert!(last(&asked[4]).contains("3 passed"), "and that the tests pass now");
    // DeepSeek refuses a request that leaves out what it thought before a call.
    assert!(asked[1]["messages"].to_string().contains("Let me look at the project."));
    // The reviewer gets the task and the change, and nothing of the way there.
    let review = asked[5]["messages"].to_string();
    assert!(review.contains(task) && review.contains("+    return total * (100 - percent) / 100"));
    assert!(!review.contains("Let me look at the project."));
}
