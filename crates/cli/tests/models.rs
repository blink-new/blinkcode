//! Where models come from, what they are sent, and what happens when that fails: the real
//! program and scripted providers.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::time::{Duration, Instant};

use blinkcode_testkit::{FakeModel, RecordedRequest, Reply};
use serde_json::{Value, json};
use support::*;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const STREAM: [&str; 2] = ["--output-format", "stream-json"];

/// What a person writes into their own settings file.
fn settings(stage: &Stage, settings: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
}

/// A provider of its own. Its model list has an answer apart, or it would use up a reply.
async fn provider(replies: impl IntoIterator<Item = Reply>) -> FakeModel {
    let server = FakeModel::start(replies).await.unwrap();
    server.route("/v1/models", Reply::json(json!({"data": []})));
    server
}

/// The requests for an answer in any of the three forms.
fn asked(server: &FakeModel) -> Vec<RecordedRequest> {
    server.requests().into_iter().filter(|request| request.method == "POST").collect()
}

fn chat(delta: Value, finish: Value) -> Value {
    json!({"id": "x", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]})
}

/// Thinks, then reads this file.
fn thinks_and_reads(field: &str, thought: &str, id: &str, path: &str) -> Reply {
    let arguments = json!({"file_path": path}).to_string();
    let call = json!({"index": 0, "id": id, "function": {"name": "Read", "arguments": arguments}});
    Reply::chunks(vec![
        chat(json!({field: thought}), Value::Null),
        chat(json!({"tool_calls": [call]}), Value::Null),
        chat(json!({}), json!("tool_calls")),
    ])
}

