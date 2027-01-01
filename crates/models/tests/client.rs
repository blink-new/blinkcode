//! The client against a real server on this machine: what it sends, and what it makes of
//! every way a server can misbehave.

mod support;

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_api::{ModelClient, ModelError};
use blinkcode_models::{
    Client, ClientOptions, DecisionRequest, Endpoint, Fallback, Format, Key, ModelInfo, Providers, Question,
};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{
    Effort, FinishReason, Message, ModelEvent, ModelRequest, Part, Role, Secret, ToolCall, ToolContent,
    ToolResult, ToolSpec,
};
use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use support::Answer;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::Barrier,
};

const KEY: &str = "blnk_ak_TESTTESTTESTTESTTESTTEST";

fn options(variables: &[(&str, &str)]) -> ClientOptions {
    let variables: HashMap<String, String> =
        variables.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
    ClientOptions {
        variables: Arc::new(move |name| variables.get(name).cloned()),
        ..ClientOptions::default()
    }
}

fn client(endpoint: Endpoint) -> Client {
    Client::new(endpoint, Net::new(Settings::default()), options(&[]))
}

/// A built-in endpoint, with everything about it as it is but the address and the key.
fn preset(id: &str, url: &str) -> Endpoint {
    let mut endpoint = Endpoint::preset(id).expect("a built-in endpoint").with_key(Secret::new(KEY));
    endpoint.base_url = format!("{url}/v1");
    endpoint.urls.clear();
    endpoint.models_url = None;
    endpoint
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
            input_schema: json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}),
        }],
        effort: Some(Effort::High),
        temperature: None,
        max_output_tokens: None,
        output_schema: None,
    }
}

fn hello(model: &str) -> ModelRequest {
    request(model, vec![Message::user("hi")])
}

async fn collect(client: &Client, request: ModelRequest) -> (Vec<ModelEvent>, Option<ModelError>) {
    let mut stream = match client.stream(request).await {
        Ok(stream) => stream,
        Err(error) => return (Vec::new(), Some(error)),
    };
    let mut events = Vec::new();
    while let Some(item) = std::future::poll_fn(|context| stream.as_mut().poll_next(context)).await {
        match item {
            Ok(event) => events.push(event),
            Err(error) => return (events, Some(error)),
        }
    }
    (events, None)
}

async fn ask(client: &Client, request: ModelRequest) -> Answer {
    let (events, error) = collect(client, request).await;
    assert_eq!(error, None);
    let mut answer = Answer::default();
    events.iter().for_each(|event| answer.push(event));
    answer
}

async fn fail(client: &Client, request: ModelRequest) -> ModelError {
    collect(client, request).await.1.expect("this has to fail")
}

fn result(id: &str, text: &str) -> Message {
    Message { role: Role::Tool, parts: vec![Part::ToolResult(ToolResult::ok(id, text))] }
}

fn call(id: &str, name: &str, arguments: &str) -> Part {
    Part::ToolCall(ToolCall { id: id.into(), name: name.into(), arguments: arguments.into() })
}

fn recorded(name: &str) -> Reply {
    let path = format!("{}/tests/recorded/{name}.sse", env!("CARGO_MANIFEST_DIR"));
    Reply::recorded(std::fs::read(path).expect("a recorded answer"))
}

/// Sends these bytes to everybody who asks, and then keeps the line open without a word.
#[allow(clippy::unwrap_used)]
async fn silent_after(bytes: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut open = Vec::new();
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = [0; 65_536];
            if stream.read(&mut request).await.is_ok() && stream.write_all(bytes.as_bytes()).await.is_ok() {
                open.push(stream);
            }
        }
    });
    address
}

/// Far below the limits a hanging call would run into, and far above what a busy machine loses.
const NO_HANG: Duration = Duration::from_secs(30);

const STREAM: &str = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n";

#[tokio::test]
async fn a_turn_through_the_gateway_goes_out_and_comes_back_whole() {
    let server = FakeModel::start([
        recorded("deepseek-v4.1-flash-1214").split_every(7).with_header("x-generation-id", "gen-7"),
        Reply::text("It is a file."),
    ])
    .await
    .unwrap();
    let client = client(preset("blink", server.url()));
    let model = "deepseek/deepseek-v4.1-flash-1214";
    let first = ask(&client, hello(model)).await;
    assert_eq!((first.id(), first.model()), (Some("gen-7"), Some(model)));
    let answer = first.into_message();

    let id = answer.tool_calls().next().unwrap().id.clone();
    let messages = vec![Message::user("hi"), answer.clone(), result(&id, "# Title")];
    let second = ask(&client, request(model, messages)).await;
    assert_eq!(second.into_message().plain_text(), "It is a file.");

    let sent = &server.requests()[1];
    assert_eq!((sent.method.as_str(), sent.path.as_str()), ("POST", "/v1/chat/completions"));
    assert_eq!(sent.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    assert_eq!(sent.header("x-title"), Some("Blink Code"));
    assert_eq!(sent.header("accept-encoding"), Some("identity"));
    assert_eq!(sent.header("content-encoding"), None, "MODEL-338");
    let body = &sent.body;
    assert_eq!((&body["session_id"], &body["stream"]), (&json!("talk-1"), &json!(true)));
    assert_eq!(body["reasoning"], json!({"effort": "high"}));
    assert_eq!(body.get("temperature"), None);
    let Part::Reasoning { text, .. } = &answer.parts[0] else { panic!("{answer:?}") };
    assert_eq!(
        body["messages"],
        json!([
            {"role": "system", "content": "Be good."},
            {"role": "user", "content": "hi"},
            {"role": "assistant", "content": "",
             "reasoning_details": [{"type": "reasoning.text", "format": "unknown", "index": 0, "text": text}],
             "tool_calls": [{"id": "call_recorded", "type": "function",
                "function": {"name": "read_file", "arguments": "{\"path\": \"README.md\"}"}}]},
            {"role": "tool", "tool_call_id": "call_recorded", "content": "# Title"}
        ])
    );
}

/// MODEL-138, MODEL-139
#[tokio::test]
async fn deepseek_gets_a_reasoning_field_on_every_answer() {
    let events = vec![
        json!({"choices": [{"index": 0, "delta": {"reasoning_content": "hm"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "one"}, "finish_reason": "stop"}]}),
    ];
    let server = FakeModel::start([Reply::chunks(events), Reply::text("two")]).await.unwrap();
    let client = client(preset("deepseek", server.url()));
    let first = ask(&client, hello("deepseek-v4.1-flash")).await.into_message();
    let foreign = Message {
        role: Role::Assistant,
        parts: vec![
            Part::Reasoning {
                text: "secret".into(),
                opaque: Some(json!({"form": "messages", "signature": "S"})),
            },
            call("t1", "Read", "{}"),
        ],
    };
    let messages = vec![Message::user("hi"), first, Message::user("and"), foreign, result("t1", "x")];
    ask(&client, request("deepseek-v4.1-flash", messages)).await;
    let body = &server.requests()[1].body;
    assert_eq!(body["thinking"], json!({"type": "enabled"}));
    assert_eq!(body["reasoning_effort"], "high");
    assert_eq!(body["messages"][2]["reasoning_content"], "hm");
    assert_eq!(body["messages"][4]["reasoning_content"], "");
    assert!(!body.to_string().contains("secret"));
}

/// MODEL-216, MODEL-333, and what Claude wants to be told.
#[tokio::test]
async fn claude_gets_its_own_form_with_marks_for_the_cache() {
    let end =
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 1}});
    let events = vec![json!({"type": "message_start", "message": {}}), end];
    let server = FakeModel::start([Reply::chunks(events)]).await.unwrap();
    let mut endpoint = preset("anthropic", server.url());
    endpoint.base_url = server.url().to_owned();
    let client = client(endpoint);
    let messages = vec![
        Message::user("hi"),
        Message {
            role: Role::Assistant,
            parts: vec![call("a", "Read", "{}"), call("b", "Read", "{\"path\":\"x\"}")],
        },
        result("b", "B"),
        Message { role: Role::Tool, parts: vec![Part::ToolResult(ToolResult::error("a", "A"))] },
        Message::user("go on"),
    ];
    ask(&client, request("claude-opus-5-6", messages)).await;
    let sent = &server.requests()[0];
    assert_eq!(sent.path, "/v1/messages");
    assert_eq!((sent.header("x-api-key"), sent.header("authorization")), (Some(KEY), None));
    assert_eq!(sent.header("anthropic-version"), Some("2023-06-01"));
    let mark = json!({"type": "ephemeral"});
    let body = &sent.body;
    assert_eq!(body["system"], json!([{"type": "text", "text": "Be good.", "cache_control": mark}]));
    assert_eq!(body["thinking"], json!({"type": "adaptive", "display": "summarized"}));
    assert_eq!(body["output_config"], json!({"effort": "high"}));
    assert_eq!(body["max_tokens"], 64_000);
    assert_eq!(body["tools"][0]["eager_input_streaming"], true);
    assert_eq!(
        body["messages"],
        json!([
            {"role": "user", "content": [{"type": "text", "text": "hi", "cache_control": mark}]},
            {"role": "assistant", "content": [
                {"type": "tool_use", "id": "a", "name": "Read", "input": {}},
                {"type": "tool_use", "id": "b", "name": "Read", "input": {"path": "x"}}]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "a", "content": [{"type": "text", "text": "A"}], "is_error": true},
                {"type": "tool_result", "tool_use_id": "b", "content": [{"type": "text", "text": "B"}]},
                {"type": "text", "text": "go on", "cache_control": mark}]}
        ])
    );
}

