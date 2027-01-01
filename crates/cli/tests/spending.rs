//! Limits for a day and a month, over all sessions of this computer.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{path::PathBuf, sync::Arc};

use blinkcode_testkit::{FakeModel, Key, RecordedRequest, Reply, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};
use tokio::sync::Barrier;

fn finished(delta: Value, reason: &str, usd: Option<f64>) -> Reply {
    let mut usage = json!({"prompt_tokens": 100, "completion_tokens": 10});
    if let Some(usd) = usd {
        usage["cost"] = usd.into();
    }
    Reply::chunks(vec![
        json!({"id": "x", "choices": [{"index": 0, "delta": delta, "finish_reason": reason}]}),
        json!({"id": "x", "choices": [], "usage": usage}),
    ])
}

fn says(text: &str, usd: f64) -> Reply {
    finished(json!({"content": text}), "stop", Some(usd))
}

/// Reads this file, for this price.
fn reads(path: &std::path::Path, usd: f64) -> Reply {
    let call = json!({"index": 0, "id": "c1", "function": {
        "name": "Read", "arguments": json!({"file_path": path}).to_string()}});
    finished(json!({"tool_calls": [call]}), "tool_calls", Some(usd))
}

fn settings(stage: &Stage, settings: &Value) -> PathBuf {
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, settings.to_string()).unwrap();
    file
}

/// Calls of the model with its answers, without the questions for its list and price.
fn asked(stage: &Stage) -> Vec<RecordedRequest> {
    stage.model.requests().into_iter().filter(|request| request.method == "POST").collect()
}

/// As if the night were over: all that was spent was spent on an earlier day of the same month or
/// the one before.
fn a_day_passes(stage: &Stage) {
    let file = stage.home.path().join("blinkcode/data/spending.json");
    let mut book: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let days = book["days"].as_object().unwrap();
    assert_eq!(days.len(), 1, "{book}");
    book["days"] = json!({"2020-02-02": days.values().next().unwrap()});
    std::fs::write(&file, book.to_string()).unwrap();
}

/// F-0218: a run that leaves no file is still in a limit: then only the sum is written.
#[tokio::test]
async fn a_run_that_leaves_nothing_is_counted_too() {
    let stage = Stage::new([says("One.", 0.7), says("Two.", 0.7)]).await;
    let count = stage.home.path().join("blinkcode/data/spending.json");
    let quiet = ["-p", "a secret", "--no-session-persistence"];
    assert_eq!(stage.run(&quiet).await.code, Some(0));
    assert!(!count.exists(), "nobody needs it");
    settings(&stage, &json!({"budget": {"dayUsd": 0.5}}));
    assert_eq!(stage.run(&quiet).await.code, Some(0));
    assert_eq!(stage.run(&quiet).await.code, Some(6));
    let text = std::fs::read_to_string(count).unwrap();
    assert!(!text.contains("secret") && !text.contains(MODEL), "{text}");
}

const JSON: [&str; 2] = ["--output-format", "json"];