/// F-0370: the models of the account, with the one key of the sign-in.
#[tokio::test]
async fn open_models_of_the_account_use_tools() {
    for model in ["deepseek/deepseek-v4.1-flash-1214", "moonshotai/kimi-k3.2-flash", "zai/glm-5.4"] {
        let stage = Stage::new([]).await;
        let path = stage.write("notes.txt", "the word is heron\n");
        stage.model.push(thinks_and_reads("reasoning", "I should look", "c1", path.to_str().unwrap()));
        stage.model.push(Reply::text("It is heron."));
        let ended = stage.run(&["-p", "What is the word?", "--model", model]).await;
        assert_eq!(
            (ended.code, ended.stdout.as_str()),
            (Some(0), "It is heron.\n"),
            "{model}: {}",
            ended.stderr
        );
        let requests = asked(&stage.model);
        assert_eq!(requests.len(), 2);
        for request in &requests {
            assert_eq!(request.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
            assert_eq!(request.body["model"], model);
        }
        assert!(last_text(&requests[1].body).contains("the word is heron"), "{model}");
        assert_eq!(requests[1].body["messages"][2]["reasoning"], "I should look", "{model}");
    }
}

/// F-0371: each provider in its own form, with its own key and never with that of Blink.
#[tokio::test]
async fn providers_are_used_with_your_own_key() {
    let messages = |blocks: Vec<Value>, stop: &str| {
        let mut events = vec![json!({"type": "message_start", "message": {}})];
        for block in blocks {
            events.push(json!({"type": "content_block_start", "index": 0, "content_block": block}));
            events.push(json!({"type": "content_block_stop", "index": 0}));
        }
        events.push(json!({"type": "message_delta", "delta": {"stop_reason": stop}}));
        Reply::chunks(events)
    };
    let responses = |item: Value| {
        Reply::chunks(vec![json!({"type": "response.completed",
            "response": {"status": "completed", "output": [item]}})])
    };
    for (provider, model, variable, path) in [
        ("deepseek", "deepseek-v4.1-flash", "DEEPSEEK_API_KEY", "/v1/chat/completions"),
        ("moonshot", "kimi-k3.2-flash", "MOONSHOT_API_KEY", "/v1/chat/completions"),
        ("zai", "glm-5.4", "ZAI_API_KEY", "/v1/chat/completions"),
        ("anthropic", "claude-opus-5-6", "ANTHROPIC_API_KEY", "/v1/messages"),
        ("openai", "gpt-6.2-sol", "OPENAI_API_KEY", "/v1/responses"),
    ] {
        let stage = Stage::new([]).await;
        let file = stage.write("notes.txt", "the word is heron\n");
        let input = json!({"file_path": file});
        let server = self::provider(match provider {
            "anthropic" => [
                messages(vec![json!({"type": "tool_use", "id": "c1", "name": "Read", "input": input})], "tool_use"),
                messages(vec![json!({"type": "text", "text": "It is heron."})], "end_turn"),
            ],
            "openai" => [
                responses(json!({"type": "function_call", "call_id": "c1", "name": "Read", "arguments": input.to_string()})),
                responses(json!({"type": "message", "content": [{"type": "output_text", "text": "It is heron."}]})),
            ],
            _ => [Reply::tool_calls(&[("c1", "Read", input)]), Reply::text("It is heron.")],
        })
        .await;
        settings(&stage, &json!({"providers": {provider: {"baseUrl": format!("{}/v1", server.url())}}}));
        let named = format!("{provider}:{model}");
        let mut command = stage.command(&["-p", "What is the word?", "--model", &named]);
        command.env(variable, "sk-of-my-own");
        let ended = stage.end(command, None).await;
        assert_eq!(ended.stdout, "It is heron.\n", "{provider}: {}", ended.stderr);
        let requests = asked(&server);
        assert_eq!(requests.len(), 2, "{provider}");
        assert!(requests[1].body.to_string().contains("the word is heron"), "{provider}");
        for request in server.requests() {
            let headers = format!("{:?}", request.headers);
            assert!(headers.contains("sk-of-my-own") && !headers.contains(KEY), "{provider}: {headers}");
        }
        assert!(requests.iter().all(|request| request.path == path && request.body["model"] == model));
        assert!(asked(&stage.model).is_empty(), "{provider}: nothing goes to Blink");
    }
}

/// F-0372: any address, in each of the three protocols, from the settings alone.
#[tokio::test]
async fn any_address_works_from_the_settings() {
    let text = |protocol: &str| match protocol {
        "messages" => Reply::chunks(vec![
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": "Here."}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
        ]),
        "responses" => Reply::chunks(vec![
            json!({"type": "response.output_text.delta", "output_index": 0, "delta": "Here."}),
            json!({"type": "response.completed", "response": {"status": "completed"}}),
        ]),
        _ => Reply::text("Here."),
    };
    for (protocol, path) in
        [("chat", "/v1/chat/completions"), ("messages", "/v1/messages"), ("responses", "/v1/responses")]
    {
        let stage = Stage::new([]).await;
        let server = provider([text(protocol)]).await;
        let base = format!("{}/v1", server.url());
        settings(
            &stage,
            &json!({"providers": {"corp": {"baseUrl": base, "protocol": protocol, "headers": {"X-Team": "birds"}}}}),
        );
        let mut command = stage.command(&["-p", "go", "--model", "corp:our-model"]);
        // Nobody is signed in to anything.
        command.env_remove("BLINK_API_KEY");
        let ended = stage.end(command, None).await;
        assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Here.\n"), "{protocol}: {}", ended.stderr);
        let request = &asked(&server)[0];
        assert_eq!((request.path.as_str(), request.header("x-team")), (path, Some("birds")));
        assert_eq!((&request.body["model"], request.header("authorization")), (&json!("our-model"), None));
    }
}

/// F-0372: what the entry of a provider says about its models counts, and the provider hears its own
/// name for them. What can't be used is named at the start.
#[tokio::test]
async fn a_provider_describes_its_models() {
    let stage = Stage::new([]).await;
    let usage = json!({"prompt_tokens": 1_000_000, "completion_tokens": 100_000});
    let answer = || {
        Reply::chunks(vec![
            json!({"id": "x", "choices": [{"index": 0, "delta": {"content": "Hi."}, "finish_reason": "stop"}]}),
            json!({"id": "x", "choices": [], "usage": usage}),
        ])
    };
    let server = provider([answer(), answer()]).await;
    let models = json!({
        "quick": {"id": "org/quick-v2", "contextWindow": 2_000_000, "maxOutputTokens": 777,
            "price": {"input": 1, "output": 10}, "extraFields": {"top_k": 5}, "efforts": ["off", "low", "high"], "name": "The quick one"},
        "plain": {},
    });
    // `cmd` prints quotes as they are, and a shell takes them away.
    let turn = r#"{"X-Turn":"nine"}"#;
    let helper = if cfg!(windows) { format!("echo {turn}") } else { format!("echo '{turn}'") };
    let corp = json!({"baseUrl": format!("{}/v1", server.url()), "keyHeader": "x-corp-key", "apiKeyEnv": "CORP_KEY",
        "listModels": false, "extraFields": {"tier": "slow", "messages": []}, "models": models, "query": {"api-version": "7"},
        "headersHelper": helper, "compatibility": {"maxTokensField": "max_completion_tokens", "flavour": 3}});
    settings(
        &stage,
        &json!({"providers": {"corp": corp, "nowhere": {"models": ["a"]}}, "models": {"corp:quick": {"temperature": 0.5}}}),
    );
    let run = async |args: &[&str]| {
        let mut command = stage.command(args);
        command.env("CORP_KEY", "sk-of-my-own").env_remove("BLINK_API_KEY");
        stage.end(command, None).await
    };
    let ended =
        run(&["-p", "go", "--model", "corp:quick", "--effort", "xhigh", "--output-format", "json"]).await;
    assert_eq!(ended.code, Some(0), "{}\n{}", ended.stdout, ended.stderr);
    assert_eq!(ended.result()["total_cost_usd"], 2.0, "a dollar in, a dollar out");
    for said in [
        "`compatibility` of the provider `corp`: `flavour`",
        "`corp` can't set messages",
        "Missing provider URL for `nowhere`",
    ] {
        assert!(ended.stderr.contains(said), "{said} in {}", ended.stderr);
    }
    assert_eq!(run(&["-p", "go", "--model", "corp:plain"]).await.code, Some(0));

    let requests = server.requests();
    assert!(requests.iter().all(|request| request.method == "POST"), "nobody asks for its models");
    let (quick, plain) = (&requests[0], &requests[1]);
    assert_eq!((quick.header("x-corp-key"), quick.header("authorization")), (Some("sk-of-my-own"), None));
    assert_eq!((&quick.body["model"], &plain.body["model"]), (&json!("org/quick-v2"), &json!("plain")));
    assert_eq!((&quick.body["max_completion_tokens"], &quick.body["top_k"]), (&json!(777), &json!(5)));
    assert_eq!((&quick.body["temperature"], plain.body.get("top_k")), (&json!(0.5), None));
    assert_eq!((&quick.body["reasoning_effort"], plain.body.get("reasoning_effort")), (&json!("high"), None));
    for request in [quick, plain] {
        assert!(request.path.ends_with("?api-version=7"), "{}", request.path);
        assert_eq!(request.header("x-turn"), Some("nine"));
        assert!(request.body["tier"] == "slow" && !request.body["messages"].as_array().unwrap().is_empty());
    }

    let list = run(&["models", "--json"]).await;
    for name in ["corp:quick", "corp:plain"] {
        assert!(list.stdout.contains(&format!("\"{name}\"")), "{name} in {}", list.stdout);
    }
    assert!(
        list.stdout.contains("The quick one") && !list.stdout.contains("org/quick-v2"),
        "{}",
        list.stdout
    );
    let ended = run(&["-p", "go", "--model", "nowhere:a"]).await;
    assert!(
        ended.code == Some(2) && ended.stderr.contains("Set `baseUrl` in your provider settings"),
        "{}",
        ended.stderr
    );
}

/// A proxy such as CLIProxyAPI lists 131 models by name alone, those for pictures and videos among them. Whoever names
/// some in the settings means these, and how much one can read is known from the model of that name at Blink.
#[tokio::test]
async fn of_a_long_list_only_those_that_were_named_are_offered() {
    let stage = Stage::new([]).await;
    stage.has_models(&[("anthropic/claude-opus-5.6", 1_000_000)]);
    let ids = ["claude-opus-5-6", "grok-9", "mine", "gpt-image-2", "grok-imagine-video"];
    let list = ids.map(|id| json!({"id": id, "object": "model", "owned_by": "x"}));
    let server = provider([]).await;
    server.route("/v1/models", Reply::json(json!({"data": list})));
    let listed = async |lists: Value| {
        let mut hub = json!({"baseUrl": format!("{}/v1", server.url()), "apiKeyEnv": "HUB_KEY"});
        hub.as_object_mut().unwrap().extend(lists.as_object().unwrap().clone());
        settings(&stage, &json!({"providers": {"hub": hub}}));
        let mut command = stage.command(&["models"]);
        command.env("HUB_KEY", "sk-of-the-hub");
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let hubs = ended.stdout.lines().filter_map(|line| line.strip_prefix("hub:"));
        hubs.map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>()
    };
    let (opus, grok, mine) = ("claude-opus-5-6 about 1M no price", "grok-9 ? no price", "mine ? no price");
    assert_eq!(listed(json!({})).await, [opus, grok, mine]);
    let named = json!({"claude-opus-5-6": {}, "mine": {"contextWindow": 32_000}});
    let sized = "mine 32k no price";
    assert_eq!(listed(json!({"models": named})).await, [opus, sized]);
    assert_eq!(listed(json!({"models": named, "listModels": true})).await, [grok, opus, sized]);
    // The answer of before lies on the disk, and nobody wants it.
    let before = server.requests().len();
    assert_eq!(listed(json!({"models": named, "listModels": false})).await, [opus, sized]);
    assert_eq!(server.requests().len(), before, "and nobody is asked");
}

/// GPT models write with `apply_patch`, which can do both: `Edit` alone lets them change files and make none.
#[tokio::test]
async fn a_gpt_model_may_do_what_the_named_tools_may() {
    let stage = Stage::new([]).await;
    let server = provider([]).await;
    settings(&stage, &json!({"providers": {"corp": {"baseUrl": format!("{}/v1", server.url())}}}));
    for (tools, makes) in
        [("Write,Read", true), ("Edit,Read", false), ("Edit,Write", true), ("apply_patch", true)]
    {
        let patch = "*** Begin Patch\n*** Add File: new.txt\n+new\n*** End Patch";
        server.push(Reply::tool_calls(&[("p", "apply_patch", json!({"patch": patch}))]));
        server.push(Reply::text("Good."));
        let args =
            ["-p", "go", "--model", "corp:gpt-6-luna", "--tools", tools, "--permission-mode", "accept-edits"];
        let ended = stage.run(&args).await;
        assert_eq!(ended.code, Some(0), "{tools}: {}", ended.stderr);
        let file = stage.project.path().join("new.txt");
        assert_eq!(file.exists(), makes, "{tools}: {}", ended.stderr);
        std::fs::remove_file(file).ok();
    }
}

/// F-0011: `blinkcode login corp` was a sign-in that nothing used.
#[tokio::test]
async fn a_key_saved_for_an_address_of_ones_own_is_used_there() {
    let stage = Stage::new([]).await;
    // It is asked once whether the key works, and says what is missing.
    let needs = Reply::error(400, json!({"error": {"message": "messages is required"}}));
    let server = provider([needs, Reply::text("one"), Reply::text("two")]).await;
    for path in ["/v1/responses", "/v1/messages", "/anthropic/v1/messages", "/model/info"] {
        server.route(path, Reply::error(404, json!({})));
    }
    settings(&stage, &json!({"providers": {"corp": {"baseUrl": format!("{}/v1", server.url())}}}));
    let saved = stage.run_with_stdin(&["login", "corp", "--with-key", "--in-file"], "sk-of-the-corp").await;
    assert_eq!(saved.code, Some(0), "{}", saved.stderr);
    let run = async || stage.run(&["-p", "go", "--model", "corp:our-model"]).await;
    assert_eq!(run().await.stdout, "one\n");
    assert_eq!(stage.run(&["logout", "corp"]).await.code, Some(0));
    assert_eq!(run().await.stdout, "two\n", "without a key it goes on without one");
    let requests = asked(&server);
    let keys: Vec<_> = requests.iter().map(|request| request.header("authorization")).collect();
    assert_eq!(keys[keys.len() - 2..], [Some("Bearer sk-of-the-corp"), None]);
}

/// No command can see the data folder, so the file for keys lies there. It was beside the settings.
#[tokio::test]
async fn saved_keys_move_to_the_data_folder_at_the_next_start() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    let server = provider([Reply::text("one")]).await;
    settings(&stage, &json!({"providers": {"corp": {"baseUrl": format!("{}/v1", server.url())}}}));
    let home = stage.home.path().join("blinkcode");
    let (old, new) = (home.join("provider-keys.json"), home.join("data/provider-keys.json"));
    std::fs::write(&old, r#"{"corp": "sk-old-place", "both": "sk-older"}"#).unwrap();
    std::fs::create_dir_all(home.join("data")).unwrap();
    std::fs::write(&new, r#"{"both": "sk-newer"}"#).unwrap();
    // Any session moves it, also one that needs none of these keys.
    assert_eq!(stage.run(&["-p", "hi"]).await.code, Some(0));
    assert!(!old.exists());
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&new).unwrap()).unwrap();
    assert_eq!(kept, json!({"corp": "sk-old-place", "both": "sk-newer"}));
    assert_eq!(stage.run(&["-p", "go", "--model", "corp:our-model"]).await.stdout, "one\n");
    assert_eq!(asked(&server)[0].header("authorization"), Some("Bearer sk-old-place"));

    // What can't be read stays, and it is said.
    std::fs::write(&old, "{ half of it").unwrap();
    stage.model.push(Reply::text("Hi."));
    let ended = stage.run(&["-p", "hi"]).await;
    assert_eq!((ended.code, old.exists()), (Some(0), true));
    assert!(ended.stderr.contains("Couldn't move saved keys"), "{}", ended.stderr);
}