/// MODEL-210, MODEL-216: each request has a mark where the one before it wrote the cache, and
/// besides the marks it begins with the same bytes.
#[tokio::test]
async fn claude_finds_what_the_last_request_cached_after_a_long_step() {
    let server = FakeModel::start([]).await.unwrap();
    let end = json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}});
    server.route("/v1/messages", Reply::chunks(vec![end]));
    let client = client(preset("anthropic", server.url()));
    let mut messages = vec![Message::user("look at everything")];
    for step in 0..4 {
        ask(&client, request("claude-opus-5-6", messages.clone())).await;
        // More results than the 20 blocks the provider looks back over.
        let ids: Vec<String> = (0..30).map(|n| format!("c{step}_{n}")).collect();
        messages.push(Message {
            role: Role::Assistant,
            parts: ids.iter().map(|id| call(id, "Read", "{}")).collect(),
        });
        messages.extend(ids.iter().map(|id| result(id, "text")));
    }
    let blocks = |body: &Value| -> Vec<Value> {
        let messages = body["messages"].as_array().unwrap().iter();
        messages.flat_map(|message| message["content"].as_array().unwrap().clone()).collect()
    };
    let marked = |blocks: &[Value]| -> Vec<usize> {
        (0..blocks.len()).filter(|at| blocks[*at].get("cache_control").is_some()).collect()
    };
    let without_marks = |mut blocks: Vec<Value>| -> Vec<Value> {
        for block in &mut blocks {
            block.as_object_mut().unwrap().shift_remove("cache_control");
        }
        blocks
    };
    let requests = server.requests();
    for pair in requests.windows(2) {
        let (before, now) = (blocks(&pair[0].body), blocks(&pair[1].body));
        let written = *marked(&before).last().unwrap();
        assert_eq!(written, before.len() - 1);
        assert!(marked(&now).contains(&written) && marked(&now).len() <= 3, "{:?}", marked(&now));
        assert_eq!(without_marks(now)[..=written], without_marks(before));
        assert_eq!(pair[0].body["system"], pair[1].body["system"]);
    }
}