/// F-0218: what one session spent counts in the next. The work ends before the call that would
/// cross the limit, keeps what it has, and goes on there with a higher limit or on a new day.
#[tokio::test]
async fn a_limit_for_a_day_holds_over_all_sessions() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "the heron\n");
    settings(&stage, &json!({"budget": {"dayUsd": 1}}));
    stage.model.push(says("One.", 0.85));
    let ended = stage.run(&["-p", "first"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(ended.stderr.contains("85% of the limit for a day is spent: $0.85 of $1.00"), "{}", ended.stderr);

    stage.model.push(reads(&path, 0.2));
    let ended = stage.run(&[&["-p", "second", "--session-id", "second"], &JSON[..]].concat()).await;
    assert_eq!(
        (ended.code, &ended.result()["reason"]),
        (Some(6), &json!("budget_limit")),
        "{}",
        ended.stderr
    );
    for said in
        ["The limit of $1.00 for a day is reached: $1.05 was spent", "It holds until", "budget.dayUsd"]
    {
        assert!(ended.stderr.contains(said), "{said} in {}", ended.stderr);
    }
    assert_eq!(asked(&stage).len(), 2, "nothing was sent after that");
    let doctor = stage.run(&["doctor"]).await;
    assert!(doctor.stdout.contains("$1.05 of $1.00 today, $1.05 this month"), "{}", doctor.stdout);

    settings(&stage, &json!({"budget": {"dayUsd": 2}}));
    stage.model.push(says("Two.", 0.95));
    let ended = stage.run(&["-p", "go on", "--resume", "second"]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "Two."), "{}", ended.stderr);
    assert!(asked(&stage)[2].body.to_string().contains("the heron"), "what it had read is still there");

    let ended = stage.run(&["-p", "go on", "--resume", "second"]).await;
    assert_eq!((ended.code, asked(&stage).len()), (Some(6), 3), "{}", ended.stderr);
    a_day_passes(&stage);
    stage.model.push(says("Three.", 0.1));
    let ended = stage.run(&["-p", "go on", "--resume", "second"]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "Three."), "{}", ended.stderr);
}

/// F-0218: one long answer doesn't cross a limit for a day either, a person's own or the company's: no call may write
/// more than the rest pays for. At $5 for a million tokens three cents are 6,000 of them.
#[tokio::test]
async fn no_answer_is_longer_than_the_day_allows() {
    let most = |request: &RecordedRequest| request.body["max_tokens"].as_u64().unwrap();
    for is_company in [false, true] {
        let stage = Stage::new([says("One.", 0.07), says("Two.", 0.0), says("Three.", 0.03)]).await;
        let company = stage.home.path().join("company");
        std::fs::create_dir_all(&company).unwrap();
        let run = async |usd: f64| {
            if is_company {
                let policy = json!({"policy": {"spending": {"dayUsd": usd}}});
                std::fs::write(company.join("managed.json"), policy.to_string()).unwrap();
            } else {
                settings(&stage, &json!({"budget": {"dayUsd": usd}}));
            }
            let mut command = stage.command(&["-p", "go"]);
            command.env("BLINKCODE_TEST_SYSTEM_FOLDER", &company);
            stage.end(command, None).await.code
        };
        assert_eq!(run(100.0).await, Some(0));
        assert_eq!(run(0.1).await, Some(0));
        let requests = asked(&stage);
        let (far, near) = (most(&requests[0]), most(&requests[1]));
        assert!(near < far && near > 2_000 && near <= 6_000, "{far} and then {near}");
        assert_eq!((run(0.1).await, run(0.1).await), (Some(0), Some(6)), "the company: {is_company}");
        assert_eq!(asked(&stage).len(), 3);
    }
}

/// F-0218: what costs nothing crosses no limit, so its answers are as long as without one, also when the limit is
/// used up.
#[tokio::test]
async fn a_free_model_keeps_its_full_answers() {
    let stage = Stage::new([says("One.", 1.0)]).await;
    let server =
        FakeModel::start((0..4).map(|_| finished(json!({"content": "Hi."}), "stop", None))).await.unwrap();
    server.route("/v1/models", Reply::json(json!({"data": [{"id": "qwen4:30b"}]})));
    let run = async |budget: Value, args: &[&str]| {
        let mine = json!({"mine": {"baseUrl": format!("{}/v1", server.url())}});
        settings(&stage, &json!({"budget": budget, "providers": mine}));
        let ended = stage.run(&[&["-p", "go"], args].concat()).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    };
    let free = ["--model", "mine:qwen4:30b"];
    run(json!({}), &free).await;
    run(json!({"dayUsd": 1}), &free).await;
    run(json!({"dayUsd": 1}), &[]).await;
    run(json!({"dayUsd": 1}), &free).await;
    run(json!({"dayUsd": 1, "monthUsd": 1}), &free).await;
    let asked = server.requests().into_iter().filter(|request| request.method == "POST");
    let most: Vec<Value> = asked.map(|request| request.body["max_tokens"].clone()).collect();
    assert!(most.len() == 4 && most.iter().all(|one| *one == most[0]), "{most:?}");
}