/// F-0382, MODEL-138: DeepSeek refuses a request in which one answer lacks its thinking.
#[tokio::test]
async fn thinking_goes_back_over_ten_calls_and_a_resume() {
    let stage = Stage::new([]).await;
    let path = stage.write("notes.txt", "heron\n");
    let path = path.to_str().unwrap();
    let server = provider([]).await;
    for step in 0..10 {
        server.push(thinks_and_reads(
            "reasoning_content",
            &format!("thought {step}"),
            &format!("c{step}"),
            path,
        ));
    }
    server.push(Reply::text("Done."));
    server.push(Reply::text("Again."));
    let url = format!("{}/v1", server.url());
    settings(&stage, &json!({"providers": {"deepseek": {"baseUrl": url}, "corp": {"baseUrl": url}}}));
    let run = async |args: &[&str]| {
        let mut command = stage.command(args);
        command.env("DEEPSEEK_API_KEY", "sk-of-my-own");
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    };
    let model = ["--model", "deepseek:deepseek-v4.1-flash"];
    run(&[&["-p", "go", "--session-id", "thinking"], &model[..]].concat()).await;
    run(&[&["-p", "more", "--resume", "thinking"], &model[..]].concat()).await;
    let requests = asked(&server);
    assert_eq!(requests.len(), 12);
    for (at, request) in requests.iter().enumerate() {
        let messages = request.body["messages"].as_array().unwrap();
        let answers: Vec<&Value> = messages.iter().filter(|message| message["role"] == "assistant").collect();
        assert_eq!(answers.len(), at);
        for (step, answer) in answers.iter().enumerate() {
            let thought = if step < 10 { format!("thought {step}") } else { String::new() };
            assert_eq!(answer["reasoning_content"], thought, "request {at}, answer {step}");
        }
    }

    // Another provider never sees what this one thought.
    server.push(Reply::text("Here."));
    run(&["-p", "and now", "--resume", "thinking", "--model", "corp:other"]).await;
    let last = asked(&server).pop().unwrap().body.to_string();
    assert!(last.contains("and now") && !last.contains("thought "), "{last}");
}