/// MODEL-148
#[tokio::test]
async fn gpt_gets_its_reasoning_back_encrypted_and_without_an_id() {
    let output = json!([
        {"type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "E"},
        {"type": "message", "id": "m", "role": "assistant", "phase": "commentary", "content": [{"type": "output_text", "text": "Now"}]},
        {"type": "function_call", "id": "f", "call_id": "c1", "name": "Read", "arguments": "{}"}
    ]);
    let end = json!({"type": "response.completed", "response": {"status": "completed", "output": output}});
    let server =
        FakeModel::start([Reply::chunks(vec![end.clone()]), Reply::chunks(vec![end])]).await.unwrap();
    let client = client(preset("openai", server.url()));
    let first = ask(&client, hello("gpt-6.2-sol")).await.into_message();
    let messages = vec![Message::user("hi"), first, result("c1", "x")];
    ask(&client, request("gpt-6.2-sol", messages)).await;
    let sent = &server.requests()[1];
    assert_eq!(sent.path, "/v1/responses");
    let body = &sent.body;
    assert_eq!((&body["store"], &body["include"]), (&json!(false), &json!(["reasoning.encrypted_content"])));
    assert_eq!((&body["instructions"], &body["prompt_cache_key"]), (&json!("Be good."), &json!("talk-1")));
    assert_eq!(body["reasoning"], json!({"effort": "high", "summary": "auto"}));
    assert_eq!(
        body["input"],
        json!([
            {"role": "user", "content": [{"type": "input_text", "text": "hi"}]},
            {"type": "reasoning", "summary": [], "encrypted_content": "E"},
            {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Now"}], "phase": "commentary"},
            {"type": "function_call", "call_id": "c1", "name": "Read", "arguments": "{}"},
            {"type": "function_call_output", "call_id": "c1", "output": "x"}
        ])
    );
}

/// MODEL-210, MODEL-213, MODEL-217: each request begins with all bytes of the one before.
#[tokio::test]
async fn a_growing_conversation_keeps_its_beginning_byte_for_byte() {
    for id in ["blink", "openai", "deepseek", "ollama"] {
        let server = FakeModel::start([]).await.unwrap();
        server.route("/v1/chat/completions", Reply::text("ok"));
        let mut endpoint = preset(id, server.url());
        endpoint.formats = vec![Format::Chat];
        let mut messages = vec![Message::user("one")];
        let mut before = String::new();
        for turn in 0..5 {
            // A new client each time, as after a resume.
            let client = client(endpoint.clone());
            let answer = ask(&client, request("zai/glm-5.4", messages.clone())).await.into_message();
            let body = server.requests().last().unwrap().body.to_string();
            let end = body.rfind(']').unwrap();
            assert!(body.starts_with(&before), "{id} {turn}");
            before = body[..end].to_owned();
            messages.extend([
                answer,
                Message { role: Role::Assistant, parts: vec![call("same", "Read", "{}")] },
                result("same", &format!("result {turn}")),
                Message::user("more"),
            ]);
        }
    }
}

/// MODEL-116, MODEL-222, MODEL-237
#[tokio::test]
async fn odd_tool_names_and_pictures_from_tools_find_their_way() {
    let odd = "mcp__files.v2__read file";
    let server = FakeModel::start([]).await.unwrap();
    let client = client(preset("blink", server.url()));
    let picture = ToolContent::Image { media_type: "image/png".into(), data: "AA==".into() };
    let shot = Part::ToolResult(ToolResult { call_id: "a".into(), content: vec![picture], is_error: false });
    let messages = vec![
        Message::user("hi"),
        Message { role: Role::Assistant, parts: vec![call("a", odd, "{}"), call("b", "Read", "{}")] },
        Message { role: Role::Tool, parts: vec![shot] },
        result("b", "text"),
    ];
    let ask_with = async |model: &str| {
        let mut request = request(model, messages.clone());
        request.tools[0].name = odd.into();
        let sent = blinkcode_testkit::Reply::tool_calls(&[("c", "mcp__files_v2__read_file_0", json!({}))]);
        server.push(sent);
        ask(&client, request).await;
        server.requests().last().unwrap().body.clone()
    };
    let body = ask_with("zai/glm-5.4").await;
    let name = body["tools"][0]["function"]["name"].as_str().unwrap().to_owned();
    assert!(name.starts_with("mcp__files_v2__read_file_") && name.len() <= 64, "{name}");
    assert_eq!(body["messages"][2]["tool_calls"][0]["function"]["name"], json!(name));
    let roles: Vec<&str> =
        body["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool", "tool", "user"]);
    assert_eq!(body["messages"][5]["content"][1]["image_url"]["url"], "data:image/png;base64,AA==");

    server.push(Reply::tool_calls(&[("c", &name, json!({}))]));
    let mut back = request("zai/glm-5.4", vec![Message::user("hi")]);
    back.tools[0].name = odd.into();
    assert_eq!(ask(&client, back).await.into_message().tool_calls().next().unwrap().name, odd);

    let blind = ask_with("deepseek/deepseek-v4-pro-0813").await;
    assert!(!blind.to_string().contains("AA==") && blind.to_string().contains("can't see pictures"));
}

/// MODEL-242, MODEL-245: this client never sends the same bytes twice.
#[tokio::test]
async fn an_error_is_reported_after_one_request() {
    for status in [400, 401, 402, 403, 404, 413, 429, 500, 503, 529] {
        let server = FakeModel::start([]).await.unwrap();
        server.route("/v1/chat/completions", Reply::error(status, json!({"error": {"message": "no"}})));
        let error = fail(&client(preset("blink", server.url())), hello("zai/glm-5.4")).await;
        assert_eq!(error.may_retry(), matches!(status, 429 | 500 | 503 | 529), "{status} {error:?}");
        assert_eq!(server.requests().len(), 1, "{status}");
    }
}

/// MODEL-052, MODEL-240
#[tokio::test]
async fn an_error_has_the_wait_and_never_the_key() {
    let body = json!({"error": {"message": format!("Slow down, {KEY}"), "code": "rate_limited"}});
    let reply = Reply::error(429, body).with_header("retry-after", "7").with_header("x-request-id", "req-1");
    let server = FakeModel::start([reply]).await.unwrap();
    let error = fail(&client(preset("blink", server.url())), hello("zai/glm-5.4")).await;
    assert_eq!(error.retry_after(), Some(Duration::from_secs(7)));
    let text = error.to_string();
    assert!(text.starts_with("Slow down") && text.contains("req-1") && !text.contains("TESTTEST"), "{text}");
}

/// MODEL-141, MODEL-176
#[tokio::test]
async fn a_field_the_server_refuses_is_left_out_from_then_on() {
    let refuse =
        |field: &str| Reply::error(400, json!({"error": {"message": format!("Unknown field: {field}")}}));
    let server = FakeModel::start([
        refuse("stream_options"),
        refuse("session_id"),
        Reply::text("a"),
        Reply::text("b"),
    ])
    .await
    .unwrap();
    let mut endpoint = preset("blink", server.url());
    endpoint.dialect.ask_for_usage = true;
    let client = client(endpoint);
    let (events, error) = collect(&client, hello("zai/glm-5.4")).await;
    assert_eq!(error, None);
    let notices: Vec<_> = events.iter().filter(|event| matches!(event, ModelEvent::Notice { .. })).collect();
    assert_eq!(notices.len(), 2, "{events:?}");
    ask(&client, hello("zai/glm-5.4")).await;
    let sent: Vec<(bool, bool)> = server
        .requests()
        .iter()
        .map(|request| {
            (request.body.get("stream_options").is_some(), request.body.get("session_id").is_some())
        })
        .collect();
    assert_eq!(sent, [(true, true), (false, true), (false, false), (false, false)]);
}

/// Only a server that says so gets a packed request, and only up to the length it unpacks. The scripted
/// server reads it like any other, so what arrives is what was meant.
#[tokio::test]
async fn a_long_request_goes_packed_where_the_server_takes_it() {
    let long = |letters: usize| request("m", vec![Message::user("a word ".repeat(letters / 7))]);
    for (id, letters, is_packed) in [
        ("blink", 50_000, true),
        ("blink", 20, false),
        ("blink", 1_100_000, true),
        ("openrouter", 50_000, false),
    ] {
        let server = FakeModel::start([Reply::text("a")]).await.unwrap();
        ask(&client(preset(id, server.url())), long(letters)).await;
        let sent = server.requests().remove(0);
        let how = (sent.header("content-encoding") == Some("gzip"), sent.body["messages"].to_string().len());
        assert!(how.0 == is_packed && how.1 > letters - 7, "{id}, {letters}: {how:?}");
        let size: usize = sent.header("content-length").unwrap().parse().unwrap();
        assert_eq!(size < letters / 5, is_packed, "{id}, {letters}: {size}");
    }
    let company = Endpoint::blink().moved_to("https://gateway.corp/v1");
    assert_eq!(company.dialect.gzip_up_to, None, "nobody knows what stands there");
}

/// Blink unpacks 8 MB. One byte more goes as it is.
#[tokio::test]
async fn the_longest_packed_request_has_eight_megabytes() {
    let sent = async |letters: usize| {
        let server = FakeModel::start([Reply::text("a")]).await.unwrap();
        ask(&client(preset("blink", server.url())), request("m", vec![Message::user("a".repeat(letters))]))
            .await;
        let sent = server.requests().remove(0);
        let size: usize = sent.header("content-length").unwrap().parse().unwrap();
        let arrived = sent.body["messages"].to_string().matches("aaaaaaaaaa").count() * 10;
        assert!(arrived >= letters - 9, "{letters}: {arrived}");
        (sent.header("content-encoding").is_some(), size)
    };
    let (is_packed, around) = sent(20).await;
    assert!(!is_packed, "it is too short for that");
    let fits = 8_000_000 - (around - 20);
    let (is_packed, size) = sent(fits).await;
    assert!(is_packed && size < 100_000, "{size}");
    assert_eq!(sent(fits + 1).await, (false, 8_000_001));
}

/// Something on the way may not unpack. Then the same request goes once more as it is, and so do all
/// after it. What was refused for another reason is said as ever.
#[tokio::test]
async fn a_packed_request_nobody_can_read_goes_out_unpacked() {
    let refusal = || Reply::error(400, json!({"error": {"message": "The body is no JSON."}}));
    let server = FakeModel::start([refusal(), Reply::text("a"), Reply::text("b"), refusal()]).await.unwrap();
    let client = client(preset("blink", server.url()));
    let long = || request("m", vec![Message::user("a word ".repeat(1_000))]);
    ask(&client, long()).await;
    ask(&client, long()).await;
    let (_, error) = collect(&client, long()).await;
    assert!(error.is_some_and(|error| error.to_string().contains("no JSON")));
    let packed: Vec<bool> =
        server.requests().iter().map(|request| request.header("content-encoding").is_some()).collect();
    assert_eq!(packed, [true, false, false, false]);

    // A refusal for any other reason has nothing to do with it.
    let too_much = Reply::error(400, json!({"error": {"message": "You asked for too much."}}));
    let server = FakeModel::start([too_much]).await.unwrap();
    let client = self::client(preset("blink", server.url()));
    let (_, error) = collect(&client, long()).await;
    assert!(error.is_some_and(|error| error.to_string().contains("too much")));
    assert_eq!(server.requests().len(), 1);
}

fn long() -> ModelRequest {
    request("m", vec![Message::user("a word ".repeat(1_000))])
}

fn packed(server: &FakeModel) -> Vec<bool> {
    server.requests().iter().map(|request| request.header("content-encoding").is_some()).collect()
}

/// Somebody between here and the service can't read a packed request, and says so in one of many ways. The same
/// one goes out at once as it is, inside of one call, and from then on nothing goes packed.
#[tokio::test]
async fn whoever_cannot_read_a_packed_request_gets_it_unpacked_at_once() {
    for status in [400, 403, 411, 413, 415, 422, 500, 502, 503] {
        let refusal = Reply::error(status, json!("No."));
        let server = FakeModel::start([refusal, Reply::text("a"), Reply::text("b")]).await.unwrap();
        let client = client(preset("blink", server.url()));
        ask(&client, long()).await;
        ask(&client, long()).await;
        assert_eq!(packed(&server), [true, false, false], "{status}");
    }
}

/// The same without any answer, because the connection is closed as soon as something packed comes, and with a
/// page that says something to a person.
#[tokio::test]
async fn a_packed_request_that_ends_the_connection_goes_unpacked_at_once() {
    let page =
        "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: 7\r\nconnection: close\r\n\r\nBlocked";
    let read_it = "HTTP/1.1 418 X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
    for to_packed in ["", page] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut start = [0; 2_048];
                let read = stream.read(&mut start).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&start[..read]).to_lowercase();
                let answer = if head.contains("content-encoding") { to_packed } else { read_it };
                stream.write_all(answer.as_bytes()).await.ok();
                stream.shutdown().await.ok();
                // Whoever goes with something unread takes the answer along.
                while stream.read(&mut start).await.is_ok_and(|read| read > 0) {}
            }
        });
        let error = fail(&client(preset("blink", &url)), long()).await;
        assert!(error.to_string().contains("418"), "the second one was read: {error}");
    }
}

