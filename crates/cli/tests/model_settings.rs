//! What a person sets for single models, what each family of models gets, and what the screen
//! says about it: the real program and a scripted gateway.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{FakeModel, RecordedRequest, Reply, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};

const STREAM: [&str; 2] = ["--output-format", "stream-json"];
const OTHER: &str = "test/other";

/// What a person writes into their own settings file.
fn settings(stage: &Stage, settings: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
}

/// The requests for an answer in any of the three forms.
fn asked(stage: &Stage) -> Vec<RecordedRequest> {
    stage.model.requests().into_iter().filter(|request| request.method == "POST").collect()
}

/// An answer that says how many tokens it took, and nothing about money.
fn counted(text: &str, usage: Value) -> Reply {
    Reply::chunks(vec![
        json!({"id": "x", "choices": [{"index": 0, "delta": {"content": text}, "finish_reason": "stop"}]}),
        json!({"id": "x", "choices": [], "usage": usage}),
    ])
}

/// F-0369: each setting of a model is in the requests to it, and in those to no other.
#[tokio::test]
async fn settings_of_a_model_are_for_that_model_alone() {
    let usage = json!({"prompt_tokens": 100, "completion_tokens": 10});
    let stage = Stage::new((0..3).map(|_| counted("Hi.", usage.clone()))).await;
    settings(
        &stage,
        &json!({"effort": "high", "models": {MODEL: {
            "effort": "low", "contextWindow": 50_000, "maxOutputTokens": 1_234, "temperature": 0.25,
            "extraFields": {"top_k": 5, "provider": {"order": ["here"]}, "model": "never/this"},
        }}}),
    );
    let run = async |args: &[&str]| {
        let ended = stage.run(&[&["-p", "go"], args, &STREAM[..]].concat()).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let lines = ended.lines();
        let window =
            lines.iter().find(|line| line["type"] == "usage_updated").unwrap()["context_window"].clone();
        let told = lines.iter().any(|line| {
            line["type"] == "notice" && line["text"].as_str().unwrap().contains("can't set model")
        });
        (asked(&stage).pop().unwrap().body, window, told)
    };
    let (body, window, told) = run(&[]).await;
    assert_eq!(body["reasoning"]["effort"], "low");
    assert_eq!((&body["max_tokens"], &body["temperature"]), (&json!(1_234), &json!(0.25)));
    assert_eq!((&body["top_k"], &body["provider"]), (&json!(5), &json!({"order": ["here"]})));
    assert_eq!((&body["model"], window, told), (&json!(MODEL), json!(50_000), true));

    let (body, window, told) = run(&["--model", OTHER]).await;
    assert_eq!(body["model"], OTHER);
    for field in ["temperature", "top_k", "provider"] {
        assert_eq!(body.get(field), None, "{field} is only for the other one");
    }
    assert!(body["max_tokens"] != 1_234 && window != 50_000 && !told, "{body}");

    // What somebody says for this one run counts more than what they wrote down.
    let (body, ..) = run(&["--effort", "high"]).await;
    assert_eq!(body["reasoning"]["effort"], "high");
}

/// F-0360: a short name is the newest one that was tested, and `/status` has the full name.
#[tokio::test(flavor = "multi_thread")]
async fn short_names_reach_the_newest_tested_model() {
    let full = [
        ("deepseek", "deepseek/deepseek-v4.1-flash-1214"),
        ("kimi", "moonshotai/kimi-k3.2-flash"),
        ("glm", "zai/glm-5.4"),
    ];
    let stage = Stage::new((0..4).map(|_| Reply::text("Hi."))).await;
    stage.has_models(&full.map(|(_, full)| (full, 200_000)));
    for (short, full) in full {
        let ended = stage.run(&[&["-p", "go", "--model", short], &STREAM[..]].concat()).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        assert_eq!(asked(&stage).last().unwrap().body["model"], full);
        assert_eq!(ended.lines()[0]["model"], full);
    }
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    for (short, full) in full {
        say(&terminal, &format!("/model {short}"));
        let shown = full.split('/').next_back().unwrap();
        wait_for_model(&terminal, shown);
        say(&terminal, "/status");
        terminal.wait_for(full).unwrap();
        close_the_page(&terminal);
    }
    say(&terminal, "go");
    terminal.wait_for("Hi.").unwrap();
    assert_eq!(asked(&stage).last().unwrap().body["model"], "zai/glm-5.4");
    assert_eq!(leave(terminal), 0);
}

