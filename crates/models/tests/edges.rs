//! Servers that are full, slow, small or odd, and what the client makes of them.
#![allow(clippy::unwrap_used)]

mod support;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use blinkcode_api::{ModelClient, ModelError};
use blinkcode_models::{Client, ClientOptions, Endpoint, Format, Key, ModelInfo, Own, Prices, Rates};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{
    FinishReason, Masker, Message, ModelRequest, Part, Role, Secret, ToolCall, ToolContent, ToolResult,
    ToolSpec,
};
use blinkcode_testkit::{FakeModel, Reply};
use futures_util::StreamExt;
use serde_json::{Value, json};
use support::Answer;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};

fn preset(id: &str, url: &str) -> Endpoint {
    let mut endpoint = Endpoint::preset(id).unwrap().with_key(Secret::new("sk-test-of-nobody"));
    endpoint.base_url = format!("{url}/v1");
    endpoint.urls.clear();
    endpoint.models_url = None;
    endpoint
}

fn client(endpoint: Endpoint) -> Client {
    Client::new(endpoint, Net::new(Settings::default()), ClientOptions::default())
}

fn request(model: &str, messages: Vec<Message>) -> ModelRequest {
    ModelRequest {
        model: model.into(),
        conversation: Some("talk-1".into()),
        system: "Be good.".into(),
        messages: messages.into_iter().map(Into::into).collect(),
        tools: vec![ToolSpec {
            name: "Read".into(),
            description: "Reads a file".into(),
            input_schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
        }],
        effort: None,
        temperature: None,
        max_output_tokens: None,
        output_schema: None,
    }
}

fn hello(model: &str) -> ModelRequest {
    request(model, vec![Message::user("hi")])
}

async fn ask(client: &Client, request: ModelRequest) -> Result<Answer, ModelError> {
    let mut stream = client.stream(request).await?;
    let mut answer = Answer::default();
    while let Some(event) = stream.next().await {
        answer.push(&event?);
    }
    Ok(answer)
}

fn refusal(status: u16, message: &str) -> Reply {
    Reply::error(status, json!({"error": {"message": message}}))
}

/// MODEL-174: a model that is still loading is worth a wait, one that isn't there is not.
#[tokio::test]
async fn a_model_that_loads_and_one_that_is_not_there() {
    let server = FakeModel::start([
        refusal(503, "Loading model"),
        refusal(404, "model 'qwen4:30b' not found, try pulling it first"),
    ])
    .await
    .unwrap();
    let client = client(preset("llamacpp", server.url()));
    let loading = ask(&client, hello("qwen4:30b")).await.unwrap_err();
    assert!(loading.may_retry() && loading.to_string().starts_with("Loading model"), "{loading}");
    let missing = ask(&client, hello("qwen4:30b")).await.unwrap_err();
    assert!(!missing.may_retry(), "{missing}");
    assert!(missing.to_string().contains("'qwen4:30b' not found, try pulling it"), "{missing}");
    assert_eq!(server.requests().len(), 2);
}

/// MODEL-181: said before anything is sent where it is known, and else after one request.
#[tokio::test]
async fn a_model_without_tools_is_named_with_models_that_have_them() {
    let server =
        FakeModel::start([refusal(400, "registry.ollama.ai/library/gemma:2b does not support tools")])
            .await
            .unwrap();
    let mut endpoint = preset("blink", server.url());
    endpoint.id = "blink".into();
    let blink = client(endpoint);
    let error = ask(&blink, hello("gemma:2b")).await.unwrap_err();
    assert!(!error.may_retry(), "{error}");
    let text = error.to_string();
    assert!(text.starts_with("gemma:2b can't use tools") && text.contains("These can: "), "{text}");
    assert!(blink.catalog().list().iter().any(|model| text.contains(&model.id)), "{text}");

    blink.catalog().define(ModelInfo { id: "a/chatty".into(), tools: Some(false), ..ModelInfo::default() });
    let error = ask(&blink, hello("a/chatty")).await.unwrap_err();
    assert!(error.to_string().starts_with("a/chatty can't use tools"), "{error}");
    assert_eq!(server.requests().len(), 1, "that one was never sent");
}

/// MODEL-179: the same request would only fail the same way again, so the model gets to read
/// what it wrote.
#[tokio::test]
async fn a_call_the_server_could_not_read_becomes_words_of_the_model() {
    let broken = r#"error parsing tool call: raw='{"cmd": "ls -la', err=unexpected end of JSON input"#;
    let server = FakeModel::start([refusal(500, broken), refusal(500, "out of memory")]).await.unwrap();
    let client = client(preset("ollama", server.url()));
    let answer = ask(&client, hello("qwen4:30b")).await.unwrap();
    assert_eq!(answer.finish_reason(), Some(FinishReason::Stop));
    assert_eq!(answer.into_message().plain_text(), "<tool_call>\n{\"cmd\": \"ls -la");
    assert!(ask(&client, hello("qwen4:30b")).await.unwrap_err().may_retry(), "any other failure stays one");
}