/// Once the service has answered a packed request, a failure is one like any other: whoever asks tries again
/// after a pause. That try goes as it is, and the ones after it go packed again.
#[tokio::test]
async fn where_packing_works_a_failure_has_another_reason() {
    let failure = Reply::error(502, json!("No."));
    let answers = [Reply::text("a"), failure, Reply::text("b"), Reply::text("c")];
    let server = FakeModel::start(answers).await.unwrap();
    let client = client(preset("blink", server.url()));
    ask(&client, long()).await;
    assert!(collect(&client, long()).await.1.is_some_and(|error| error.may_retry()));
    ask(&client, long()).await;
    ask(&client, long()).await;
    assert_eq!(packed(&server), [true, true, false, true]);
}

/// While a new version of the service is put in place an older one may answer, and it says that it can't read
/// this. Then it goes out once more at once, whatever worked before, and nothing goes packed after that.
#[tokio::test]
async fn who_says_that_it_cannot_read_it_is_believed_at_any_time() {
    let about = |message: &str| json!({"error": {"message": message}});
    for (status, said) in [
        (415, json!("No.")),
        (415, about("Unsupported media type.")),
        (400, about("Unknown content encoding.")),
        (400, json!("Unexpected token in JSON")),
        (422, about("The body can't be decoded.")),
    ] {
        let refusal = Reply::error(status, said);
        let answers = [Reply::text("a"), refusal, Reply::text("b"), Reply::text("c")];
        let server = FakeModel::start(answers).await.unwrap();
        let client = client(preset("blink", server.url()));
        for _ in 0..3 {
            ask(&client, long()).await;
        }
        assert_eq!(packed(&server), [true, true, false, false], "{status}");
    }
}

/// Several agents ask at the same moment, and each of their packed requests is refused. None of them pays for
/// the one that was told first.
#[tokio::test]
async fn each_of_several_refused_at_once_goes_out_unpacked() {
    let gate = Arc::new(Barrier::new(2));
    let refusal = || Reply::error(403, json!("No.")).waits_at(&gate);
    let server = FakeModel::start([refusal(), refusal(), Reply::text("a"), Reply::text("b")]).await.unwrap();
    let client = client(preset("blink", server.url()));
    tokio::join!(ask(&client, long()), ask(&client, long()));
    assert_eq!(packed(&server), [true, true, false, false]);
}

/// What the service says itself is no reason to send anything twice, and it shows that packing works.
#[tokio::test]
async fn a_word_of_the_service_is_never_a_doubt() {
    for (status, code) in [
        (400, "context_length_exceeded"),
        (402, "insufficient_credits"),
        (403, "model_not_allowed"),
        (404, "model_not_found"),
        (413, "payload_too_large"),
        (500, "internal_error"),
    ] {
        let said = json!({"error": {"message": "It can't be done.", "code": code}});
        let server = FakeModel::start([Reply::error(status, said), Reply::text("a")]).await.unwrap();
        let client = client(preset("blink", server.url()));
        assert!(collect(&client, long()).await.1.is_some(), "{status}");
        ask(&client, long()).await;
        assert_eq!(packed(&server), [true, true], "{status}");
    }
}

/// Behind a proxy, or where a company has its own certificate, somebody may open the line. Nothing goes packed
/// there from the start, for one who never answers would cost minutes.
#[tokio::test]
async fn nothing_goes_packed_where_somebody_may_open_the_line() {
    let long = || request("m", vec![Message::user("a word ".repeat(1_000))]);
    let proxy = Settings { https_proxy: Some("http://127.0.0.1:9".into()), ..Settings::default() };
    for (settings, is_packed) in [(Settings::default(), true), (proxy, false)] {
        let server = FakeModel::start([Reply::text("a")]).await.unwrap();
        let client = Client::new(preset("blink", server.url()), Net::new(settings), options(&[]));
        ask(&client, long()).await;
        assert_eq!(server.requests()[0].header("content-encoding").is_some(), is_packed);
    }
}

/// MODEL-146
#[tokio::test]
async fn reasoning_the_server_can_no_longer_read_is_left_out_once() {
    let events = vec![
        json!({"choices": [{"index": 0, "delta": {"reasoning": "old"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "one"}, "finish_reason": "stop"}]}),
    ];
    let refusal = Reply::error(
        400,
        json!({"error": {"code": "invalid_encrypted_content", "message": "Can't be verified"}}),
    );
    let server =
        FakeModel::start([Reply::chunks(events.clone()), refusal, Reply::chunks(events), Reply::text("x")])
            .await
            .unwrap();
    let client = client(preset("blink", server.url()));
    let mut messages = vec![Message::user("hi")];
    messages.push(ask(&client, request("zai/glm-5.4", messages.clone())).await.into_message());
    messages.push(Message::user("more"));
    messages.push(ask(&client, request("zai/glm-5.4", messages.clone())).await.into_message());
    messages.push(Message::user("again"));
    ask(&client, request("zai/glm-5.4", messages)).await;
    let old = |at: usize| server.requests()[at].body.to_string().matches("\"old\"").count();
    assert_eq!((old(1), old(2), old(3)), (1, 0, 1), "only what came later goes back");
}

/// MODEL-171, MODEL-191
#[tokio::test]
async fn a_window_named_in_an_error_is_remembered() {
    let message = "This model's maximum context length is 32768 tokens. However, you requested 200000 tokens";
    let server =
        FakeModel::start([Reply::error(400, json!({"error": {"message": message}})), Reply::text("a")])
            .await
            .unwrap();
    let client = client(preset("blink", server.url()));
    let error = fail(&client, hello("zai/glm-5.4")).await;
    assert!(matches!(error, ModelError::ContextTooLong { .. }));
    assert_eq!(client.model("zai/glm-5.4").window(), (32_768, false));
    ask(&client, hello("zai/glm-5.4")).await;
    let limit = |at: usize| server.requests()[at].body["max_tokens"].as_u64().unwrap();
    assert_eq!(limit(0), 131_072);
    assert!((30_000..32_768).contains(&limit(1)), "{}", limit(1));
}

/// MODEL-012, MODEL-016
#[tokio::test]
async fn a_server_that_does_not_stream_is_understood() {
    let body = json!({"id": "x", "model": "m", "usage": {"prompt_tokens": 5, "completion_tokens": 2}, "choices": [{
        "index": 0, "finish_reason": "tool_calls",
        "message": {"role": "assistant", "content": "Now", "tool_calls": [
            {"id": "a", "type": "function", "function": {"name": "Read", "arguments": "{}"}}]}}]});
    let listener = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n\n\n\n{body}",
        body.to_string().len() + 3
    );
    let url = silent_after(listener.leak()).await;
    let answer = ask(&client(preset("vllm", &url)), hello("m")).await;
    assert_eq!((answer.finish_reason(), answer.usage().unwrap().input), (Some(FinishReason::ToolCalls), 5));
    let message = answer.into_message();
    assert_eq!((message.plain_text().as_str(), message.tool_calls().count()), ("Now", 1));

    let server = FakeModel::start([Reply::error(200, json!({"detail": "no such route"}))]).await.unwrap();
    let error = fail(&client(preset("vllm", server.url())), hello("m")).await;
    assert!(error.to_string().starts_with("no such route"), "{error}");
}

/// MODEL-017, MODEL-050
#[tokio::test]
async fn packed_bytes_and_web_pages_are_never_an_answer() {
    let packed = Reply::text("a").with_header("content-encoding", "br");
    let server = FakeModel::start([packed]).await.unwrap();
    let error = fail(&client(preset("blink", server.url())), hello("m")).await;
    assert!(error.to_string().contains("packed with br"), "{error}");

    let page =
        "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: 21\r\n\r\n<html>Sign in</html>\n";
    let error = fail(&client(preset("blink", &silent_after(page).await)), hello("m")).await;
    assert!(error.to_string().contains("proxy or firewall") && !error.may_retry(), "{error}");
}

/// MODEL-052, MODEL-064: a URL userinfo value must not appear in a timeout error.
#[tokio::test]
async fn a_timeout_error_does_not_echo_url_credentials() {
    let url = silent_after("").await;
    let address = url.strip_prefix("http://").unwrap();
    let mut endpoint = preset("blink", &url);
    endpoint.base_url = format!("http://operator:private-password@{address}/v1");
    endpoint.first_byte_seconds = 1;
    let error = fail(&client(endpoint), hello("m")).await;
    let text = error.to_string();
    assert!(!text.contains("private-password") && !text.contains("operator:"), "{text}");
    assert!(text.contains(address), "{text}");
}