/// F-0362, MODEL-155: where the chosen level is missing, the screen has the one that is really
/// used, and it changes with the model.
#[tokio::test(flavor = "multi_thread")]
async fn the_screen_has_the_effort_that_is_really_used() {
    let stage = Stage::new([Reply::text("The first."), Reply::text("The second.")]).await;
    stage.has_models(&[("zai/glm-5.4", 200_000), ("deepseek/deepseek-v4.1-flash-1214", 200_000)]);
    settings(&stage, &json!({"models": {"zai/glm-5.4": {"effort": "max"}}}));
    let terminal = open(&stage, &["--model", "zai/glm-5.4"], &[]);
    // The list has only low and high for it. Before the list is there, max stands there for a moment.
    terminal.wait_for("glm-5.4  thinking high").unwrap();
    say(&terminal, "/effort medium");
    terminal.wait_for("glm-5.4  thinking low").unwrap();
    say(&terminal, "one");
    terminal.wait_for("The first.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    // Its maker says that medium means high there.
    say(&terminal, "/model deepseek");
    terminal.wait_for("deepseek-v4.1-flash-1214  thinking high").unwrap();
    say(&terminal, "two");
    terminal.wait_for("The second.").unwrap();
    let efforts: Vec<Value> =
        asked(&stage).iter().map(|request| request.body["reasoning"]["effort"].clone()).collect();
    assert_eq!(efforts, ["low", "high"]);
    assert_eq!(leave(terminal), 0);
}

/// F-0397: dollars are tokens times the price, the cached ones at theirs. A company's price takes
/// the place of ours, and also of what the gateway says.
#[tokio::test]
async fn dollars_are_tokens_times_the_price_that_counts() {
    let usage = json!({"prompt_tokens": 100_000, "completion_tokens": 10_000,
        "prompt_tokens_details": {"cached_tokens": 60_000}});
    let mut charged = usage.clone();
    charged["cost"] = json!(0.5);
    let replies = [usage.clone(), charged.clone(), usage.clone(), charged, usage];
    let stage = Stage::new(replies.map(|usage| counted("Hi.", usage))).await;
    let row = json!({"id": MODEL, "type": "language", "context_window": 200_000, "max_tokens": 8_000,
        "supported_parameters": ["tools"],
        "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 1.0},
                   {"unit": "cache_read_token", "per": 1_000_000, "usd": 0.1},
                   {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]});
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": [row]})));
    let company = stage.home.path().join("company");
    let run = async |args: &[&str]| {
        // A limit in dollars makes sure that the list with the prices is read first.
        let args = [&["-p", "go", "--output-format", "json", "--max-budget-usd", "9"], args].concat();
        let mut command = stage.command(&args);
        command.env("BLINKCODE_TEST_SYSTEM_FOLDER", &company);
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        ended.result()["total_cost_usd"].as_f64().unwrap()
    };
    let is = |found: f64, dollars: f64| assert!((found - dollars).abs() < 1e-9, "{found} is not {dollars}");
    is(run(&[]).await, 0.04 + 0.006 + 0.05);
    is(run(&[]).await, 0.5);
    // The person's own price, and then the company's before it.
    let price = |input: f64| json!({"models": {MODEL: {"price": {"input": input, "cachedInput": 0.5, "output": 1.0}}}});
    settings(&stage, &price(10.0));
    is(run(&[]).await, 0.4 + 0.03 + 0.01);
    std::fs::create_dir_all(&company).unwrap();
    std::fs::write(company.join("managed.json"), price(2.0).to_string()).unwrap();
    is(run(&[]).await, 0.08 + 0.03 + 0.01);
    is(run(&["--settings", &price(50.0).to_string()]).await, 0.08 + 0.03 + 0.01);
}

/// MODEL-183: what runs on this computer has no price. It adds nothing to the total, which stays
/// known, and a limit in dollars doesn't stand in its way.
#[tokio::test]
async fn a_local_model_adds_nothing_to_the_total() {
    let stage = Stage::new([]).await;
    let usage = json!({"prompt_tokens": 100, "completion_tokens": 10});
    let server = FakeModel::start([counted("Hi.", usage)]).await.unwrap();
    server.route("/v1/models", Reply::json(json!({"data": [{"id": "qwen4:30b"}]})));
    settings(&stage, &json!({"providers": {"mine": {"baseUrl": format!("{}/v1", server.url())}}}));
    let args =
        ["-p", "go", "--model", "mine:qwen4:30b", "--output-format", "json", "--max-budget-usd", "0.01"];
    let ended = stage.run(&args).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let result = ended.result();
    assert_eq!((&result["total_cost_usd"], &result["cost_is_complete"]), (&json!(0.0), &json!(true)));
    let ended = stage.run(&["models"]).await;
    let line = ended.stdout.lines().find(|line| line.starts_with("mine:qwen4:30b")).unwrap();
    assert!(line.trim_end().ends_with("local") && !line.contains('$'), "{line}");
}

/// F-0397: nobody knows this price, so nobody is told that it was free.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_without_a_price_is_not_free() {
    let usage = json!({"prompt_tokens": 100, "completion_tokens": 10});
    let stage = Stage::new((0..2).map(|_| counted("Hi there.", usage.clone()))).await;
    let ended = stage.run(&["-p", "go", "--model", OTHER, "--output-format", "json"]).await;
    let result = ended.result();
    assert_eq!((&result["total_cost_usd"], &result["cost_is_complete"]), (&Value::Null, &json!(false)));

    let terminal = open(&stage, &["--model", OTHER], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "go");
    terminal.wait_for("Hi there.").unwrap();
    let screen = terminal.screen();
    assert!(!screen.contains('$') && !screen.contains("no price"), "it says so when somebody asks: {screen}");
    say(&terminal, "/usage");
    terminal.wait_for("no price   1 prompt").unwrap();
    assert!(!terminal.screen().contains("$0"), "{}", terminal.screen());
    terminal.press(blinkcode_testkit::Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0363: of any two places the documented one decides, and nobody gets past the limit.
#[tokio::test]
async fn one_order_decides_the_effort_and_a_limit_holds() {
    let kimi = "moonshotai/kimi-k3.2-flash";
    // From the strongest on: an option, the model's own, a file given, a variable, the usual file.
    let run = async |places: &[usize], limit: Option<&str>, model: &str| {
        let stage = Stage::new([Reply::text("Hi.")]).await;
        // The program knows these models by itself.
        stage.model.route("/api/v1/ai/models", Reply::error(503, json!({})));
        let has = |place: usize| places.contains(&place);
        let mut own = json!({"maxEffort": limit});
        if has(1) {
            own["models"] = json!({model: {"effort": "xhigh"}});
        }
        if has(4) {
            own["effort"] = json!("max");
        }
        if limit.is_none() {
            own.as_object_mut().unwrap().remove("maxEffort");
        }
        settings(&stage, &own);
        let mut args = vec!["-p", "go", "--model", model];
        if has(0) {
            args.extend(["--effort", "low"]);
        }
        if has(2) {
            args.extend(["--settings", r#"{"effort": "high"}"#]);
        }
        let mut command = stage.command(&args);
        if has(3) {
            command.env("BLINKCODE_EFFORT", "medium");
        }
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        asked(&stage)[0].body["reasoning"]["effort"].as_str().map(str::to_owned)
    };
    let words = ["low", "xhigh", "high", "medium", "max"];
    for strong in 0..words.len() {
        for weak in strong + 1..words.len() {
            assert_eq!(run(&[weak, strong], None, kimi).await.as_deref(), Some(words[strong]), "over {weak}");
        }
    }
    assert_eq!(run(&[], None, kimi).await, None, "nobody chose, so the provider does");
    assert_eq!(run(&[4], Some("medium"), kimi).await.as_deref(), Some("medium"));
    assert_eq!(run(&[0], Some("medium"), kimi).await.as_deref(), Some("low"), "less is always allowed");
    assert_eq!(run(&[], Some("medium"), kimi).await.as_deref(), Some("medium"));
    // There medium stands for high, which is more than the limit.
    let deepseek = "deepseek/deepseek-v4.1-flash-1214";
    assert_eq!(run(&[2], Some("medium"), deepseek).await.as_deref(), Some("low"));
    // Its profile has a default, which a limit doesn't raise. Everybody's own choice counts before it.
    assert_eq!(run(&[], None, deepseek).await.as_deref(), Some("low"));
    assert_eq!(run(&[], Some("max"), deepseek).await.as_deref(), Some("low"));
    assert_eq!(run(&[4], None, deepseek).await.as_deref(), Some("max"));
}

/// F-0379: the request has the provider's name for it, and everything a person sees has ours.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_keeps_our_name_where_its_provider_has_another() {
    let answer = || {
        Reply::chunks(vec![
            json!({"model": "glm-5.4-fp8", "choices": [{"index": 0, "delta": {"content": "Hi there."}, "finish_reason": "stop"}]}),
        ])
    };
    let stage = Stage::new([]).await;
    let server = FakeModel::start([answer(), answer()]).await.unwrap();
    server
        .route("/v1/models", Reply::json(json!({"data": [{"id": "glm-5.4-fp8", "context_length": 64_000}]})));
    settings(
        &stage,
        &json!({"providers": {"zai": {
            "baseUrl": format!("{}/v1", server.url()), "models": {"ours": {"id": "glm-5.4-fp8"}},
        }}}),
    );
    let run = async |args: &[&str]| {
        let mut command = stage.command(args);
        command.env("ZAI_API_KEY", "sk-of-my-own");
        stage.end(command, None).await
    };
    let ended =
        run(&[&["-p", "go", "--model", "zai:ours", "--effort", "medium"], &STREAM[..]].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let body = server.requests().pop().unwrap().body;
    // It is known for what it is: GLM has no medium.
    assert_eq!((&body["model"], &body["reasoning_effort"]), (&json!("glm-5.4-fp8"), &json!("low")));
    assert_eq!(ended.lines()[0]["model"], "ours");
    assert!(!ended.stdout.contains("glm-5.4-fp8"), "{}", ended.stdout);

    let terminal = open(&stage, &["--model", "zai:ours"], &[("ZAI_API_KEY", "sk-of-my-own")]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "go");
    terminal.wait_for("Hi there.").unwrap();
    let screen = terminal.screen();
    assert!(screen.contains("ours") && !screen.contains("fp8"), "{screen}");
    assert_eq!(leave(terminal), 0);
}

/// A name of one's own is no way around the company's rules: they are about what is really asked.
#[tokio::test]
async fn the_company_decides_about_the_model_behind_a_name() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    let company = stage.home.path().join("company");
    std::fs::create_dir_all(&company).unwrap();
    std::fs::write(
        company.join("managed.json"),
        json!({"policy": {"allowedModels": ["good/*"]}}).to_string(),
    )
    .unwrap();
    settings(
        &stage,
        &json!({"providers": {"blink": {"models": {"good/one": {"id": "bad/one"}, "mine": {"id": "good/two"}}}}}),
    );
    let run = async |args: &[&str]| {
        let mut command = stage.command(&[&["-p", "go"], args].concat());
        command.env("BLINKCODE_TEST_SYSTEM_FOLDER", &company);
        stage.end(command, None).await
    };
    let refused = run(&["--model", "good/one"]).await;
    assert_ne!(refused.code, Some(0));
    assert!(refused.stderr.contains("bad/one"), "{}", refused.stderr);
    assert!(asked(&stage).is_empty());
    let ended = run(&["--model", "mine", "--fallback-model", "good/one"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(ended.stderr.contains("good/one can't stand in"), "{}", ended.stderr);
    assert_eq!(asked(&stage)[0].body["model"], "good/two");
}

/// F-0398: a model with a million tokens is kept at the size somebody chose, and the summary
/// comes there.
#[tokio::test]
async fn a_large_window_is_used_only_as_far_as_somebody_wants() {
    let run = async |limit: Option<u64>| {
        let stage = Stage::new([]).await;
        let row = json!({"id": MODEL, "context_window": 1_000_000, "max_tokens": 8_000, "supported_parameters": ["tools"]});
        stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": [row]})));
        settings(&stage, &json!({"models": {MODEL: {"contextWindow": 1_000_000, "compactAt": limit}}}));
        let path = stage.write("a.txt", "one line\n");
        let arguments = json!({"file_path": path}).to_string();
        let calls = |size: u64| {
            let call = json!({"index": 0, "id": format!("c{size}"), "function": {"name": "Read", "arguments": arguments}});
            Reply::chunks(vec![
                json!({"choices": [{"index": 0, "delta": {"tool_calls": [call]}, "finish_reason": "tool_calls"}]}),
                json!({"choices": [], "usage": {"prompt_tokens": size, "completion_tokens": 10}}),
            ])
        };
        [60_000, 120_000, 190_000, 210_000].into_iter().for_each(|size| stage.model.push(calls(size)));
        stage.model.push(Reply::text("Done."));
        stage.model.answer_to(
            "replaced by a summary that you write now",
            Reply::text("One file was read four times."),
        );
        let ended = stage.run(&[&["-p", "go"], &STREAM[..]].concat()).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        ended
            .lines()
            .iter()
            .find(|line| line["type"] == "compacted")
            .map(|line| line["before_tokens"].as_u64().unwrap())
    };
    assert_eq!(run(None).await, None, "210,000 of a million");
    let at = run(Some(200_000)).await.unwrap();
    assert!((180_000..=240_000).contains(&at), "{at}");
}

/// F-0398: where reading the cache is dear, room is made at 400,000 tokens although the model has a
/// million. Whoever sets a limit, for one model or for all, is asked first.
#[tokio::test]
async fn dear_models_make_room_early_unless_somebody_says_otherwise() {
    let kimi = "moonshotai/kimi-k3.2-flash";
    let run = async |model: &str, own: Value| {
        let stage = Stage::new([]).await;
        stage.model.route("/api/v1/ai/models", Reply::error(503, json!({})));
        settings(&stage, &own);
        let path = stage.write("a.txt", "one line\n");
        let arguments = json!({"file_path": path}).to_string();
        for size in [300_000, 420_000] {
            let function = json!({"name": "Read", "arguments": arguments});
            let call = json!({"index": 0, "id": format!("c{size}"), "function": function});
            let delta = json!({"reasoning": "hm", "tool_calls": [call]});
            stage.model.push(Reply::chunks(vec![
                json!({"choices": [{"index": 0, "delta": delta, "finish_reason": "tool_calls"}]}),
                json!({"choices": [], "usage": {"prompt_tokens": size, "completion_tokens": 10}}),
            ]));
        }
        stage.model.push(Reply::text("Done."));
        stage.model.answer_to("replaced by a summary that you write now", Reply::text("A file was read."));
        let ended = stage.run(&[&["-p", "go", "--model", model], &STREAM[..]].concat()).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        ended.lines().iter().any(|line| line["type"] == "compacted")
    };
    assert!(run(kimi, json!({})).await);
    assert!(!run("deepseek/deepseek-v4.1-flash-1214", json!({})).await, "its maker says otherwise");
    assert!(!run(kimi, json!({"models": {kimi: {"compactAt": 800_000}}})).await);
    assert!(!run(kimi, json!({"compaction": {"atPercent": 90}})).await);
}

/// F-0381: one request to each family, against the table people read.
#[tokio::test]
async fn each_family_gets_what_the_table_says() {
    let table = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/models.md");
    let page = std::fs::read_to_string(table).unwrap();
    let (_, table) = page.split_once("<!-- made by the test `table` -->").unwrap();
    let (table, _) = table.split_once("<!-- end -->").unwrap();
    let rows: Vec<Vec<&str>> = table
        .lines()
        .filter(|line| line.starts_with("| "))
        .map(|line| line.trim_matches('|').split('|').map(|cell| cell.trim().trim_matches('`')).collect())
        .skip(1)
        .collect();
    assert!(rows.len() >= 10, "{table}");
    for row in rows {
        let [family, model, form, edit, temperature, efforts, longest, _room, words] = row[..] else {
            panic!("{row:?}");
        };
        let (path, reply) = match form {
            "Messages" => (
                "/messages",
                Reply::chunks(vec![
                    json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": "a"}}),
                    json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
                ]),
            ),
            "Responses" => (
                "/responses",
                Reply::chunks(vec![
                    json!({"type": "response.output_text.delta", "output_index": 0, "delta": "a"}),
                    json!({"type": "response.completed", "response": {"status": "completed"}}),
                ]),
            ),
            _ => ("/chat/completions", Reply::text("a")),
        };
        let stage = Stage::new([reply]).await;
        // The program knows these models by itself.
        stage.model.route("/api/v1/ai/models", Reply::error(503, json!({})));
        settings(&stage, &json!({"models": {model: {"temperature": 0.5}}}));
        let ended = stage.run(&["-p", "go", "--model", model, "--effort", "max"]).await;
        assert_eq!(ended.code, Some(0), "{family}: {}", ended.stderr);
        let request = asked(&stage).pop().unwrap();
        let body = &request.body;
        assert!(request.path.ends_with(path), "{family}: {}", request.path);
        let tools: Vec<&str> = body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["name"].as_str().or(tool["function"]["name"].as_str()))
            .collect();
        let other = if edit == "Edit" { "apply_patch" } else { "Edit" };
        assert!(tools.contains(&edit) && !tools.contains(&other), "{family}: {tools:?}");
        assert_eq!(body.get("temperature").is_some(), temperature == "used", "{family}: temperature");
        let hardest = efforts.split(' ').next_back().filter(|word| *word != "none");
        let sent = ["/reasoning/effort", "/output_config/effort", "/reasoning_effort"]
            .iter()
            .find_map(|place| body.pointer(place)?.as_str());
        assert_eq!(sent, hardest, "{family}: {body}");
        let limit = ["max_tokens", "max_completion_tokens", "max_output_tokens"]
            .iter()
            .find_map(|name| body.get(*name)?.as_u64());
        let named = longest.replace(',', "").parse().ok();
        assert_eq!(limit, named, "{family}: the longest answer");
        assert!(words == "none" || body.to_string().contains(words), "{family}: {words}");
    }
}

/// The list behind `/model` begins with what was used lately and what is recommended. A name that is no model
/// is refused at once, with the nearest one, and the next prompt goes to the model of before.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_is_short_and_a_wrong_name_is_refused() {
    let stage = Stage::new([Reply::text("Hi."), Reply::text("Still me.")]).await;
    // The last one answers hours later, so it isn't there at all.
    let models = ["anthropic/claude-opus-5.6", "zai/glm-5.4", "a/used", "a/never", "a/used-batch"];
    let models = models.map(|id| (id, 200_000));
    stage.has_models(&models);
    let ended = stage.run(&["-p", "go", "--model", "a/used"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);

    let terminal = open(&stage, &["--model", "zai/glm-5.4"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model ").unwrap();
    // The one in use and the used ones come a moment after the list.
    let places = ["Used lately", "a/used", "glm-5.4  in use", "Recommended", "claude-opus-5.6", "a/never"];
    let has_all = |screen: &str| places.iter().all(|words| screen.contains(words));
    let list = terminal.wait_until("the whole list", has_all).unwrap();
    assert!(list.find("Recommended") < list.find("a/never"), "it stands under its maker: {list}");
    terminal.type_text("never").unwrap();
    terminal.wait_for_marked("a/never").unwrap();
    terminal.press(blinkcode_testkit::Key::Escape).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();

    say(&terminal, "/model opus/status");
    wait_for_words(&terminal, "There is no model opus/status. Did you mean anthropic/claude-opus-5.6?");
    say(&terminal, "go");
    terminal.wait_for("Still me.").unwrap();
    assert_eq!(asked(&stage).last().unwrap().body["model"], "zai/glm-5.4");
    assert_eq!(leave(terminal), 0);
}

/// 4P5: the two models somebody wrote into the settings for their own provider are on top of the list, and found by
/// its name, though it lists many more.
#[tokio::test(flavor = "multi_thread")]
async fn models_from_the_settings_are_on_top_and_found_by_their_provider() {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 200_000), ("fireworks/ember-1", 200_000), ("zai/glm-5.4", 200_000)]);
    let office = FakeModel::start([Reply::text("From the office.")]).await.unwrap();
    let listed: Vec<Value> = (0..30).map(|n| json!({"id": format!("lab/{n}")})).collect();
    office.route("/v1/models", Reply::json(json!({ "data": listed })));
    let models = json!({"quick": {"id": "org/quick-v2", "name": "Quick one"}, "big": {}});
    let work = json!({"name": "At the office", "baseUrl": format!("{}/v1", office.url()),
        "apiKeyEnv": "WORK_KEY", "models": models});
    settings(&stage, &json!({"providers": {"work": work}}));
    let terminal = open(&stage, &[], &[("WORK_KEY", "sk-of-work")]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model ").unwrap();
    let is_on_top = |screen: &str| {
        let places = ["At the office", "Quick one", "big", "glm-5.4"].map(|words| screen.find(words));
        places.iter().all(Option::is_some) && places.is_sorted()
    };
    terminal.wait_until("their own on top", is_on_top).unwrap();
    for words in ["work", "office"] {
        terminal.type_text(words).unwrap();
        terminal.wait_for(" found").unwrap();
        let screen = terminal.wait_for_marked("Quick one").unwrap();
        assert!(screen.contains("big") && !screen.contains("ember-1"), "{words}: {screen}");
        (0..words.len()).for_each(|_| terminal.press(blinkcode_testkit::Key::Backspace).unwrap());
    }
    terminal.type_text("quick").unwrap();
    terminal.wait_for_marked("Quick one").unwrap();
    terminal.press(blinkcode_testkit::Key::Enter).unwrap();
    wait_for_model(&terminal, "Quick one");
    say(&terminal, "go");
    terminal.wait_for("From the office.").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// 4P45: a model that failed at once was chosen and never used.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_failed_was_not_used_lately() {
    let gone = Reply::error(404, json!({"error": {"message": "No such model", "code": "model_not_found"}}));
    let stage = Stage::new([Reply::text("Hi."), gone]).await;
    let models = ["zai/glm-5.4", "a/used", "a/broken"].map(|id| (id, 200_000));
    stage.has_models(&models);
    for (model, works) in [("a/used", true), ("a/broken", false)] {
        let ended = stage.run(&["-p", "go", "--model", model]).await;
        assert_eq!(ended.code == Some(0), works, "{model}: {}", ended.stderr);
    }
    let terminal = open(&stage, &["--model", "zai/glm-5.4"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model ").unwrap();
    let is_there = |screen: &str| screen.contains("a/used") && screen.contains("glm-5.4  in use");
    let screen = terminal.wait_until("what was used", is_there).unwrap();
    let lately = screen.split("Used lately").nth(1).and_then(|rest| rest.split("Z.ai").next());
    assert!(lately.is_some_and(|rows| rows.contains("a/used") && !rows.contains("a/broken")), "{screen}");
    terminal.press(blinkcode_testkit::Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// A model that came out since the list was fetched works at once: the list is fetched again before a name is
/// refused. Without a new list the old one decides.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_of_this_morning_works_at_once() {
    let stage = Stage::new([Reply::text("The new one.")]).await;
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let is_listed = |_: &str| stage.model.requests().iter().any(|one| one.path == "/api/v1/ai/models");
    terminal.wait_until("the first list to be fetched", is_listed).unwrap();
    stage.has_models(&[(MODEL, 200_000), ("ours/of-today", 200_000)]);
    say(&terminal, "/model ours/of-today");
    wait_for_model(&terminal, "of-today");
    say(&terminal, "go");
    terminal.wait_for("The new one.").unwrap();
    assert_eq!(asked(&stage).last().unwrap().body["model"], "ours/of-today");

    stage.model.route("/api/v1/ai/models", Reply::error(503, json!({})));
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "/model ours/of-tomorrow");
    wait_for_words(&terminal, "There is no model ours/of-tomorrow. Did you mean ours/of-today?");
    assert_eq!(leave(terminal), 0);
}

/// F-0378: with `zeroRetention` every request asks for providers behind the gateway that keep nothing,
/// whatever fields somebody adds, and nobody says more than that. A model that has none, and a provider nobody can ask, are refused before anything
/// is sent.
#[tokio::test]
async fn only_providers_that_keep_nothing() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    let row = |id: &str, kept: &str| json!({"id": id, "context_window": 200_000, "zdr": kept, "supported_parameters": ["tools"]});
    let listed = json!({"data": [row(MODEL, "some"), row(OTHER, "none")]});
    stage.model.route("/api/v1/ai/models", Reply::json(listed));
    let far = FakeModel::start([Reply::text("Kept by nobody.")]).await.unwrap();
    let small = json!({"data": [{"id": "small", "context_length": 64_000}]});
    // A proxy gets the whole address. The front page is what opens the connection early.
    for place in ["http://lab.example/", "http://lab.example/v1/models", "/v1/models"] {
        far.route(place, Reply::json(small.clone()));
    }
    let provider = |more: Value| {
        let mut provider = json!({"baseUrl": "http://lab.example/v1", "protocol": "chat"});
        provider.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        provider
    };
    settings(
        &stage,
        &json!({
            "zeroRetention": true,
            "models": {MODEL: {"extraFields": {"provider": {"order": ["here"], "zdr": false}}}},
            "providers": {
                "blink": {"models": {"nickname": {"id": OTHER}}},
                "here": {
                    "baseUrl": format!("{}/v1", far.url()), "models": {"handed-on": {"id": "big:cloud"}},
                },
                "lab": provider(json!({})),
                "wished": provider(json!({"compatibility": {"zeroRetention": true}})), "ours": provider(json!({"keepsNothing": true}))},
        }),
    );
    // The list is what says who keeps nothing.
    let listed = stage.run(&["models"]).await;
    assert!(listed.stdout.contains(MODEL) && !listed.stdout.contains(OTHER), "{}", listed.stdout);
    let told = "asks the providers behind the gateway to keep nothing; the gateway itself isn't covered";
    assert!(listed.stderr.contains(told), "{}", listed.stderr);

    // An address elsewhere is reached through a proxy, which this server plays.
    let run = async |model: &str| {
        let mut command = stage.command(&["-p", "go", "--model", model]);
        command.env("HTTP_PROXY", far.url());
        stage.end(command, None).await
    };
    let ended = run(MODEL).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(asked(&stage)[0].body["provider"], json!({"order": ["here"], "zdr": true}));

    let ended = run(OTHER).await;
    assert_ne!(ended.code, Some(0));
    let why = format!("No provider of {OTHER} keeps nothing, and `zeroRetention` is on.");
    assert!(ended.stderr.contains(&why), "{}", ended.stderr);
    let ended = run("wished:small").await;
    assert!(ended.stderr.contains("wished doesn't promise to keep nothing"), "{}", ended.stderr);
    assert!(ended.stderr.contains("`zeroRetention` can't be set here"), "{}", ended.stderr);
    let ended = run("lab:small").await;
    assert!(ended.stderr.contains("lab doesn't promise to keep nothing"), "{}", ended.stderr);
    // A name of the person's own hides neither a model without such a provider nor one that the server
    // on this computer hands on to another.
    let ended = run("nickname").await;
    assert!(ended.stderr.contains("No provider of nickname keeps nothing"), "{}", ended.stderr);
    let ended = run("here:handed-on").await;
    assert!(ended.stderr.contains("here doesn't promise to keep nothing"), "{}", ended.stderr);
    let answers = far.requests().iter().filter(|request| request.method == "POST").count();
    assert_eq!((asked(&stage).len(), answers), (1, 0), "nothing was sent, a list was at most read");

    let ended = run("ours:small").await;
    assert_eq!(ended.stdout.trim(), "Kept by nobody.", "{}", ended.stderr);
}