/// MODEL-065
#[tokio::test]
async fn a_large_request_that_took_too_long_names_its_size() {
    let server = FakeModel::start([refusal(408, "Timeout"), refusal(408, "Timeout")]).await.unwrap();
    let client = client(preset("blink", server.url()));
    let picture = Part::Image { media_type: "image/png".into(), data: "A".repeat(5_000_000) };
    let large = Message { role: Role::User, parts: vec![picture] };
    let error = ask(&client, request("m", vec![large])).await.unwrap_err();
    assert!(error.may_retry() && error.to_string().contains("The request has 5 MB"), "{error}");
    let error = ask(&client, hello("m")).await.unwrap_err();
    assert!(error.may_retry() && !error.to_string().contains("MB"), "{error}");
}

/// MODEL-178: nothing here depends on forcing a call, which some models refuse while they think.
#[tokio::test]
async fn no_request_forces_a_call() {
    let server = FakeModel::start([]).await.unwrap();
    server.route("/v1/chat/completions", Reply::text("a"));
    for path in ["/v1/responses", "/v1/messages"] {
        server.route(path, Reply::recorded("data: {\"type\":\"nothing\"}\n\n"));
    }
    for (id, format) in
        [("blink", Format::Chat), ("openai", Format::Responses), ("anthropic", Format::Messages)]
    {
        let mut endpoint = preset(id, server.url());
        endpoint.formats = vec![format];
        let mut request = hello("m");
        request.output_schema = Some(json!({"type": "object", "properties": {"a": {"type": "string"}}}));
        // Two of the three answers say nothing. The request is what counts.
        ask(&client(endpoint), request).await.ok();
    }
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    for request in requests {
        let choice = request.body.get("tool_choice").cloned().unwrap_or(json!("auto"));
        assert!(choice == "auto" || choice == json!({"type": "auto"}), "{}: {choice}", request.path);
    }
}

/// MODEL-184: a server that counts nothing gives no price, so that nobody works one out from
/// zero. The engine guesses then.
#[tokio::test]
async fn an_input_of_zero_has_no_price() {
    let counted = |input: u64| {
        Reply::chunks(vec![
            json!({"choices": [{"index": 0, "delta": {"content": "a"}, "finish_reason": "stop"}]}),
            json!({"choices": [], "usage": {"prompt_tokens": input, "completion_tokens": 100}}),
        ])
    };
    let server = FakeModel::start([counted(0), counted(1_000)]).await.unwrap();
    let base = Rates { input: 1.0, output: 10.0, ..Rates::default() };
    let own = Own { prices: Some(Prices { base, tiers: Vec::new() }), ..Own::default() };
    let options =
        ClientOptions { own: Arc::new(BTreeMap::from([("m".to_owned(), own)])), ..ClientOptions::default() };
    let client = Client::new(preset("vllm", server.url()), Net::new(Settings::default()), options);
    let nothing = ask(&client, hello("m")).await.unwrap();
    assert_eq!((nothing.usage().unwrap().output, nothing.cost()), (100, None));
    let cost = ask(&client, hello("m")).await.unwrap().cost().unwrap();
    assert!((cost.usd - 0.002).abs() < 1e-9 && !cost.reported, "{cost:?}");
}

/// MODEL-231, MODEL-332
#[tokio::test]
async fn results_stand_alone_and_old_large_pictures_make_room() {
    let server = FakeModel::start([]).await.unwrap();
    let end = json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}});
    server.route("/v1/messages", Reply::chunks(vec![end]));
    // The first bytes of a PNG with 3,500 by 100 points.
    let screen = "iVBORw0KGgoAAAANSUhEUgAADawAAABk";
    let mut messages = vec![Message::user("Look at all of them.")];
    for number in 0..21 {
        let id = format!("c{number}");
        let call = ToolCall { id: id.clone(), name: "Read".into(), arguments: "{}".into() };
        messages.push(Message { role: Role::Assistant, parts: vec![Part::ToolCall(call)] });
        let mut result = ToolResult::ok(&id, "<program-note>\nGo on.\n</program-note>");
        result.content.push(ToolContent::Image { media_type: "image/png".into(), data: screen.into() });
        messages.push(Message { role: Role::Tool, parts: vec![Part::ToolResult(result)] });
    }
    let claude = client(preset("anthropic", server.url()));
    ask(&claude, request("claude-opus-5.6", messages)).await.unwrap();
    let body = server.requests().pop().unwrap().body;
    let messages = body["messages"].as_array().unwrap();
    let results: Vec<&Value> = messages.iter().filter(|m| m["role"] == "user").skip(1).collect();
    assert_eq!(results.len(), 21);
    for (number, message) in results.iter().enumerate() {
        let blocks = message["content"].as_array().unwrap();
        assert!(blocks.iter().all(|block| block["type"] == "tool_result"), "nothing stands behind them");
        let text = message.to_string();
        assert_eq!(text.contains(screen), number >= 10, "{number}");
        assert_eq!(text.contains("An older picture was here"), number < 10, "{number}");
    }
}