/// MODEL-021, MODEL-056, MODEL-182
#[tokio::test]
async fn a_connection_that_breaks_can_be_tried_again() {
    let server = FakeModel::start([Reply::text("a b c d e f g").cut_after(6)]).await.unwrap();
    let (events, error) = collect(&client(preset("blink", server.url())), hello("m")).await;
    let error = error.unwrap();
    assert!(
        error.may_retry() && error.to_string().contains("stopped before finishing the answer"),
        "{error}"
    );
    assert_eq!(events.iter().filter(|event| matches!(event, ModelEvent::TextDelta { .. })).count(), 6);

    // Nobody is at port 9. One that was just closed can be given to the caller itself, who then reads its own
    // request as the answer.
    let error = fail(&client(preset("ollama", "http://127.0.0.1:9")), hello("m")).await;
    assert!(error.may_retry() && error.to_string().contains("Ollama isn't running at"), "{error}");
}

/// MODEL-066: the refusal is told, not that the line went dead while we were still sending.
/// Only here does the system keep what arrived before the line was cut.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_refusal_in_the_middle_of_a_long_upload_is_read() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut start = [0; 1024];
            if stream.read(&mut start).await.is_err() {
                continue;
            }
            let body = json!({"error": {"message": "Too large", "code": "PAYLOAD_TOO_LARGE"}}).to_string();
            let head = format!(
                "HTTP/1.1 413 X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all((head + &body).as_bytes()).await.ok();
            stream.shutdown().await.ok();
            // Take a little more and go, with most of the body still on its way.
            for _ in 0..20 {
                if stream.read(&mut start).await.is_err() {
                    break;
                }
            }
        }
    });
    let long = request("m", vec![Message::user("x".repeat(20_000_000))]);
    let error = fail(&client(preset("blink", &url)), long).await;
    assert!(matches!(error, ModelError::ContextTooLong { .. }), "{error:?}");
}

/// MODEL-033, MODEL-034, MODEL-077
#[tokio::test]
async fn silence_ends_with_an_error_that_names_it() {
    let mut endpoint = preset(
        "blink",
        &silent_after(Box::leak(
            format!("{STREAM}data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"a\"}}}}]}}\n\n")
                .into_boxed_str(),
        ))
        .await,
    );
    endpoint.idle_seconds = 1;
    let started = Instant::now();
    let (events, error) = collect(&client(endpoint), hello("m")).await;
    assert!(events.contains(&ModelEvent::TextDelta { text: "a".into() }), "{events:?}");
    let error = error.unwrap();
    assert!(error.may_retry() && error.to_string().contains("nothing came for 1 seconds"), "{error}");

    let mut endpoint = preset("blink", &silent_after("").await);
    endpoint.first_byte_seconds = 1;
    let error = fail(&client(endpoint), hello("m")).await;
    assert!(error.may_retry() && error.to_string().contains("didn't start responding within 1 s"), "{error}");
    assert!(started.elapsed() < NO_HANG);
}

/// MODEL-011, MODEL-035, MODEL-037, MODEL-038: a server that hands a call over whole says nothing
/// but comments for longer than a stream may be silent, and then everything at once.
#[tokio::test]
async fn comments_count_as_life() {
    let call = |function: Value| {
        let delta = json!({"tool_calls": [{"index": 0, "id": "c1", "function": function}]});
        format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": delta}]}))
    };
    let whole = json!({"path": "a.rs", "text": "x".repeat(80_000)}).to_string();
    let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]});
    let mut pieces = vec![call(json!({"name": "Read"}))];
    pieces.extend(vec![": still working\n\n".to_owned(); 11]);
    pieces.push(format!("{}data: {end}\n\ndata: [DONE]\n\n", call(json!({"arguments": whole}))));
    let reply = Reply::raw_pieces(pieces).with_pause(Duration::from_secs(1));
    let server = FakeModel::start([reply]).await.unwrap();
    let mut endpoint = preset("blink", server.url());
    // Ten times what the server takes between two pieces, so that a busy machine is no failure.
    endpoint.idle_seconds = 10;
    let started = Instant::now();
    let request = ModelRequest { effort: None, ..hello("m") };
    let (events, error) = collect(&client(endpoint), request).await;
    assert_eq!(error, None);
    assert!(!events.iter().any(|event| matches!(event, ModelEvent::Notice { .. })), "nobody is alarmed");
    let mut answer = Answer::default();
    events.iter().for_each(|event| answer.push(event));
    assert_eq!(answer.into_message().tool_calls().next().unwrap().arguments, whole);
    assert!(started.elapsed() > Duration::from_secs(10), "longer than the limit, and still alive");
}

/// MODEL-024
#[tokio::test]
async fn an_answer_that_is_complete_does_not_wait_for_the_line_to_close() {
    let last = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":1,\"cost\":0.1}}\n\n";
    let url = silent_after(Box::leak(format!("{STREAM}{last}").into_boxed_str())).await;
    let started = Instant::now();
    let answer = ask(&client(preset("blink", &url)), hello("m")).await;
    assert_eq!(answer.cost().unwrap().usd, 0.1);
    assert!(started.elapsed() < NO_HANG, "{:?}", started.elapsed());
}

/// MODEL-024: a server that never sends `[DONE]` and names no price, first one that hangs up and
/// then one that keeps the line open.
#[tokio::test]
async fn a_server_without_an_end_mark_answers_once_and_soon() {
    let events = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":1}}\n\n";
    let server =
        FakeModel::start([Reply::recorded(events), Reply::recorded(events).cut_after(1)]).await.unwrap();
    let closing = client(preset("vllm", server.url()));
    assert_eq!(ask(&closing, hello("m")).await.into_message().plain_text(), "a");
    // The line breaks, but only behind the end of the answer.
    assert_eq!(ask(&closing, hello("m")).await.into_message().plain_text(), "a");
    assert_eq!(server.requests().len(), 2);

    let url = silent_after(Box::leak(format!("{STREAM}{events}").into_boxed_str())).await;
    let started = Instant::now();
    assert_eq!(ask(&client(preset("vllm", &url)), hello("m")).await.usage().unwrap().output, 1);
    assert!(started.elapsed() < NO_HANG, "{:?}", started.elapsed());
}

/// MODEL-039: letting go of the stream hangs up at once.
#[tokio::test]
async fn dropping_the_stream_hangs_up() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 65_536];
        let read = stream.read(&mut request).await.unwrap();
        assert!(read > 0);
        stream.write_all(STREAM.as_bytes()).await.unwrap();
        // Ends when the other side is gone.
        while stream.read(&mut request).await.is_ok_and(|read| read > 0) {}
    });
    let stream = client(preset("blink", &url)).stream(hello("m")).await.unwrap();
    drop(stream);
    tokio::time::timeout(blinkcode_testkit::HANGS, server).await.expect("still connected").unwrap();
}

/// MODEL-298, MODEL-299, MODEL-300
#[tokio::test]
async fn a_key_comes_from_where_the_endpoint_says() {
    let server = FakeModel::start([]).await.unwrap();
    server.route("/v1/chat/completions", Reply::text("a"));
    let mut endpoint = preset("blink", server.url());
    endpoint.key = Key::Env(vec!["FIRST_KEY".into(), "SECOND_KEY".into()]);
    let with = |variables: &[(&str, &str)]| {
        Client::new(endpoint.clone(), Net::new(Settings::default()), options(variables))
    };
    ask(&with(&[("FIRST_KEY", " "), ("SECOND_KEY", " sk-2\n")]), hello("m")).await;
    assert_eq!(server.requests()[0].header("authorization"), Some("Bearer sk-2"));
    let error = fail(&with(&[("OTHER_KEY", "sk-other")]), hello("m")).await;
    assert!(matches!(error, ModelError::SignIn { .. }), "{error:?}");
    assert!(error.to_string().contains("FIRST_KEY or SECOND_KEY"), "{error}");
    assert_eq!(server.requests().len(), 1, "nothing is sent without a key");
}