/// F-0218: what is shown as spent was spent. A call that still runs is held against the limit and not shown.
#[tokio::test]
async fn a_running_call_is_not_shown_as_spent() {
    let gate = Arc::new(Barrier::new(2));
    let stage = Stage::new([says("One.", 0.07), says("Two.", 0.02).waits_at(&gate)]).await;
    settings(&stage, &json!({"budget": {"dayUsd": 5}}));
    assert_eq!(stage.run(&["-p", "go"]).await.code, Some(0));
    let look = async || {
        while asked(&stage).len() < 2 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let doctor = stage.run(&["doctor"]).await;
        gate.wait().await;
        doctor.stdout
    };
    let (ended, during) = tokio::join!(stage.run(&["-p", "go"]), look());
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(during.contains("$0.07 of $5.00 today, $0.07 this month"), "{during}");
    let doctor = stage.run(&["doctor"]).await;
    assert!(doctor.stdout.contains("$0.09 of $5.00 today, $0.09 this month"), "{}", doctor.stdout);
}

/// F-0218: two sessions at the same moment. The one that asks while the other's call is on its way
/// counts that call too.
#[tokio::test]
async fn sessions_side_by_side_share_the_limit() {
    let stage = Stage::new([says("Hi.", 0.0)]).await;
    // This is about money and not about two first starts at once: what a project keeps is made here.
    assert_eq!(stage.run(&["-p", "hi"]).await.code, Some(0));
    let path = stage.write("a.txt", "a");
    settings(&stage, &json!({"budget": {"monthUsd": 1}}));
    // Both have asked before either gets its answer.
    let gate = Arc::new(Barrier::new(2));
    for _ in 0..2 {
        stage.model.push(reads(&path, 0.6).waits_at(&gate));
    }
    // The first to end may still find room for one more call.
    for _ in 0..2 {
        stage.model.push(says("Done.", 0.0));
    }
    let run = || stage.run(&["-p", "go", "--output-format", "json"]);
    let (one, two) = tokio::join!(run(), run());
    let stopped = [&one, &two].into_iter().filter(|ended| ended.code == Some(6)).count();
    assert!(stopped >= 1, "{}{}", one.stderr, two.stderr);
    let after = stage.run(&["-p", "go"]).await;
    assert_eq!(after.code, Some(6), "{}", after.stderr);
    assert!(after.stderr.contains("for a month is reached: $1.20"), "{}", after.stderr);
}

/// F-0218: what a killed program held is free at once, and not ten minutes later. Five cents are left, and its call
/// may cost nearly all of them.
#[tokio::test]
async fn nobody_waits_for_a_killed_program() {
    let stage = Stage::new([says("One.", 0.95), says("never whole", 0.0).hangs_after(0)]).await;
    settings(&stage, &json!({"budget": {"dayUsd": 1}}));
    assert_eq!(stage.run(&["-p", "go"]).await.code, Some(0));
    let mut killed = stage.command(&["-p", "go"]).spawn().unwrap();
    stage.until_asked(2).await;
    killed.kill().await.unwrap();
    stage.model.push(says("Three.", 0.001));
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "Three."), "{}", ended.stderr);
    assert!(!ended.stderr.contains("this waits"), "{}", ended.stderr);
}