/// MODEL-175: a server with one place gets one request at a time. The others wait in line, for
/// longer than an answer may take to begin, and that is no failure.
#[tokio::test]
async fn others_wait_in_line_where_there_is_one_place() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (came, mut arrivals) = mpsc::unbounded_channel();
    let (go, may_go) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let may_go = Arc::new(tokio::sync::Mutex::new(may_go));
        while let Ok((mut stream, _)) = listener.accept().await {
            let (came, may_go) = (came.clone(), Arc::clone(&may_go));
            tokio::spawn(async move {
                assert!(stream.read(&mut vec![0; 65_536]).await.unwrap() > 0);
                came.send(()).unwrap();
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                stream.write_all(format!("{head}: begun\n\n").as_bytes()).await.unwrap();
                may_go.lock().await.recv().await.unwrap();
                let end =
                    json!({"choices": [{"index": 0, "delta": {"content": "a"}, "finish_reason": "stop"}]});
                stream.write_all(format!("data: {end}\n\ndata: [DONE]\n\n").as_bytes()).await.unwrap();
                stream.shutdown().await.ok();
            });
        }
    });
    let mut endpoint = preset("llamacpp", &url);
    endpoint.parallel = Some(1);
    endpoint.first_byte_seconds = 2;
    let client = client(endpoint);
    let asked: Vec<_> = (0..4)
        .map(|_| {
            let client = client.clone();
            tokio::spawn(async move { ask(&client, hello("m")).await })
        })
        .collect();
    for turn in 0..4 {
        arrivals.recv().await.unwrap();
        if turn == 0 {
            // Longer than any of them would wait for a first word.
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
        assert!(arrivals.try_recv().is_err(), "two at the same time");
        go.send(()).unwrap();
    }
    for answer in asked {
        assert_eq!(answer.await.unwrap().unwrap().into_message().plain_text(), "a");
    }
}