/// F-0012 needs this: signing in again while a session runs, with agents that share the client.
#[tokio::test]
async fn a_new_sign_in_counts_for_every_clone_and_the_old_key_is_gone() {
    let server = FakeModel::start([Reply::text("a"), Reply::text("b"), Reply::text("c")]).await.unwrap();
    let main = client(preset("blink", server.url()));
    let agent = main.clone();
    ask(&main, hello("m")).await;
    main.sign_in(Secret::new("blnk_ak_ANOTHERANOTHERANOTHERANOTHER"), Some("wsp_2".into()));
    ask(&main, hello("m")).await;
    ask(&agent, hello("m")).await;
    let sent = |at: usize| server.requests()[at].header("authorization").unwrap().to_owned();
    assert_eq!(sent(0), format!("Bearer {KEY}"));
    assert_eq!([sent(1), sent(2)], ["Bearer blnk_ak_ANOTHERANOTHERANOTHERANOTHER"; 2]);
    assert!(!format!("{:?}", main.endpoint()).contains(KEY) && main.endpoint().key == Key::None);
}

/// MODEL-293: nobody pays after signing out, also not for an agent that still runs.
#[tokio::test]
async fn after_signing_out_nothing_is_sent_by_any_clone() {
    let server = FakeModel::start([Reply::text("a")]).await.unwrap();
    let main = client(preset("blink", server.url()));
    let agent = main.clone();
    main.sign_out();
    for client in [&main, &agent] {
        let error = fail(client, hello("m")).await;
        assert!(matches!(error, ModelError::SignIn { .. }), "{error}");
    }
    assert!(server.requests().is_empty() && main.signed_in_key().is_none());
    agent.sign_in(Secret::new("blnk_ak_ANOTHERANOTHERANOTHERANOTHER"), None);
    ask(&main, hello("m")).await;
}

/// A request to its last byte: whoever closes before that cuts off their own answer.
async fn whole(stream: &mut tokio::net::TcpStream) -> String {
    let mut text = String::new();
    let mut piece = [0; 65_536];
    loop {
        let count = stream.read(&mut piece).await.expect("the client is still there");
        text.push_str(&String::from_utf8_lossy(&piece[..count]));
        let length =
            text.lines().find_map(|line| line.strip_prefix("content-length: ")?.parse::<usize>().ok());
        let body = text.split_once("\r\n\r\n").map(|(_, body)| body.len());
        if count == 0 || body.zip(length).is_some_and(|(body, length)| body >= length) {
            return text;
        }
    }
}

/// A call that was on its way with the old key is refused, and goes again with the new one.
#[tokio::test]
async fn a_call_refused_with_the_old_key_is_sent_again_with_the_new_one() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = client(preset("blink", &format!("http://{}", listener.local_addr().unwrap())));
    let asking = tokio::spawn({
        let client = client.clone();
        async move { fail(&client, hello("m")).await }
    });
    // The first call has arrived, and then somebody signs in.
    let (mut first, _) = listener.accept().await.unwrap();
    let head = whole(&mut first).await;
    assert!(head.contains(KEY), "{head}");
    client.sign_in(Secret::new("blnk_ak_ANOTHERANOTHERANOTHERANOTHER"), None);
    first.write_all(b"HTTP/1.1 401 X\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await.unwrap();
    drop(first);
    let (mut second, _) = listener.accept().await.unwrap();
    let head = whole(&mut second).await;
    assert!(head.contains("ANOTHER") && !head.contains(KEY), "{head}");
    second.write_all(b"HTTP/1.1 400 X\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await.unwrap();
    drop(second);
    assert!(matches!(asking.await.unwrap(), ModelError::BadRequest { .. }));
}

#[cfg(unix)]
#[tokio::test]
async fn a_key_from_a_program_is_kept_and_renewed_when_it_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let count = folder.path().join("count");
    let script = format!("echo x >> {0}; echo token-$(wc -l < {0} | tr -d ' ')", count.display());
    let expired = Reply::error(401, json!({"error": {"message": "expired"}}));
    let server = FakeModel::start([Reply::text("a"), Reply::text("b")]).await.unwrap();
    let mut endpoint = preset("vertex", server.url());
    endpoint.formats = vec![Format::Chat];
    endpoint.key = Key::Command(vec!["sh".into(), "-c".into(), script]);
    let client = client(endpoint.clone());
    ask(&client, hello("m")).await;
    ask(&client, hello("m")).await;
    let keys = || -> Vec<String> {
        server.requests().iter().map(|request| request.header("authorization").unwrap().to_owned()).collect()
    };
    assert_eq!(keys(), ["Bearer token-1", "Bearer token-1"]);

    // A token that was made a moment ago is not asked for again: the refusal is about the account.
    server.push(expired.clone());
    server.push(expired);
    assert!(matches!(fail(&client, hello("m")).await, ModelError::SignIn { .. }));

    endpoint.key = Key::Command(vec!["false".into()]);
    let error = fail(&self::client(endpoint), hello("m")).await;
    assert!(
        matches!(error, ModelError::SignIn { .. })
            && error.to_string().contains("returned no key: the command exited with"),
        "{error}"
    );
}

/// Claude at Google: the address names the model, the body the version.
#[tokio::test]
async fn claude_on_vertex_is_addressed_by_url() {
    let end = json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}});
    let server = FakeModel::start([Reply::chunks(vec![end])]).await.unwrap();
    let mut endpoint = Endpoint::preset("vertex").unwrap().with_key(Secret::new("token"));
    for url in endpoint.urls.values_mut() {
        *url = url.replace("https://aiplatform.googleapis.com", server.url());
    }
    let variables = options(&[("GOOGLE_CLOUD_PROJECT", "acme")]);
    let client = Client::new(endpoint.clone(), Net::new(Settings::default()), variables);
    ask(&client, hello("claude-opus-5-6")).await;
    let sent = &server.requests()[0];
    assert_eq!(
        sent.path,
        "/v1/projects/acme/locations/global/publishers/anthropic/models/claude-opus-5-6:streamRawPredict"
    );
    assert_eq!(
        (sent.body.get("model"), &sent.body["anthropic_version"]),
        (None, &json!("vertex-2023-10-16"))
    );
    let error = fail(&self::client(endpoint), hello("claude-opus-5-6")).await;
    assert!(error.to_string().contains("GOOGLE_CLOUD_PROJECT"), "{error}");
}

/// MODEL-154, MODEL-156, MODEL-177, MODEL-225
#[tokio::test]
async fn settings_fit_the_model_they_go_to() {
    let server = FakeModel::start([]).await.unwrap();
    server.route("/v1/chat/completions", Reply::text("a"));
    let end = json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}});
    server.route("/v1/messages", Reply::chunks(vec![end]));
    let body = async |id: &str, model: &str, change: fn(&mut ModelRequest)| {
        let mut request = hello(model);
        request.temperature = Some(0.5);
        request.effort = Some(Effort::Max);
        change(&mut request);
        let (events, error) = collect(&client(preset(id, server.url())), request).await;
        assert_eq!(error, None);
        let noticed = events.iter().any(|event| matches!(event, ModelEvent::Notice { .. }));
        (server.requests().last().unwrap().body.clone(), noticed)
    };
    let (kimi, noticed) = body("moonshot", "kimi-k3.2-flash", |_| {}).await;
    assert_eq!(
        (kimi.get("temperature"), kimi.get("thinking"), &kimi["reasoning_effort"]),
        (None, None, &json!("max"))
    );
    // Its maker asks for the same value during a whole session, for a better use of its cache.
    assert_eq!((&kimi["prompt_cache_key"], kimi.get("session_id")), (&json!("talk-1"), None));
    assert!(noticed, "the person set a temperature that is not used");
    let (glm, _) = body("zai", "glm-5.4", |request| request.effort = Some(Effort::Medium)).await;
    assert_eq!(glm["thinking"], json!({"type": "enabled", "clear_thinking": false}));
    assert_eq!((&glm["reasoning_effort"], &glm["temperature"]), (&json!("low"), &json!(0.5)));
    // A local server gets the common core and nothing it could refuse.
    let (local, _) = body("ollama", "my-model", |_| {}).await;
    let mut fields: Vec<&str> = local.as_object().unwrap().keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(fields, ["messages", "model", "stream", "stream_options", "temperature", "tools"]);
    let (old, _) =
        body("anthropic", "claude-haiku-4-5", |request| request.max_output_tokens = Some(8_192)).await;
    assert_eq!(old["thinking"], json!({"type": "enabled", "budget_tokens": 4_096}));
    assert_eq!((old.get("temperature"), old.get("output_config")), (None, None));
    let (tiny, _) =
        body("anthropic", "claude-haiku-4-5", |request| request.max_output_tokens = Some(1_000)).await;
    assert_eq!(tiny.get("thinking"), None);
}