/// F-0383, MODEL-001. How many pieces the program sees is up to the machine; that the text comes
/// before the end is proved by `words_are_there_before_the_answer_ends`.
#[tokio::test]
async fn text_is_the_same_however_the_network_cuts_it() {
    let text = "Grüße, 銀行送金 です, مرحبا بالعالم, नमस्ते, สวัสดี, 🧑\u{200d}💻👍🏽 e\u{301}.";
    let args = [&["-p", "go", "--include-partial-messages"], &STREAM[..]].concat();
    for size in [1, 2, 3, 5, 7] {
        let stage = Stage::new([Reply::text(text).split_every(size)]).await;
        let ended = stage.run(&args).await;
        let pieces: Vec<String> = ended
            .lines()
            .iter()
            .filter(|line| line["type"] == "text_delta")
            .map(|line| line["text"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(pieces.concat(), text, "in pieces of {size}");
        assert_eq!(ended.result()["result"], text);
    }
}

/// F-0383: a person reads the first words while the model still writes the last. The server
/// writes on only when they were read, so on any machine this ends in no other way.
#[tokio::test]
async fn words_are_there_before_the_answer_ends() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (was_read, wait) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut wait = wait.clone();
            tokio::spawn(async move {
                let mut request = vec![0; 1 << 20];
                let size = stream.read(&mut request).await.unwrap_or(0);
                if !request[..size].starts_with(b"POST") {
                    return;
                }
                let piece =
                    |text: &str, end: Value| format!("data: {}\n\n", chat(json!({"content": text}), end));
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                let first = format!("{head}{}", piece("First words", Value::Null));
                stream.write_all(first.as_bytes()).await.ok();
                if wait.wait_for(|read| *read).await.is_ok() {
                    stream.write_all(piece(", last words.", json!("stop")).as_bytes()).await.ok();
                }
                stream.shutdown().await.ok();
                // Closing with part of the request unread can take back what was just sent.
                while stream.read(&mut request).await.is_ok_and(|size| size > 0) {}
            });
        }
    });
    let stage = Stage::new([]).await;
    settings(&stage, &json!({"providers": {"corp": {"baseUrl": url}}}));
    let args = [&["-p", "go", "--model", "corp:m", "--include-partial-messages"], &STREAM[..]].concat();
    let mut child = stage.command(&args).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let read = async {
        let mut text = String::new();
        while let Some(line) = lines.next_line().await.unwrap() {
            let line: Value = serde_json::from_str(&line).unwrap();
            if line["type"] == "text_delta" {
                text += line["text"].as_str().unwrap();
                was_read.send_replace(true);
            }
        }
        text
    };
    let text = tokio::time::timeout(HANGS, read).await.expect("the first words come first");
    assert_eq!(text, "First words, last words.");
}