/// F-0218: while a call of another session holds the rest of the day, the screen says what this one waits for. Esc
/// ends the waiting, and when the other one is over it goes on by itself.
#[tokio::test(flavor = "multi_thread")]
async fn the_screen_says_that_it_waits_for_another_session() {
    let gate = Arc::new(Barrier::new(2));
    let stage = Stage::new([says("One.", 0.95), says("Two.", 0.001).waits_at(&gate)]).await;
    settings(&stage, &json!({"budget": {"dayUsd": 1}}));
    assert_eq!(stage.run(&["-p", "go"]).await.code, Some(0));
    let other = stage.command(&["-p", "go"]).spawn().unwrap();
    stage.until_asked(2).await;
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let why = "Only $0.05 of today's $1.00 is left, so this waits for another session's call to end";
    say(&terminal, "wait a bit");
    wait_for_words(&terminal, why);
    terminal.wait_for("Waiting for another call").unwrap();
    terminal.press(Key::Escape).unwrap();
    let screen = terminal.wait_for("Stopped after").unwrap();
    assert!(!screen.contains("Waiting for another call"), "{screen}");
    assert_eq!(asked(&stage).len(), 2, "nothing was sent");

    say(&terminal, "once more");
    terminal.wait_for("Waiting for another call").unwrap();
    stage.model.push(says("Three.", 0.001));
    gate.wait().await;
    terminal.wait_for("Three.").unwrap();
    terminal.wait_until("the row to go", |screen| !screen.contains("Waiting for another call")).unwrap();
    assert_eq!(leave(terminal), 0);
    assert_eq!(ended(other).await.code, Some(0));
}

/// F-0218: a person's limit is lifted in the settings and counts at once. The company's isn't.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_limit_of_ones_own_can_be_lifted() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "the heron\n");
    settings(&stage, &json!({"budget": {"dayUsd": 1}}));
    stage.model.push(reads(&path, 1.5));
    let company = stage.home.path().join("company");
    let more = [("BLINKCODE_TEST_SYSTEM_FOLDER", company.to_str().unwrap())];
    let terminal = open(&stage, &[], &more);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "read it");
    terminal.wait_for("Stopped at the budget").unwrap();
    assert!(terminal.screen().contains("is reached"), "{}", terminal.screen());

    settings(&stage, &json!({"budget": {"dayUsd": 3}}));
    stage.model.push(says("It is about a heron.", 0.5));
    say(&terminal, "go on");
    terminal.wait_for("It is about a heron.").unwrap();
    assert!(asked(&stage)[1].body.to_string().contains("the heron"));

    std::fs::create_dir_all(&company).unwrap();
    std::fs::write(company.join("managed.json"), r#"{"policy": {"spending": {"dayUsd": 1}}}"#).unwrap();
    settings(&stage, &json!({"budget": {"dayUsd": 100}}));
    say(&terminal, "once more");
    terminal.wait_for("Your company set it").unwrap();
    assert_eq!(asked(&stage).len(), 2);
}

