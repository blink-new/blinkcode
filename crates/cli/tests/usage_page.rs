//! `/usage` and `/status` in the real program: what somebody pays with, how much is left, and what is new.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{Key, Reply, Terminal};
use serde_json::{Value, json};
use support::{person::*, *};

/// An answer that credits of the plan paid for.
fn paid_in_credits(text: &str) -> Reply {
    let usage = json!({"prompt_tokens": 9_000, "completion_tokens": 40, "cost": 0.025,
        "credits": 0.1, "paid_with": "plan_credits"});
    let delta = json!({"content": text});
    Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": delta, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": usage}),
    ])
}

fn has_plan(stage: &Stage, plan: Value) {
    stage.model.route("/api/v1/plan", Reply::json(json!({"plan": plan})));
    stage
        .model
        .route("/api/v1/ai/credits", Reply::json(json!({"data": {"remaining": 0, "plan_credits": 970}})));
}

fn max() -> Value {
    json!({"id": "max", "name": "Max", "credits": 1_000, "credits_every": "month", "credits_limit": 1_500,
        "credits_used": 570, "credits_reset_at": "2027-01-14T12:00:00.000Z", "credits_extra": 40})
}

fn ask(stage: &Stage, terminal: &Terminal) {
    stage.model.push(paid_in_credits("Hello."));
    say(terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
}

/// F-0013, F-0642: how much is left, when it is new, how full the conversation is and what it cost, in what the person
/// pays with. Tokens are one key away.
#[tokio::test(flavor = "multi_thread")]
async fn usage_shows_what_is_left_in_credits() {
    let stage = Stage::new([]).await;
    has_plan(&stage, max());
    stage.write("AGENTS.md", "Be brief.");
    let terminal = open(&stage, ASKS, &[]);
    ask(&stage, &terminal);
    say(&terminal, "/cost");
    let screen = terminal.wait_for("38% used").unwrap();
    for words in
        ["Blink Max", "930 of 1,500 left, resets Jan 14, + 40 extra", "% full", "0.1 credits   1 prompt"]
    {
        assert!(screen.contains(words), "{words}: {screen}");
    }
    assert!(!screen.contains('$') && !screen.contains("AI balance"), "nobody paid dollars: {screen}");
    let screen = terminal.wait_for("Last 7 days").unwrap();
    assert!(!screen.contains("Read from the cache"), "{screen}");
    terminal.type_text("d").unwrap();
    let screen = terminal.wait_for("Read at the full price").unwrap();
    assert!(screen.contains("9,000") && !screen.contains("$0.00"), "{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Hello.").unwrap();

    say(&terminal, "/status");
    let screen = terminal.wait_for("Acme, BLINK_API_KEY").unwrap();
    for words in ["blinkcode --resume ", "AGENTS.md", "Ask first", "% full"] {
        assert!(screen.contains(words), "{words}: {screen}");
    }
    assert!(!screen.contains("Servers"), "there are none: {screen}");
}

/// An older service doesn't know the limit, so nothing is said about it.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_account_does_not_say_is_left_out() {
    let stage = Stage::new([]).await;
    has_plan(&stage, json!({"id": "max", "name": "Max", "credits": 1_000, "credits_every": "month"}));
    let terminal = open(&stage, ASKS, &[]);
    ask(&stage, &terminal);
    say(&terminal, "/usage");
    let screen = terminal.wait_for("970 left").unwrap();
    assert!(!screen.contains("used") && !screen.contains("resets") && !screen.contains("1,000"), "{screen}");
}

/// The same for somebody who hears the screen.
#[tokio::test(flavor = "multi_thread")]
async fn plain_lines_have_the_same_numbers() {
    let stage = Stage::new([paid_in_credits("Hello.")]).await;
    has_plan(&stage, max());
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    terminal.type_text("hi\r").unwrap();
    terminal.wait_for("Finished").unwrap();
    terminal.type_text("/usage\r").unwrap();
    let screen = terminal.wait_for("Last 7 days: 0.1 credits").unwrap();
    for words in [
        "Paid by: Blink Max",
        "Plan credits: 38% used, 930 of 1,500 left, resets Jan 14",
        "Extra: 40 credits",
    ] {
        assert!(screen.contains(words), "{words}: {screen}");
    }
}

/// Once in the life of an installation, and not in each session. `/usage` always has it.
#[tokio::test(flavor = "multi_thread")]
async fn that_credits_pay_is_said_once_and_never_again() {
    let explained = || {
        let usage = json!({"prompt_tokens": 1, "completion_tokens": 1, "credits": 0.1, "paid_with": "plan_credits",
            "cost": 0.025, "notice": "Plan credits paid for this, because the AI balance could not."});
        let delta = json!({"content": "Hello."});
        Reply::chunks(vec![
            json!({"choices": [{"index": 0, "delta": delta, "finish_reason": "stop"}]}),
            json!({"choices": [], "usage": usage}),
        ])
    };
    let stage = Stage::new([explained(), explained(), explained()]).await;
    for is_first in [true, false, false] {
        let terminal = open(&stage, ASKS, &[]);
        say(&terminal, "hi");
        terminal.wait_for("Hello.").unwrap();
        let screen =
            terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
        assert_eq!(screen.contains("Paid from your plan credits · /usage"), is_first, "{screen}");
        assert_eq!(leave(terminal), 0);
    }
}