/// F-0385, MODEL-240: a provider that fails twice, and says how long to wait.
#[tokio::test]
async fn a_failed_request_is_sent_again_after_the_wait_it_asks_for() {
    let error = |status, message: &str| Reply::error(status, json!({"error": {"message": message}}));
    let stage = Stage::new([
        error(503, "Overloaded"),
        error(429, "Slow down").with_header("retry-after", "2"),
        Reply::text("Here."),
    ])
    .await;
    let started = Instant::now();
    let ended = stage.run(&[&["-p", "go"], &STREAM[..]].concat()).await;
    assert_eq!((ended.code, &ended.result()["result"]), (Some(0), &json!("Here.")));
    let waits: Vec<Value> = ended.lines().into_iter().filter(|line| line["type"] == "retrying").collect();
    assert_eq!(waits.len(), 2);
    assert!(waits[0]["reason"].as_str().unwrap().starts_with("Overloaded"), "{waits:?}");
    assert!(waits[1]["reason"].as_str().unwrap().starts_with("Slow down"), "{waits:?}");
    assert!(waits[1]["delay_ms"].as_u64().unwrap() >= 2_000);
    assert!(waits.iter().all(|wait| wait["max_attempts"].as_u64() >= Some(10)), "{waits:?}");
    assert!(started.elapsed() >= Duration::from_secs(2));
    let bodies: Vec<Value> = asked(&stage.model).into_iter().map(|request| request.body).collect();
    assert_eq!(bodies.len(), 3);
    assert!(bodies.iter().all(|body| *body == bodies[0]));
}