/// F-0218: a price nobody knows is said and never counts as nothing. With a limit of the company
/// such a model isn't used.
#[tokio::test]
async fn a_model_without_a_price_is_said_to_be_uncounted() {
    let stage = Stage::new([]).await;
    let base = format!("{}/v1", stage.model.url());
    stage.model.route("/v1/models", Reply::json(json!({"data": []})));
    // One that wants no key would be a server of one's own, which costs nothing.
    let provider = json!({"baseUrl": base, "apiKeyEnv": "HERE_KEY"});
    settings(&stage, &json!({"budget": {"dayUsd": 1}, "providers": {"here": provider}}));
    stage.model.push(finished(json!({"content": "Hi."}), "stop", None));
    let mut command = stage.command(&["-p", "go", "--model", "here:m"]);
    command.env("HERE_KEY", "a-key");
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(ended.stderr.contains("not in the limit for a day: 1 so far today"), "{}", ended.stderr);

    let company = stage.home.path().join("company");
    std::fs::create_dir_all(&company).unwrap();
    std::fs::write(company.join("managed.json"), r#"{"policy": {"spending": {"monthUsd": 50}}}"#).unwrap();
    let as_employee = async |company: &std::path::Path| {
        let mut command = stage.command(&["-p", "go", "--model", "here:m"]);
        command.env("BLINKCODE_TEST_SYSTEM_FOLDER", company).env("HERE_KEY", "a-key");
        stage.end(command, None).await
    };
    let ended = as_employee(&company).await;
    assert_eq!((ended.code, asked(&stage).len()), (Some(6), 1), "{}", ended.stderr);
    assert!(ended.stderr.contains("Nobody knows the price of this model"), "{}", ended.stderr);

    // A price of one's own would make the limit last forever. The company's own word counts.
    let free = json!({"input": 0, "output": 0});
    let named = json!({"m": {"price": free}});
    for own in [
        json!({"models": {"here:m": {"price": free}}, "providers": {"here": provider}}),
        json!({"providers": {"here": {"baseUrl": base, "apiKeyEnv": "HERE_KEY", "models": named}}}),
    ] {
        settings(&stage, &own);
        let ended = as_employee(&company).await;
        assert_eq!((ended.code, asked(&stage).len()), (Some(6), 1), "{}", ended.stderr);
        assert!(ended.stderr.contains("Ignoring your price for here:m"), "{}", ended.stderr);
    }
    let priced = json!({"policy": {"spending": {"monthUsd": 50}}, "models": {"here:m": {"price": free}}});
    std::fs::write(company.join("managed.json"), priced.to_string()).unwrap();
    stage.model.push(finished(json!({"content": "Hi."}), "stop", None));
    let ended = as_employee(&company).await;
    assert_eq!((ended.code, asked(&stage).len()), (Some(0), 2), "{}", ended.stderr);
}

/// A plan's credits pay 3.33 times the provider's price, and they take over when the AI balance is empty. So a limit sets
/// that aside before the call, and not the provider's price.
#[tokio::test]
async fn a_limit_sets_aside_what_credits_pay() {
    let limit = ["-p", "go", "--model", "lab/big", "--max-budget-usd", "0.10"];
    // $5 for a million tokens: $0.10 pay for 20,000, and only for 6,000 by credits.
    let usage = json!({"prompt_tokens": 1_000, "completion_tokens": 10, "cost": 0.025, "credits": 0.1,
        "paid_with": "plan_credits"});
    let look = || {
        Reply::chunks(vec![
            json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "g", "function":
                {"name": "Glob", "arguments": "{\"pattern\": \"*.txt\"}"}}]}, "finish_reason": "tool_calls"}]}),
            json!({"choices": [], "usage": usage}),
        ])
    };
    for (left, first, second) in [
        (json!({"remaining": 20.0, "plan_credits": 100}), 8_000..=8_000, 1..=4_500),
        (json!({"remaining": 0.01, "plan_credits": 100}), 1..=6_000, 1..=4_500),
        (json!({"remaining": 0, "plan_credits": 100}), 1..=6_000, 1..=4_500),
        // It doesn't say who pays, and the first answer does.
        (json!({}), 8_000..=8_000, 1..=4_500),
    ] {
        let stage = Stage::new([look(), Reply::text("Done.")]).await;
        stage.has_models(&[("lab/big", 200_000)]);
        stage.model.route("/api/v1/ai/credits", Reply::json(json!({ "data": left })));
        let ended = stage.run(&limit).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let most = |call: usize| stage.asked()[call]["max_tokens"].as_u64().unwrap();
        assert!(first.contains(&most(0)) && second.contains(&most(1)), "{left}: {} {}", most(0), most(1));
    }
}

/// The most that these calls take when the account pays them one after the other, in the worst order: the balance as
/// long as it can, and then credits at 3.33 times the price.
fn worst(balance: f64, costs: &[f64]) -> f64 {
    let one_first = |at: usize| {
        let mut rest = costs.to_vec();
        let cost = rest.remove(at);
        if cost <= balance {
            cost + worst(balance - cost, &rest)
        } else {
            cost * 10.0 / 3.0 + worst(balance, &rest)
        }
    };
    (0..costs.len()).map(one_first).fold(0.0, f64::max)
}