/// MODEL-170
#[tokio::test]
async fn a_server_that_cuts_the_prompt_is_noticed() {
    let events = vec![
        json!({"choices": [{"index": 0, "delta": {"content": "a"}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 4_096, "completion_tokens": 1}}),
    ];
    let server = FakeModel::start([Reply::chunks(events.clone()), Reply::chunks(events)]).await.unwrap();
    let client = client(preset("ollama", server.url()));
    let long = request("my-model", vec![Message::user("some words of a long file ".repeat(5_000))]);
    let (events, _) = collect(&client, long).await;
    let notice = events.iter().find_map(|event| match event {
        ModelEvent::Notice { text } => Some(text.as_str()),
        _ => None,
    });
    assert!(notice.unwrap().contains("read only 4096 of about"), "{notice:?}");
    assert!(matches!(events.last(), Some(ModelEvent::Finish { .. })));
    let (events, _) = collect(&client, hello("my-model")).await;
    assert!(!events.iter().any(|event| matches!(event, ModelEvent::Notice { .. })));
}

/// Nobody can start Blink with a larger window, and it says when something doesn't fit. The same numbers
/// from a server of one's own are told.
#[tokio::test]
async fn only_a_server_of_ones_own_is_said_to_cut() {
    let events = vec![
        json!({"choices": [{"index": 0, "delta": {"content": "a"}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 100, "completion_tokens": 1}}),
    ];
    let server = FakeModel::start([Reply::chunks(events.clone()), Reply::chunks(events)]).await.unwrap();
    let own = Endpoint::openai_compatible("mine", format!("{}/v1", server.url()));
    for (endpoint, is_told) in [(preset("blink", server.url()), false), (own, true)] {
        let long = request("m", vec![Message::user("some words of a long file ".repeat(5_000))]);
        let (events, error) = collect(&client(endpoint), long).await;
        assert_eq!(error, None);
        let is_cut = |event: &ModelEvent| matches!(event, ModelEvent::Notice { text } if text.contains("read only 100 of"));
        assert_eq!(events.iter().any(is_cut), is_told, "{events:?}");
    }
}

/// MODEL-173, MODEL-226, MODEL-336
#[tokio::test]
async fn the_model_list_is_fetched_kept_and_not_needed() {
    let folder = tempfile::tempdir().unwrap();
    let options = || ClientOptions { cache_folder: Some(folder.path().to_owned()), ..options(&[]) };
    let server = FakeModel::start([]).await.unwrap();
    let rows = json!({"data": [{"id": "new/model", "context_window": 5000, "supported_parameters": ["tools"]},
        {"id": "~new/latest", "alias_target": {"slug": "deepseek/deepseek-v9"}}]});
    server.route("/v1/models", Reply::error(200, rows));
    let mut endpoint = preset("blink", server.url());
    endpoint.key = Key::Env(vec!["UNSET".into()]);
    let first = Client::new(endpoint.clone(), Net::new(Settings::default()), options());
    assert!(first.catalog().list().len() > 5, "the built-in list");
    assert_eq!(first.refresh_models().await, Ok(2), "without a key");
    assert_eq!(first.profile("~new/latest").family, "deepseek");
    drop(server);

    let second = Client::new(endpoint, Net::new(Settings::default()), options());
    assert_eq!(second.model("new/model").window(), (5000, false));
    assert!(second.refresh_models().await.unwrap_err().may_retry());
    assert_eq!(second.catalog().list().len(), 2, "the old list stays");
}

/// The first answer is held back until the second is in use: what it lists is older, also on disk.
#[tokio::test]
async fn a_slow_answer_never_replaces_a_newer_list() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let endpoint = preset("blink", &format!("http://{}", listener.local_addr().unwrap()));
    let with_cache = || ClientOptions { cache_folder: Some(folder.path().to_owned()), ..options(&[]) };
    let client = Client::new(endpoint.clone(), Net::new(Settings::default()), with_cache());
    let fetch = || {
        let client = client.clone();
        tokio::spawn(async move { client.refresh_models().await })
    };
    let lists = |model: &str| {
        let body = json!({"data": [{"id": model}]}).to_string();
        format!("HTTP/1.1 200 X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
    };
    let names =
        |client: &Client| client.catalog().list().iter().map(|model| model.id.clone()).collect::<Vec<_>>();
    // A question has no body, so it ends with its head.
    let asked = async || {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        stream
    };
    let slow = fetch();
    let mut first = asked().await;
    let quick = fetch();
    let mut second = asked().await;
    second.write_all(lists("ours/of-today").as_bytes()).await.unwrap();
    assert_eq!(quick.await.unwrap(), Ok(1));
    first.write_all(lists("ours/of-yesterday").as_bytes()).await.unwrap();
    assert_eq!(slow.await.unwrap(), Ok(1));
    assert_eq!(names(&client), ["ours/of-today"]);
    let later = Client::new(endpoint, Net::new(Settings::default()), with_cache());
    assert_eq!(names(&later), ["ours/of-today"], "the one on disk");
}

/// A model that was pulled in Ollama appears without any setting.
#[tokio::test]
async fn servers_on_this_machine_are_found_with_their_models() {
    let ollama = FakeModel::start([]).await.unwrap();
    ollama.route(
        "/v1/models",
        Reply::error(200, json!({"object": "list", "data": [{"id": "qwen4:30b", "object": "model"}]})),
    );
    let empty = FakeModel::start([]).await.unwrap();
    empty.route("/v1/models", Reply::error(200, json!({"data": []})));
    let endpoints = vec![
        preset("lmstudio", "http://127.0.0.1:9"),
        preset("llamacpp", empty.url()),
        preset("ollama", ollama.url()),
    ];
    assert!(endpoints.iter().all(Endpoint::is_local));
    let net = Net::new(Settings::default());
    let found = Client::find_running(endpoints, &net, &options(&[]), NO_HANG).await;
    assert_eq!(found.iter().map(|client| client.endpoint().id.as_str()).collect::<Vec<_>>(), ["ollama"]);
    assert_eq!(found[0].catalog().list()[0].id, "qwen4:30b");
    assert_eq!(found[0].profile("qwen4:30b").family, "qwen");

    // One that never answers is left out. If it held us up, this would never end.
    let silent = vec![preset("vllm", &silent_after("").await)];
    assert!(Client::find_running(silent, &net, &options(&[]), Duration::from_millis(50)).await.is_empty());
}

/// MODEL-260
#[tokio::test]
async fn the_price_of_an_interrupted_call_can_be_asked_for() {
    let server = FakeModel::start([]).await.unwrap();
    server.route("/generation", Reply::error(200, json!({"data": {"id": "gen-1", "total_cost": 0.0123}})));
    let mut endpoint = preset("blink", server.url());
    endpoint.generation_url = Some(format!("{}/generation?id={{id}}", server.url()));
    let client = client(endpoint);
    let cost = client.price_of("gen-1").await.unwrap().unwrap();
    assert!(cost.reported && cost.usd == 0.0123);
    assert_eq!(server.requests()[0].path, "/generation?id=gen-1");
    assert_eq!(client.price_of("x&key=1").await, Ok(None));
    assert_eq!(server.requests().len(), 1);
}

/// MODEL-067: many agents share one client.
#[tokio::test]
async fn fifty_calls_at_once_get_their_own_answers() {
    let server = FakeModel::start([]).await.unwrap();
    server.route("/v1/chat/completions", Reply::text("a b c"));
    let client = client(preset("blink", server.url()));
    let calls = (0..50).map(|n| {
        let client = client.clone();
        tokio::spawn(async move {
            let text = format!("{n} {}", "x".repeat(100_000));
            ask(&client, request("m", vec![Message::user(text)])).await.into_message().plain_text()
        })
    });
    for call in calls.collect::<Vec<_>>() {
        assert_eq!(call.await.unwrap(), "a b c");
    }
    let requests = server.requests();
    let whole = requests
        .iter()
        .filter(|r| r.body["messages"][1]["content"].as_str().is_some_and(|t| t.len() > 100_000));
    assert_eq!(whole.count(), 50);
}

/// MODEL-272
#[tokio::test]
async fn a_notice_is_told_once_in_a_conversation() {
    let server = FakeModel::start([]).await.unwrap();
    server.route("/v1/chat/completions", recorded("glm-5.4"));
    let client = client(preset("zai", server.url()));
    let told = async |conversation: &str| {
        // A level that this model doesn't have, so another one is taken.
        let mut request = hello("glm-5.4");
        request.effort = Some(Effort::Medium);
        request.conversation = Some(conversation.into());
        let (events, _) = collect(&client, request).await;
        events.iter().filter(|event| matches!(event, ModelEvent::Notice { .. })).count()
    };
    assert_eq!((told("a").await, told("a").await, told("b").await), (1, 0, 1));
}

#[tokio::test]
async fn an_answer_can_be_held_to_a_schema() {
    let server = FakeModel::start([Reply::text("{}"), Reply::text("{}")]).await.unwrap();
    let client = client(preset("blink", server.url()));
    let schema = json!({"type": "object", "properties": {}, "additionalProperties": false});
    let mut with = hello("zai/glm-5.4");
    with.output_schema = Some(schema.clone());
    ask(&client, with.clone()).await;
    let format = &server.requests()[0].body["response_format"];
    assert_eq!(format["json_schema"], json!({"name": "answer", "schema": schema, "strict": true}));

    client.catalog().define(ModelInfo {
        id: "zai/glm-5.4".into(),
        output_schema: Some(false),
        ..ModelInfo::default()
    });
    ask(&client, with).await;
    assert_eq!(server.requests()[1].body.get("response_format"), None::<&Value>);
}

/// MODEL-253: who chooses a model while another one stands in gets the one they chose.
#[tokio::test]
async fn a_chosen_model_ends_the_stand_in() {
    let busy = || Reply::error(529, json!({"error": {"message": "Overloaded"}}));
    let main = FakeModel::start([busy(), busy(), busy(), Reply::text("mine")]).await.unwrap();
    let other = FakeModel::start([Reply::text("theirs"), Reply::text("theirs")]).await.unwrap();
    let list = vec![(client(preset("vllm", other.url())), "stand-in".to_owned())];
    let fallback = Fallback::new(Providers::new("blink", client(preset("blink", main.url()))), list);
    let ask = async |model: &str| {
        let mut stream = fallback.stream(hello(model)).await?;
        let mut answer = Answer::default();
        while let Some(item) = std::future::poll_fn(|context| stream.as_mut().poll_next(context)).await {
            answer.push(&item?);
        }
        Ok::<_, ModelError>(answer.into_message().plain_text())
    };
    assert!(ask("first").await.is_err() && ask("first").await.is_err());
    assert_eq!(ask("first").await.unwrap(), "theirs", "at the third failure");
    assert_eq!(ask("first").await.unwrap(), "theirs", "and as long as the work goes on");
    assert_eq!(ask("chosen").await.unwrap(), "mine");
    assert_eq!(main.requests().last().unwrap().body["model"], "chosen");
}

/// MODEL-250: a limit that ends in an hour is no reason to wait. What only the person can
/// solve is never passed on.
#[tokio::test]
async fn a_long_wait_goes_to_the_stand_in_and_a_missing_payment_does_not() {
    let limit =
        Reply::error(429, json!({"error": {"message": "Used up"}})).with_header("retry-after", "3600");
    let unpaid = Reply::error(402, json!({"error": {"message": "No money"}}));
    let main = FakeModel::start([limit, unpaid]).await.unwrap();
    let other = FakeModel::start([Reply::text("theirs")]).await.unwrap();
    let list = vec![(client(preset("vllm", other.url())), "stand-in".to_owned())];
    let fallback = Fallback::new(Providers::new("blink", client(preset("blink", main.url()))), list);
    assert!(fallback.stream(hello("m")).await.is_ok());
    assert_eq!((main.requests().len(), other.requests().len()), (1, 1));
    let next = request("m", vec![Message::user("hi"), Message::assistant("theirs"), Message::user("more")]);
    assert!(matches!(fallback.stream(next).await, Err(ModelError::Payment { .. })));
    assert_eq!(other.requests().len(), 1);
}

#[tokio::test]
async fn yes_or_no_questions_are_answered_with_probabilities() {
    let answers = json!({"answers": [{"type": "predicate", "name": "red", "probability": 0.75}]});
    let busy = Reply::error(429, json!({"error": {"message": "slow down"}}));
    let server = FakeModel::start([Reply::json(answers), busy]).await.unwrap();
    let request = DecisionRequest {
        model: "acme/yes".into(),
        input: "a rose".into(),
        questions: vec![Question { name: "red".into(), instructions: "Is it red?".into() }],
        keep_nothing: false,
    };
    let client = client(preset("vercel", server.url()));
    let patience = Duration::from_secs(20);
    assert_eq!(client.decide(&request, patience).await.unwrap().answers[0].yes, Some(0.75));
    assert!(matches!(client.decide(&request, patience).await, Err(ModelError::RateLimited { .. })));
    let sent = &server.requests()[0];
    assert_eq!(sent.path, "/v1/decisions");
    assert_eq!(sent.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    assert_eq!(sent.body["questions"][0]["instructions"], "Is it red?");

    // One that has no such models isn't sent anything.
    let other = FakeModel::start([]).await.unwrap();
    let client = self::client(preset("deepseek", other.url()));
    assert!(matches!(client.decide(&request, patience).await, Err(ModelError::BadRequest { .. })));
    assert!(other.requests().is_empty());
}

/// Nobody who works with Claude expects OpenAI to hear the end of it.
#[tokio::test]
async fn the_small_model_beside_the_work_is_of_the_same_maker() {
    let client =
        |endpoint: Endpoint| Client::new(endpoint, Net::new(Settings::default()), ClientOptions::default());
    let blink = client(Endpoint::blink());
    let ids = [
        "anthropic/claude-opus-5.6",
        "anthropic/claude-haiku-5.5",
        "openai/gpt-6-luna",
        "google/gemini-3.5-flash-lite",
        "deepseek/deepseek-v4.1-flash-1214",
        "zai/glm-5.3-flash",
        "moonshotai/kimi-k3.2-flash",
        "alibaba/qwen3.8-flash",
        "spacexai/grok-4.7",
    ];
    let asked = blink.catalog().ask();
    let list = json!({"data": ids.map(|id| json!({"id": id, "type": "language"}))});
    blink.catalog().accept(&asked, &list).unwrap();
    for (model, small) in [
        ("anthropic/claude-opus-5.6", Some("anthropic/claude-haiku-5.5")),
        ("openai/gpt-6.3-astra", Some("openai/gpt-6-luna")),
        ("google/gemini-4-neon", Some("google/gemini-3.5-flash-lite")),
        ("deepseek/deepseek-v4.1-flash-1214", Some("deepseek/deepseek-v4.1-flash-1214")),
        ("zai/glm-5.4", Some("zai/glm-5.3-flash")),
        ("moonshotai/kimi-k3.1-pro", Some("moonshotai/kimi-k3.2-flash")),
        ("alibaba/qwen4-max", Some("alibaba/qwen3.8-flash")),
        ("spacexai/grok-4.7", None),
        ("openai/gpt-oss-120b", None),
    ] {
        assert_eq!(blink.small_beside(model).as_deref(), small, "{model}");
    }
    // A provider writes the names in its own way, and has it or hasn't.
    let proxy = client(Endpoint::openai_compatible("hub", "http://127.0.0.1:9/v1"));
    assert_eq!(proxy.small_beside("claude-opus-5-6"), None, "nobody knows what it has");
    let asked = proxy.catalog().ask();
    let list = json!({"data": [{"id": "claude-haiku-5-5"}, {"id": "other/gpt-6-luna"}]});
    proxy.catalog().accept(&asked, &list).unwrap();
    assert_eq!(proxy.small_beside("claude-opus-5-6").as_deref(), Some("claude-haiku-5-5"));
    assert_eq!(proxy.small_beside("gpt-6.2-sol"), None, "that one is somebody else's");
}