/// F-0388, MODEL-049: the edit would show if it ran twice.
#[tokio::test]
async fn a_call_runs_once_though_its_stream_was_cut() {
    let stage = Stage::new([]).await;
    let path = stage.write("count.txt", "1\n");
    let edit = [("c1", "Edit", json!({"file_path": path, "old_string": "1", "new_string": "11"}))];
    let read = Reply::tool_calls(&[("c0", "Read", json!({"file_path": path}))]);
    stage.model.push(read);
    // The call is whole, and the line breaks before the answer ends.
    stage.model.push(Reply::tool_calls(&edit).cut_after(2));
    stage.model.push(Reply::tool_calls(&edit));
    stage.model.push(Reply::text("Done."));
    let args = [&["-p", "go", "--permission-mode", "bypass"], &STREAM[..]].concat();
    let ended = stage.run(&args).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(stage.read("count.txt"), "11\n");
    let count = |kind: &str| ended.lines().iter().filter(|line| line["type"] == kind).count();
    assert_eq!((count("retrying"), count("tool_started")), (1, 2));
    assert_eq!(asked(&stage.model).len(), 4);
}

/// The first failure a person is told of, and whether it is tried again. Then the run is ended:
/// eleven tries take minutes, and how long one takes to fail is up to the system.
async fn first_failure(stage: &Stage, args: &[&str]) -> (bool, String) {
    let mut child = stage.command(&[args, &STREAM[..]].concat()).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let find = async {
        while let Some(line) = lines.next_line().await.unwrap() {
            let line: Value = serde_json::from_str(&line).unwrap();
            match line["type"].as_str() {
                Some("retrying") => return (true, line["reason"].as_str().unwrap().to_owned()),
                Some("result") => return (false, line["error"]["message"].as_str().unwrap().to_owned()),
                _ => {}
            }
        }
        panic!("the run ended without a word");
    };
    tokio::time::timeout(HANGS, find).await.expect("a failure is told")
}

/// F-0391: what happened, who it was, and what to do next.
#[tokio::test]
async fn each_failure_says_what_to_do_next() {
    let mut told: Vec<String> = Vec::new();
    for (status, code, words, next) in [
        (400, "invalid_request_error", "Odd field", "report this as a Blink Code bug"),
        (400, "context_length_exceeded", "Too many tokens", "/compact"),
        (401, "invalid_api_key", "Unknown key", "blinkcode login"),
        (402, "insufficient_quota", "No money left", "Add funds"),
        (402, "key_limit_reached", "The key is used up", "Only a workspace owner"),
        (403, "CONTENT_POLICY_BLOCKED", "Not allowed", "/undo"),
        (403, "key_model_not_allowed", "Not this model", "whoever issued it"),
        (404, "model_not_found", "No such model", "/model"),
        (413, "PAYLOAD_TOO_LARGE", "Too large", "/compact"),
        (429, "rate_limited", "Too many requests", "Wait a moment"),
        (500, "server_error", "It fell over", "The problem is at Blink"),
        (503, "SERVER_BUSY", "Busy", "Another model may work"),
        (529, "overloaded_error", "Overloaded", "The problem is at Blink"),
    ] {
        let stage = Stage::new([]).await;
        let reply = Reply::error(status, json!({"error": {"message": words, "code": code}}));
        stage.model.route("/api/v1/ai/chat/completions", reply);
        let (retried, message) = first_failure(&stage, &["-p", "go"]).await;
        assert_eq!(retried, matches!(status, 429 | 500..), "{status} {code}: {message}");
        assert!(message.starts_with(words) && message.contains("Blink, "), "{message}");
        assert!(message.contains(&status.to_string()) && message.contains(next), "{message}");
        told.push(message);
    }
    told.sort();
    told.dedup();
    assert_eq!(told.len(), 13, "each has its own");

    // And when it is the network.
    let stage = Stage::new([]).await;
    settings(&stage, &json!({"providers": {"corp": {"baseUrl": "http://127.0.0.1:9/v1"}}}));
    let (retried, message) = first_failure(&stage, &["-p", "go", "--model", "corp:m"]).await;
    let line = "Nothing is responding at http://127.0.0.1:9/v1/chat/completions. Is the server running?";
    assert!(retried && message.contains(line), "{message}");
}

/// F-0394, MODEL-210: twenty steps, and each request begins with all of the one before.
#[tokio::test]
async fn the_start_of_every_request_stays_the_same() {
    let stage = Stage::new([]).await;
    let path = stage.write("notes.txt", "heron\n");
    for step in 0..19 {
        stage.model.push(Reply::tool_calls(&[(&format!("c{step}"), "Read", json!({"file_path": path}))]));
    }
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let bodies: Vec<String> = asked(&stage.model).iter().map(|request| request.body.to_string()).collect();
    assert_eq!(bodies.len(), 20);
    for pair in bodies.windows(2) {
        let same = pair[0].bytes().zip(pair[1].bytes()).take_while(|(a, b)| a == b).count();
        // All of the messages; only the limit behind them may differ.
        let messages = pair[0].rfind(']').unwrap();
        assert!(same >= messages, "they part after {same} of {messages} bytes");
        assert!(same * 10 > pair[1].len() * 9, "{same} of {}", pair[1].len());
    }
}