/// Five agents side by side with $1 in the balance, and each could take $0.50 of it. They don't all count on that.
#[tokio::test]
async fn agents_side_by_side_do_not_count_on_the_same_balance() {
    let gate = Arc::new(Barrier::new(5));
    let prompts = [1, 2, 3, 4, 5].map(|n| format!("Part {n}."));
    let calls: Vec<(&str, &str, Value)> = ["c1", "c2", "c3", "c4", "c5"]
        .into_iter()
        .zip(&prompts)
        .map(|(id, prompt)| (id, "Task", json!({"description": "part", "prompt": prompt})))
        .collect();
    let stage = Stage::new([Reply::tool_calls(&calls), Reply::text("Done.")]).await;
    prompts.iter().for_each(|prompt| stage.model.answer_to(prompt, Reply::text("Ok.").waits_at(&gate)));
    let model = json!({"id": "lab/long", "type": "language", "context_window": 1_000_000, "max_tokens": 100_000,
        "modalities": {"input": ["text"]}, "supported_parameters": ["tools"],
        "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 0.0},
                   {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]});
    stage.model.route("/api/v1/ai/models", Reply::json(json!({ "data": [model] })));
    let left = json!({"data": {"remaining": 1.0, "plan_credits": 1_000}});
    stage.model.route("/api/v1/ai/credits", Reply::json(left));
    let ended = stage.run(&["-p", "go", "--model", "lab/long", "--max-budget-usd", "4"]).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let of_agents = stage.asked().into_iter().filter(|request| last_text(request).contains("Part "));
    let costs: Vec<f64> =
        of_agents.map(|request| request["max_tokens"].as_u64().unwrap() as f64 * 5e-6).collect();
    assert_eq!(costs.len(), 5);
    assert!(worst(1.0, &costs) <= 4.0, "{costs:?} can take {}", worst(1.0, &costs));
}

/// An answer of 100,000 tokens costs $0.30 at the model that is asked and $0.80 at each that stands in. $2 pay for all
/// of it at either price, and for less than 40,000 of the dear one when credits may take over.
struct StandsIn {
    stage: Stage,
    elsewhere: FakeModel,
}

const IN_FULL: u64 = 100_000;
const BY_CREDITS: std::ops::RangeInclusive<u64> = 2_000..=40_000;

impl StandsIn {
    async fn new(left: Value) -> Self {
        let stage = Stage::new([]).await;
        let row = |id: &str, usd: f64| {
            json!({"id": id, "type": "language", "context_window": 1_000_000, "max_tokens": IN_FULL,
                "modalities": {"input": ["text"]}, "supported_parameters": ["tools"],
                "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 0.0},
                           {"unit": "output_token", "per": 1_000_000, "usd": usd}]})
        };
        let models = json!({"data": [row("lab/small", 3.0), row("lab/dear", 8.0)]});
        stage.model.route("/api/v1/ai/models", Reply::json(models));
        stage.model.route("/api/v1/ai/credits", Reply::json(json!({ "data": left })));
        let elsewhere = FakeModel::start([]).await.unwrap();
        let other = json!({"data": [{"id": "dear", "context_length": 1_000_000,
            "top_provider": {"max_completion_tokens": IN_FULL},
            "pricing": {"prompt": "0", "completion": "0.000008"}}]});
        elsewhere.route("/v1/models", Reply::json(other));
        let acme = json!({"baseUrl": format!("{}/v1", elsewhere.url()), "apiKeyEnv": "ACME_KEY"});
        settings(&stage, &json!({"providers": {"acme": acme}}));
        Self { stage, elsewhere }
    }

    async fn run(&self, model: &str, stand_in: &str) -> Ended {
        let args = ["-p", "go", "--max-budget-usd", "2", "--model", model, "--fallback-model", stand_in];
        let mut command = self.stage.command(&args);
        command.env("ACME_KEY", "sk-of-acme");
        self.stage.end(command, None).await
    }
}