/// What each quirk does to a request, and to reading the answer.
#[tokio::test]
async fn quirks_change_the_request_and_nothing_else() {
    let no_reason =
        Reply::chunks(vec![json!({"choices": [{"index": 0, "delta": {"content": "All of it."}}]})]);
    let server = FakeModel::start([no_reason.clone(), no_reason]).await.unwrap();
    let mut endpoint = Endpoint::openai_compatible("mine", format!("{}/v1", server.url()));
    endpoint.query = BTreeMap::from([("api-version".to_owned(), "2026 10".to_owned())]);
    let plain = client(endpoint.clone());
    let call = ToolCall { id: "c1".into(), name: "Read".into(), arguments: "{}".into() };
    let talk = || {
        vec![
            Message::user("Read it."),
            Message { role: Role::Assistant, parts: vec![Part::ToolCall(call.clone())] },
            Message { role: Role::Tool, parts: vec![Part::ToolResult(ToolResult::ok("c1", "heron"))] },
            Message::user("And now?"),
        ]
    };
    assert!(ask(&plain, request("m", talk())).await.is_err(), "without a reason it was cut off");
    let quirks = json!({"endsWithoutReason": true, "assistantAfterResults": true, "refuses": ["stream_options"],
        "chatCacheMarks": "everywhere", "reasoningRequired": true});
    assert_eq!(endpoint.dialect.change(quirks.as_object().unwrap()), Vec::<String>::new());
    let answer = ask(&client(endpoint), request("m", talk())).await.unwrap();
    assert_eq!(answer.finish_reason(), Some(FinishReason::Stop));

    let requests = server.requests();
    assert!(requests[0].path.ends_with("/v1/chat/completions?api-version=2026+10"), "{}", requests[0].path);
    let roles = |body: &Value| -> Vec<String> {
        body["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(roles(&requests[0].body), ["system", "user", "assistant", "tool", "user"]);
    let body = &requests[1].body;
    assert_eq!(roles(body), ["system", "user", "assistant", "tool", "assistant", "user"]);
    assert!(requests[0].body.get("stream_options").is_some() && body.get("stream_options").is_none());
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages[2]["reasoning_content"], "");
    let marked: Vec<bool> = messages.iter().map(|m| m.to_string().contains("cache_control")).collect();
    assert_eq!(marked, [true, false, false, true, false, true]);
    assert!(
        body["tools"].to_string().contains("cache_control")
            && !requests[0].body.to_string().contains("cache_control")
    );
}

/// Alibaba finds more in its cache at marks, and has none at tools. OpenRouter hands them on, so its
/// Qwen gets them and nobody else does.
#[tokio::test]
async fn qwen_gets_marks_for_the_cache_in_chat() {
    let server = FakeModel::start([Reply::text("a"), Reply::text("b")]).await.unwrap();
    let endpoint = Endpoint::preset("openrouter").unwrap().moved_to(format!("{}/v1", server.url()));
    let client = client(endpoint);
    let mut talk = vec![Message::user("One."), Message::text(Role::Assistant, "Yes."), Message::user("Two.")];
    talk.extend([Message::text(Role::Assistant, "Yes."), Message::user("Three.")]);
    for model in ["qwen/qwen4-max", "deepseek/deepseek-v4.1-flash-1214"] {
        ask(&client, request(model, talk.clone())).await.unwrap();
    }
    let requests = server.requests();
    let qwen = &requests[0].body;
    let marked = |message: &Value| message["content"][0]["cache_control"] == json!({"type": "ephemeral"});
    let places: Vec<bool> = qwen["messages"].as_array().unwrap().iter().map(marked).collect();
    assert_eq!(
        places,
        [true, false, false, true, false, true],
        "the system prompt, the last end and this one"
    );
    assert!(!qwen["tools"].is_null() && !qwen["tools"].to_string().contains("cache_control"));
    assert!(!requests[1].body.to_string().contains("cache_control"));
}

/// Tokens that change come from a program of the person. It is asked once, and again when the
/// server refuses. What it printed is in no error.
#[tokio::test]
#[cfg(unix)]
async fn headers_come_from_a_program() {
    let folder = tempfile::tempdir().unwrap();
    let count = folder.path().join("count");
    let line =
        format!("echo x >> '{0}'; printf '{{\"X-Token\": \"secret-%s\"}}' $(wc -l < '{0}')", count.display());
    let refused = Reply::error(401, json!({"error": {"message": "secret-1 has expired"}}));
    let server = FakeModel::start([Reply::text("a"), Reply::text("b"), refused]).await.unwrap();
    let mut endpoint = Endpoint::openai_compatible("mine", format!("{}/v1", server.url()));
    endpoint.headers_command = ["sh", "-c", &line].map(str::to_owned).to_vec();
    let client = client(endpoint);
    for _ in 0..2 {
        ask(&client, hello("m")).await.unwrap();
    }
    // It was asked a moment ago, so a refusal alone doesn't make it run again.
    let error = ask(&client, hello("m")).await.unwrap_err();
    assert!(!error.to_string().contains("secret-1"), "{error}");
    let tokens: Vec<_> = server.requests().iter().map(|r| r.header("x-token").unwrap().to_owned()).collect();
    assert!(tokens.iter().all(|token| token == "secret-1"), "{tokens:?}");

    let mut broken = Endpoint::openai_compatible("mine", format!("{}/v1", server.url()));
    broken.headers_command = ["sh", "-c", "echo secret-9"].map(str::to_owned).to_vec();
    let error = ask(&self::client(broken), hello("m")).await.unwrap_err();
    assert!(error.to_string().contains("JSON object") && !error.to_string().contains("secret-9"), "{error}");
}

/// A key a program prints is used for as long as was said, and whoever hides keys hears of each.
#[tokio::test]
#[cfg(unix)]
async fn a_printed_key_lasts_as_long_as_was_said() {
    let folder = tempfile::tempdir().unwrap();
    for (seconds, expected) in [(None, ["printed-1", "printed-1"]), (Some(0), ["printed-1", "printed-2"])] {
        let count = folder.path().join(format!("{seconds:?}"));
        let line = format!("echo x >> '{0}'; echo printed-$(wc -l < '{0}' | tr -d ' ')", count.display());
        let server = FakeModel::start([Reply::text("a"), Reply::text("b")]).await.unwrap();
        let mut endpoint = Endpoint::openai_compatible("mine", format!("{}/v1", server.url()));
        endpoint.key = Key::Command(["sh", "-c", &line].map(str::to_owned).to_vec());
        endpoint.key_seconds = seconds;
        let masker = Masker::default();
        let options = ClientOptions { masker: masker.clone(), ..ClientOptions::default() };
        let client = Client::new(endpoint, Net::new(Settings::default()), options);
        for _ in 0..2 {
            ask(&client, hello("m")).await.unwrap();
        }
        let keys: Vec<_> = server
            .requests()
            .iter()
            .map(|r| r.header("authorization").unwrap().replace("Bearer ", ""))
            .collect();
        assert_eq!(keys, expected);
        for key in expected {
            assert_eq!(masker.mask(key), "[hidden]");
        }
    }
}