/// F-0362, MODEL-155: the word each provider knows, in the place where it wants it.
#[tokio::test]
async fn effort_is_told_in_the_words_of_the_provider() {
    let messages = Reply::chunks(vec![
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": "a"}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
    ]);
    let responses = Reply::chunks(vec![
        json!({"type": "response.output_text.delta", "output_index": 0, "delta": "a"}),
        json!({"type": "response.completed", "response": {"status": "completed"}}),
    ]);
    type Case<'a> = (&'a str, &'a str, Reply, &'a str, &'a str, Option<&'a str>);
    let cases: Vec<Case> = vec![
        ("deepseek", "deepseek-v4.1-flash", Reply::text("a"), "/reasoning_effort", "high", Some("uses high")),
        ("zai", "glm-5.4", Reply::text("a"), "/reasoning_effort", "low", Some("uses low")),
        ("moonshot", "kimi-k3.2-flash", Reply::text("a"), "/reasoning_effort", "medium", None),
        ("anthropic", "claude-opus-5-6", messages, "/output_config/effort", "medium", None),
        ("openai", "gpt-6.2-sol", responses, "/reasoning/effort", "medium", None),
    ];
    for (name, model, reply, place, word, told) in cases {
        let stage = Stage::new([]).await;
        let server = provider([reply]).await;
        settings(&stage, &json!({"providers": {name: {"baseUrl": format!("{}/v1", server.url())}}}));
        let named = format!("{name}:{model}");
        let args = [&["-p", "go", "--effort", "medium", "--model", &named], &STREAM[..]];
        let mut command = stage.command(&args.concat());
        command.env(format!("{}_API_KEY", name.to_uppercase()), "sk-of-my-own");
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{name}: {}", ended.stderr);
        let body = &asked(&server)[0].body;
        assert_eq!(body.pointer(place), Some(&json!(word)), "{name}: {body}");
        let notice = ended.lines().into_iter().find(|line| line["type"] == "notice");
        let notice = notice.map(|line| line["text"].as_str().unwrap().to_owned());
        assert_eq!(notice.is_some(), told.is_some(), "{name}: {notice:?}");
        assert!(told.is_none_or(|words| notice.unwrap().contains(words)), "{name}");
    }
}

/// F-0389, MODEL-251, MODEL-252, MODEL-253: the next one of the list answers, and the first is
/// asked again with the next prompt.
#[tokio::test]
async fn the_next_model_of_the_list_stands_in() {
    let busy = || Reply::error(529, json!({"error": {"message": "Overloaded", "code": "overloaded_error"}}));
    let answered = |text: &str| {
        Reply::chunks(vec![json!({"model": "our-model",
            "choices": [{"index": 0, "delta": {"content": text}, "finish_reason": "stop"}]})])
    };
    let stage = Stage::new([busy(), busy(), busy(), Reply::text("The first again.")]).await;
    let path = stage.write("notes.txt", "heron\n");
    let call = Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]);
    let other = provider([call, answered("From the second.")]).await;
    let list = json!(["corp:our-model"]);
    let base = format!("{}/v1", other.url());
    settings(&stage, &json!({"fallbackModels": list, "providers": {"corp": {"baseUrl": base}}}));
    let ended = stage.run(&[&["-p", "go", "--session-id", "fallback"], &STREAM[..]].concat()).await;
    assert_eq!(ended.result()["result"], "From the second.", "{}", ended.stderr);
    assert_eq!((asked(&stage.model).len(), asked(&other).len()), (3, 2), "it stays with the second");
    let told = format!("{MODEL} was asked, and our-model answered.");
    assert!(ended.lines().iter().any(|line| line["text"] == told), "{}", ended.stdout);
    // What it took stands under its own name, and nothing under the one that only refused.
    let booked: Vec<Value> =
        ended.lines().into_iter().filter(|line| line["type"] == "usage_updated").collect();
    assert!(!booked.is_empty() && booked.iter().all(|line| line["model"] == "corp:our-model"), "{booked:?}");
    let by_model: Vec<String> = ended.result()["modelUsage"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(by_model, ["corp:our-model"]);
    for request in asked(&other) {
        assert_eq!(request.body["model"], "our-model");
        assert!(!format!("{:?}", request.headers).contains(KEY));
    }
    let prompts = |request: &RecordedRequest| request.body.to_string().matches("\"user\"").count();
    assert_eq!(prompts(&asked(&other)[1]), 1, "the prompt is there once");

    let ended = stage.run(&["-p", "and now?", "--resume", "fallback"]).await;
    assert_eq!(ended.stdout, "The first again.\n", "{}", ended.stderr);
}