fn gone() -> Reply {
    Reply::error(404, json!({"error": {"message": "No such model", "code": "model_not_found"}}))
}

/// How long an answer each call to a model may bring.
fn longest(model: &FakeModel) -> Vec<u64> {
    let requests = model.requests();
    let asked = requests.iter().filter(|request| request.path.ends_with("/chat/completions"));
    let most = |body: &Value| body["max_tokens"].as_u64().or(body["max_completion_tokens"].as_u64()).unwrap();
    asked.map(|request| most(&request.body)).collect()
}

/// The balance pays for the model that was asked, and may not for a dearer one. So credits may take over there, and
/// they pay 3.33 times the price.
#[tokio::test]
async fn a_stand_in_at_blink_sets_aside_what_credits_pay_for_it() {
    for (balance, dear) in [(0.5, BY_CREDITS), (20.0, IN_FULL..=IN_FULL)] {
        let both = StandsIn::new(json!({"remaining": balance, "plan_credits": 100})).await;
        both.stage.model.push(gone());
        both.stage.model.push(Reply::text("Done."));
        let ended = both.run("lab/small", "lab/dear").await;
        assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
        let most = longest(&both.stage.model);
        assert!(most.len() == 2 && most[0] == IN_FULL && dear.contains(&most[1]), "{balance}: {most:?}");
    }
}

/// Credits pay nothing elsewhere, so a stand-in there keeps the whole answer, also where credits pay for the model
/// that was asked.
#[tokio::test]
async fn a_stand_in_with_a_key_of_its_own_knows_no_credits() {
    let both = StandsIn::new(json!({"remaining": 0, "plan_credits": 100})).await;
    both.stage.model.push(gone());
    both.elsewhere.push(Reply::text("Done."));
    let ended = both.run("lab/small", "acme:dear").await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    assert_eq!(longest(&both.elsewhere), [IN_FULL]);
}

/// The session began elsewhere. What the account has left is asked with its own key, before the first call to it.
#[tokio::test]
async fn blink_standing_in_for_another_provider_is_asked_with_its_own_key() {
    let both = StandsIn::new(json!({"remaining": 0.5, "plan_credits": 100})).await;
    both.elsewhere.push(gone());
    both.stage.model.push(Reply::text("Done."));
    let ended = both.run("acme:dear", "blink:lab/dear").await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    assert_eq!(longest(&both.elsewhere), [IN_FULL]);
    let most = longest(&both.stage.model);
    assert!(most.len() == 1 && BY_CREDITS.contains(&most[0]), "{most:?}");
    let requests = both.stage.model.requests();
    let keys: Vec<_> = requests.iter().filter_map(|request| request.header("authorization")).collect();
    assert!(!keys.is_empty() && keys.iter().all(|key| key.ends_with(KEY)), "{keys:?}");
}

/// What a stand-in elsewhere costs doesn't leave the account, so the next call there still counts on all of the balance.
#[tokio::test]
async fn what_a_stand_in_elsewhere_costs_is_not_taken_from_the_balance() {
    let both = StandsIn::new(json!({"remaining": 0.5, "plan_credits": 100})).await;
    both.stage.model.push(gone());
    let part = json!({"description": "part", "prompt": "Part 1."}).to_string();
    let task = json!({"index": 0, "id": "c1", "function": {"name": "Task", "arguments": part}});
    both.elsewhere.push(finished(json!({"tool_calls": [task]}), "tool_calls", Some(0.45)));
    both.elsewhere.push(Reply::text("Done."));
    both.stage.model.answer_to("Part 1.", Reply::text("Ok."));
    let ended = both.run("lab/small", "acme:dear").await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    assert_eq!(longest(&both.stage.model), [IN_FULL, IN_FULL]);
}