/// In a session of another provider a model of Blink has `blink:` before its name, also where its usage is booked.
/// Without that it would be one of the other provider's.
#[tokio::test]
async fn a_stand_in_of_blink_keeps_its_whole_name() {
    let stage = Stage::new([Reply::text("From Blink.")]).await;
    let other = provider([]).await;
    other.route(
        "/v1/chat/completions",
        Reply::error(404, json!({"error": {"code": "model_not_found", "message": "No such model"}})),
    );
    settings(&stage, &json!({"providers": {"corp": {"baseUrl": format!("{}/v1", other.url())}}}));
    let args = ["-p", "go", "--model", "corp:our-model", "--fallback-model", MODEL];
    let ended = stage.run(&[&args, &STREAM[..]].concat()).await;
    assert_eq!(ended.result()["result"], "From Blink.", "{}", ended.stderr);
    let booked = ended.lines().into_iter().find(|line| line["type"] == "usage_updated").unwrap();
    assert_eq!((&booked["model"], &booked["provider"]), (&json!(format!("blink:{MODEL}")), &json!("blink")));
}

/// F-0389: an agent gets the stand-in too, and the one that started it keeps its own model.
#[tokio::test]
async fn agents_have_the_same_stand_in() {
    let busy = || Reply::error(529, json!({"error": {"message": "Overloaded", "code": "overloaded_error"}}));
    let task = json!({"description": "look", "prompt": "Look around", "subagent_type": "general"});
    let start = Reply::tool_calls(&[("c1", "Task", task)]);
    let stage = Stage::new([start, busy(), busy(), busy(), Reply::text("It saw a heron.")]).await;
    let other = provider([Reply::text("A heron.")]).await;
    settings(&stage, &json!({"providers": {"corp": {"baseUrl": format!("{}/v1", other.url())}}}));
    let args = ["-p", "go", "--fallback-model", "corp:our-model", "--permission-mode", "bypass"];
    let ended = stage.run(&args).await;
    assert_eq!(ended.stdout, "It saw a heron.\n", "{}", ended.stderr);
    let of_the_agent = asked(&other);
    assert_eq!(of_the_agent.len(), 1);
    assert!(of_the_agent[0].body.to_string().contains("Look around"));
    assert!(last_text(&asked(&stage.model)[4].body).contains("A heron."));
}

/// F-0389, MODEL-226: a model that isn't there is not asked twice. MODEL-254: neither is one
/// that has no room.
#[tokio::test]
async fn a_missing_model_is_replaced_at_once() {
    let gone = Reply::error(404, json!({"error": {"message": "No such model", "code": "model_not_found"}}));
    let stage = Stage::new([gone.clone()]).await;
    let small = provider([]).await;
    let other = provider([Reply::text("Here.")]).await;
    let of = |server: &FakeModel| json!({"baseUrl": format!("{}/v1", server.url())});
    settings(&stage, &json!({"providers": {"small": of(&small), "corp": of(&other)}}));
    // What is known about a model comes from the last start.
    let cache = stage.home.path().join("blinkcode/data/cache");
    std::fs::create_dir_all(&cache).unwrap();
    let list = json!({"version": 1, "fetched": 4_000_000_000_u64, "models": [{"id": "tiny", "context_window": 1_000}]});
    std::fs::write(cache.join("models-small.json"), list.to_string()).unwrap();
    let ended = stage.run(&["-p", "go", "--fallback-model", "small:tiny,corp:our-model"]).await;
    assert_eq!(ended.stdout, "Here.\n", "{}", ended.stderr);
    assert_eq!((asked(&stage.model).len(), asked(&small).len(), asked(&other).len()), (1, 0, 1));

    // Without a list the refusal is told, and a key that is missing holds nobody up.
    stage.model.push(gone);
    let ended = stage.run(&["-p", "go", "--fallback-model", "openai:gpt-6.2-sol"]).await;
    assert_eq!(ended.code, Some(1));
    assert!(ended.stderr.contains("openai:gpt-6.2-sol can't stand in"), "{}", ended.stderr);
    assert!(ended.stderr.contains("No such model"), "{}", ended.stderr);
}

/// F-0390, MODEL-192: the length is refused, the conversation gets shorter, and the task goes on.
#[tokio::test]
async fn a_request_that_is_too_long_is_made_shorter() {
    let stage = Stage::new([]).await;
    for name in ["one.txt", "two.txt", "three.txt"] {
        let path = stage.write(name, &format!("{name} has a long line of words\n").repeat(600));
        stage.model.push(Reply::tool_calls(&[(name, "Read", json!({"file_path": path}))]));
    }
    let message = "This model's maximum context length is 16384 tokens. However, you requested 30000 tokens";
    stage.model.push(Reply::error(400, json!({"error": {"message": message}})));
    // One may go to the summary, and one is the answer.
    stage.model.push(Reply::text("All three were read."));
    stage.model.push(Reply::text("All three were read."));
    let ended = stage.run(&["-p", "Read all three files"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "All three were read.\n"), "{}", ended.stderr);
    let bodies: Vec<String> = asked(&stage.model).iter().map(|request| request.body.to_string()).collect();
    let (refused, last) = (&bodies[3], bodies.last().unwrap());
    assert!(bodies.len() > 4 && last.len() * 2 < refused.len(), "{} after {}", last.len(), refused.len());
    assert!(last.contains("Read all three files"), "the person's words stay");
}
