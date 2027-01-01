//! What is behind an address: scripted servers of every kind, honest and not.
#![allow(clippy::unwrap_used)]

mod support;

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use blinkcode_models::{
    Client, ClientOptions, Endpoint, Format, ModelInfo, Prices, Rates,
    look::{Asked, Kind, Seen, Trouble, look_at, price_of_a_try, read_address, try_answer, try_tool},
};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::Secret;
use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const KEY: &str = "sk-test-0123456789";

/// Answers what it was told to, and to everything else that there is no such place.
struct Host {
    url: String,
    /// Method and path, and the headers in small letters.
    asked: Arc<Mutex<Vec<(String, String)>>>,
}

type Answers = Vec<(&'static str, u16, String)>;

impl Host {
    /// `wants` is a header line in small letters without which nothing is said.
    async fn start(answers: Answers, wants: Option<&'static str>) -> Self {
        Self::start_as(answers, wants, false).await
    }

    /// With an open list, only the forms want the header.
    async fn start_as(answers: Answers, wants: Option<&'static str>, has_open_list: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 16_384];
                let size = stream.read(&mut request).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&request[..size]).into_owned();
                let head = text.split("\r\n\r\n").next().unwrap().to_owned();
                let mut words = head.split(' ');
                let place = format!("{} {}", words.next().unwrap(), words.next().unwrap_or_default());
                let headers = head.to_lowercase();
                let found = answers.iter().find(|(known, ..)| *known == place);
                let (status, body) = match found {
                    _ if !(has_open_list && place.starts_with("GET"))
                        && wants.is_some_and(|line| !headers.contains(line)) =>
                    {
                        (401, json!({"error": {"message": format!("bad key {KEY}")}}).to_string())
                    }
                    Some((_, status, body)) => (*status, body.clone()),
                    None => (404, json!({"detail": "Not Found"}).to_string()),
                };
                seen.lock().unwrap().push((place, headers));
                let kind = if body.starts_with('<') { "text/html" } else { "application/json" };
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nlocation: /elsewhere\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all((head + &body).as_bytes()).await.ok();
                stream.shutdown().await.ok();
            }
        });
        Self { url, asked }
    }

    async fn look(&self, path: &str, key: bool, format: Option<Format>) -> Result<Seen, Trouble> {
        look(&format!("{}{path}", self.url), key, format).await
    }
}

async fn look(address: &str, key: bool, format: Option<Format>) -> Result<Seen, Trouble> {
    let base_url = read_address(address)?;
    let key = key.then(|| Secret::new(KEY));
    let asked =
        Asked { base_url, key, key_header: None, headers: BTreeMap::new(), query: BTreeMap::new(), format };
    look_at(&asked, &Net::new(Settings::default())).await
}

fn list() -> String {
    json!({"object": "list", "data": [{"id": "small", "object": "model"}]}).to_string()
}

fn missing() -> String {
    json!({"error": {"message": "`model` is required"}}).to_string()
}

fn kinds(seen: &Seen) -> Vec<Kind> {
    seen.notes.iter().map(|note| note.kind.clone()).collect()
}

/// F-0694: each of the three forms is found without a request a model would answer.
#[tokio::test]
async fn the_forms_are_found_without_asking_a_model() {
    let all: [(&str, &str, Format); 3] = [
        ("POST /v1/chat/completions", "/v1/chat/completions", Format::Chat),
        ("POST /v1/responses", "/v1/responses", Format::Responses),
        ("POST /v1/messages", "/v1/messages", Format::Messages),
    ];
    for (place, path, format) in all {
        let host = Host::start(
            vec![("GET /v1/models", 200, list()), (place, 400, missing())],
            Some("bearer sk-test"),
        )
        .await;
        // As typed, with the version, and as the documentation shows it.
        for typed in ["", "/", "/v1", path] {
            let seen = host.look(typed, true, None).await.unwrap();
            assert_eq!(seen.endpoint.formats, [format], "{typed}");
            assert_eq!(seen.endpoint.base_url, format!("{}/v1", host.url), "{typed}");
            assert_eq!(seen.address_changed, typed != "/v1", "{typed}");
            assert_eq!((seen.models[0].id.as_str(), seen.models.len()), ("small", 1));
            assert_eq!(seen.endpoint.key_header, None);
        }
        for (place, _) in host.asked.lock().unwrap().iter().filter(|(place, _)| place.starts_with("POST")) {
            assert!(!place.contains("small"), "{place}");
        }
    }
}

/// F-0694: `/v1` is missing, and the sentence has the right address.
#[tokio::test]
async fn a_missing_version_is_added_and_said() {
    let answers =
        || vec![("GET /llm/v1/models", 200, list()), ("POST /llm/v1/chat/completions", 422, missing())];
    let host = Host::start(answers(), None).await;
    let seen = host.look("/llm", false, None).await.unwrap();
    let right = format!("{}/llm/v1", host.url);
    assert_eq!(kinds(&seen), [Kind::WrongPath { right: right.clone() }]);
    assert!(seen.notes[0].message.contains(&right), "{}", seen.notes[0]);
    assert_eq!(seen.endpoint.url(Format::Chat), format!("{right}/chat/completions"));
}

#[tokio::test]
async fn the_header_for_the_key_is_found_by_trying() {
    let answers = vec![("GET /v1/models", 200, list()), ("POST /v1/messages", 400, missing())];
    let host = Host::start(answers, Some("x-api-key: sk-test")).await;
    let seen = host.look("", true, None).await.unwrap();
    assert_eq!(seen.endpoint.key_header.as_deref(), Some("x-api-key"));
    assert_eq!(seen.endpoint.formats, [Format::Messages]);
    // Whatever came of it, the key was in one header at a time.
    for (place, headers) in host.asked.lock().unwrap().iter() {
        assert!(!(headers.contains("authorization") && headers.contains("x-api-key")), "{place}");
    }
}

/// F-0694: a wrong key and a missing one have their own sentences, and none holds the key.
#[tokio::test]
async fn a_wrong_key_and_a_missing_one_are_told_apart() {
    let host = Host::start(vec![("GET /v1/models", 200, list())], Some("bearer another")).await;
    let wrong = host.look("/v1", true, None).await.unwrap_err();
    let missing = host.look("/v1", false, None).await.unwrap_err();
    assert_eq!((&wrong.kind, &missing.kind), (&Kind::WrongKey, &Kind::NeedsKey));
    assert!(!wrong.message.contains(KEY) && wrong.message.contains("rejected this key"), "{wrong}");
}

/// Google answers a wrong key with 400, as others answer a request that isn't whole.
#[tokio::test]
async fn a_wrong_key_is_known_by_its_words_where_the_number_says_something_else() {
    let says = json!({"error": {"code": 400, "message": "Please pass a valid API key"}}).to_string();
    let host = Host::start(vec![("GET /v1/models", 400, says)], None).await;
    let wrong = host.look("/v1", true, None).await.unwrap_err();
    assert!(wrong.kind == Kind::WrongKey && wrong.message.contains("rejected this key"), "{wrong}");
}

/// A list for everybody, and forms that want a key: it is the key, and not the address.
#[tokio::test]
async fn a_list_for_everybody_says_nothing_about_the_key() {
    let answers = || vec![("GET /v1/models", 200, list()), ("POST /v1/chat/completions", 400, missing())];
    for typed in ["", "/v1"] {
        let host = Host::start_as(answers(), Some("bearer another"), true).await;
        let wrong = host.look(typed, true, None).await.unwrap_err();
        assert!(wrong.kind == Kind::WrongKey && wrong.message.contains("rejected this key"), "{wrong}");
        assert_eq!(host.look(typed, false, None).await.unwrap_err().kind, Kind::NeedsKey);
        // The right header for the key is found at the forms then.
        let host = Host::start_as(answers(), Some("x-api-key: sk-test"), true).await;
        let seen = host.look(typed, true, None).await.unwrap();
        assert_eq!((seen.endpoint.key_header.as_deref(), seen.models.len()), (Some("x-api-key"), 1));
    }
}

/// A gateway that fails with JSON for every address it doesn't know. The key is what's wrong, and
/// none of the three forms is there.
#[tokio::test]
async fn a_gateway_that_fails_everywhere_proves_nothing() {
    let failure = || json!({"error": {"message": "bad gateway"}}).to_string();
    let refusal = || json!({"error": {"message": "no such key"}}).to_string();
    let mut places = vec![("GET /v1/models", 401, refusal())];
    for place in [
        "GET /api/v1/models",
        "GET /openai/v1/models",
        "GET /models",
        "POST /api/v1/chat/completions",
        "POST /api/v1/responses",
        "POST /api/v1/messages",
        "POST /chat/completions",
        "POST /responses",
        "POST /anthropic/v1/messages",
    ] {
        places.push((place, 502, failure()));
    }
    let host = Host::start(places.clone(), None).await;
    // With the version in it that is the address they meant, and nothing else is asked.
    assert_eq!(host.look("/v1", true, None).await.unwrap_err().kind, Kind::WrongKey);
    assert_eq!(host.asked.lock().unwrap().len(), 2, "one for each header a key can be in");
    assert_eq!(host.look("", true, None).await.unwrap_err().kind, Kind::WrongKey);
    // Nor does somebody who takes every empty request make up for a refused key.
    places.push(("POST /openai/v1/chat/completions", 400, missing()));
    let host = Host::start(places, None).await;
    assert_eq!(host.look("", true, None).await.unwrap_err().kind, Kind::WrongKey);
}

/// Azure's older addresses: a header of their own for the key, and a version behind each address.
#[tokio::test]
async fn a_named_header_and_a_query_go_along() {
    let answers = vec![
        ("GET /openai/v1/models?api-version=2026-10", 200, list()),
        ("POST /openai/v1/chat/completions?api-version=2026-10", 400, missing()),
    ];
    let host = Host::start(answers, Some("api-key: sk-test")).await;
    let ask = async |key: &str, typed: &str, query: &[(&str, &str)]| {
        let asked = Asked {
            base_url: read_address(&format!("{}{typed}", host.url)).unwrap(),
            key: Some(Secret::new(key)),
            key_header: Some("api-key".into()),
            headers: BTreeMap::new(),
            query: query.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect(),
            format: None,
        };
        look_at(&asked, &Net::new(Settings::default())).await
    };
    let said = ask(KEY, "/openai/v1", &[("api-version", "2026-10")]).await.unwrap();
    let pasted = ask(KEY, "/openai/v1/chat/completions?api-version=2026-10", &[]).await.unwrap();
    for seen in [said, pasted] {
        assert_eq!(seen.endpoint.key_header.as_deref(), Some("api-key"));
        assert_eq!(seen.endpoint.query["api-version"], "2026-10");
        assert_eq!((seen.endpoint.formats.as_slice(), seen.models.len()), (&[Format::Chat][..], 1));
    }
    let wrong = ask("sk-of-somebody-else", "/openai/v1", &[]).await.unwrap_err();
    assert_eq!(wrong.kind, Kind::WrongKey, "it is not said to be missing");
}

/// It says Chat Completions and speaks Messages.
#[tokio::test]
async fn a_server_that_speaks_another_form_than_was_said() {
    let answers = vec![("GET /v1/models", 200, list()), ("POST /v1/messages", 400, missing())];
    let host = Host::start(answers, None).await;
    let seen = host.look("/v1", false, Some(Format::Chat)).await.unwrap();
    assert_eq!(kinds(&seen), [Kind::OtherForm { speaks: vec![Format::Messages] }]);
    assert_eq!(seen.notes[0].message, "This server supports Messages instead of Chat Completions");
    assert!(host.look("/v1", false, Some(Format::Messages)).await.unwrap().notes.is_empty());
}

#[tokio::test]
async fn a_server_without_a_list_is_found_by_its_forms() {
    let host = Host::start(vec![("POST /v1/chat/completions", 400, missing())], None).await;
    let seen = host.look("/v1", false, None).await.unwrap();
    assert!(seen.models.is_empty() && kinds(&seen) == [Kind::NoList], "{seen:?}");
}

/// Forms in places of their own, as some makers have them.
#[tokio::test]
async fn messages_in_a_place_of_its_own() {
    let answers = vec![
        ("GET /v1/models", 200, list()),
        ("POST /v1/chat/completions", 400, missing()),
        ("POST /anthropic/v1/messages", 400, missing()),
    ];
    let host = Host::start(answers, None).await;
    let seen = host.look("/v1", false, None).await.unwrap();
    assert_eq!(seen.endpoint.formats, [Format::Chat]);
    assert_eq!(seen.endpoint.url(Format::Messages), format!("{}/anthropic/v1/messages", host.url));
}

/// Servers that are none: a page for people, one that says yes to everything, and LM Studio, which
/// has a 200 for every wrong address.
#[tokio::test]
async fn what_is_no_server_of_models() {
    let page = "<!doctype html><h1>Welcome</h1>".to_owned();
    let yes = json!({"status": "ok"}).to_string();
    let odd = json!({"error": "Unexpected endpoint or method. (POST /v1/messages)"}).to_string();
    for body in [page, yes] {
        let places =
            ["GET /v1/models", "POST /v1/chat/completions", "POST /v1/responses", "POST /v1/messages"];
        let host = Host::start(places.map(|place| (place, 200, body.clone())).to_vec(), None).await;
        let none = host.look("", false, None).await.unwrap_err();
        assert_eq!(none.kind, Kind::NoModels, "{body}: {none}");
    }
    let host = Host::start(
        vec![
            ("GET /v1/models", 200, list()),
            ("POST /v1/chat/completions", 400, missing()),
            ("POST /v1/messages", 200, odd),
        ],
        None,
    )
    .await;
    assert_eq!(host.look("/v1", false, None).await.unwrap().endpoint.formats, [Format::Chat]);
}

/// Servers of one's own often take an empty request and answer it. The list of models is the proof then, and the form
/// is the one they nearly all speak, or the one the settings name.
#[tokio::test]
async fn a_server_that_answers_an_empty_request_counts_by_its_list() {
    let stream = "data: {\"choices\": []}\n\ndata: [DONE]\n\n".to_owned();
    let empty = json!({"object": "chat.completion", "choices": []}).to_string();
    let places = ["POST /v1/chat/completions", "POST /v1/responses", "POST /v1/messages"];
    for body in [stream, empty] {
        let answers = || places.map(|place| (place, 200, body.clone())).to_vec();
        for (said, form) in [(None, Format::Chat), (Some(Format::Messages), Format::Messages)] {
            let with_list = [vec![("GET /v1/models", 200, list())], answers()].concat();
            let host = Host::start(with_list, None).await;
            for path in ["/v1", ""] {
                let seen = host.look(path, true, said).await.unwrap();
                assert_eq!(seen.endpoint.formats, [form], "{path} {body}");
                assert!(!seen.models.is_empty(), "{path} {body}");
            }
        }
        // Without a list it may be anything that says yes to everybody.
        let host = Host::start(answers(), None).await;
        assert_eq!(host.look("/v1", true, None).await.unwrap_err().kind, Kind::NoModels, "{body}");
    }
    // A list alone is not enough: nobody takes a request there.
    let host = Host::start(vec![("GET /v1/models", 200, list())], None).await;
    assert_eq!(host.look("/v1", true, None).await.unwrap_err().kind, Kind::NoModels);
}

/// The key goes nowhere else: a redirect is told, and not followed.
#[tokio::test]
async fn a_redirect_ends_the_look() {
    let host = Host::start(vec![("GET /v1/models", 307, String::new())], None).await;
    let trouble = host.look("/v1", true, None).await.unwrap_err();
    assert_eq!(trouble.kind, Kind::InBetween, "{trouble}");
    assert_eq!(host.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn nobody_there_and_no_such_name() {
    // Nobody is at port 9. One that was just closed can be given to the caller itself, who then reads its own
    // request as the answer.
    let trouble = look("localhost:9", true, None).await.unwrap_err();
    assert_eq!(trouble.kind, Kind::NobodyThere, "{trouble}");
    let trouble = look("https://nobody.invalid", true, None).await.unwrap_err();
    // The machine that runs this may have no network.
    assert!(matches!(trouble.kind, Kind::UnknownName | Kind::Offline), "{trouble}");
}

/// LiteLLM has windows and prices in a list of its own, with numbers for one token.
#[tokio::test]
async fn windows_and_prices_come_from_the_gateway_where_it_has_them() {
    let info = json!({"data": [
        {"model_name": "team-fast", "litellm_params": {"model": "openai/x"}, "model_info": {"id": "9f", "mode": "chat",
            "max_input_tokens": 200_000, "max_output_tokens": 32_000, "input_cost_per_token": 0.000_002,
            "output_cost_per_token": 0.000_01, "cache_read_input_token_cost": 0.000_000_2,
            "supports_function_calling": true, "supports_vision": false}},
        {"model_name": "team-free", "model_info": {"mode": "chat", "input_cost_per_token": 0, "output_cost_per_token": 0}},
        {"model_name": "vectors", "model_info": {"mode": "embedding"}},
    ]});
    let answers = vec![
        ("GET /v1/models", 200, list()),
        ("GET /model/info", 200, info.to_string()),
        ("POST /v1/chat/completions", 400, missing()),
    ];
    let seen = Host::start(answers, None).await.look("/v1", false, None).await.unwrap();
    let names: Vec<&str> = seen.models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(names, ["team-fast", "team-free"]);
    let fast = &seen.models[0];
    let base = Rates { input: 2.0, output: 10.0, cache_read: Some(0.2), cache_write: None };
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let rates = fast.prices.as_ref().unwrap().base;
    assert!(close(rates.input, base.input) && close(rates.output, base.output), "{rates:?}");
    assert!(close(rates.cache_read.unwrap(), 0.2), "{rates:?}");
    assert_eq!((fast.context_window, fast.max_output), (Some(200_000), Some(32_000)));
    assert_eq!((fast.tools, fast.images), (Some(true), Some(false)));
    assert_eq!(seen.models[1].prices, None, "a price of zero is one it doesn't know");
}

#[test]
fn addresses_as_people_type_them() {
    let read = |text: &str| read_address(text).map(|url| url.as_str().trim_end_matches('/').to_owned());
    for (typed, address) in [
        ("llm.example.com", "https://llm.example.com"),
        (" https://llm.example.com/v1/ ", "https://llm.example.com/v1"),
        ("localhost:8000", "http://localhost:8000"),
        ("192.168.1.20:1234/v1", "http://192.168.1.20:1234/v1"),
        ("gpu.local:8000", "http://gpu.local:8000"),
        ("\"https://a.example/openai/v1/chat/completions\"", "https://a.example/openai/v1/chat/completions"),
        ("[::1]:8080", "http://[::1]:8080"),
    ] {
        assert_eq!(read(typed).unwrap(), address, "{typed}");
    }
    for typed in ["", "hello", "two words.example", "ftp://a.example", "https://me:hunter2@a.example"] {
        let trouble = read(typed).unwrap_err();
        assert!(
            trouble.kind == Kind::NoAddress && !trouble.message.contains("hunter2"),
            "{typed}: {trouble}"
        );
    }
}

/// Over a network without protection nobody gets to read a key.
#[tokio::test]
async fn a_key_is_not_sent_in_the_open() {
    let trouble = look("http://llm.example.com/v1", true, None).await.unwrap_err();
    assert!(trouble.kind == Kind::NoAddress && trouble.message.contains("https://"), "{trouble}");
}

/// The tries are real requests, so they say before what they cost at most.
#[tokio::test]
async fn a_try_shows_an_answer_a_call_and_a_price() {
    let base = Rates { input: 1.0, output: 10.0, ..Rates::default() };
    let priced = ModelInfo { prices: Some(Prices { base, tiers: Vec::new() }), ..ModelInfo::default() };
    let most = price_of_a_try(&priced).unwrap();
    assert!((most - 0.0104).abs() < 1e-9, "{most}");
    assert_eq!(price_of_a_try(&ModelInfo::default()), None);

    let answers_only = || Reply::text("heron");
    let server = FakeModel::start([
        Reply::text("ready"),
        Reply::tool_calls(&[("c1", "note", json!({"word": "Heron"}))]),
        answers_only(),
        Reply::error(400, json!({"error": {"message": "small does not support tools"}})),
        Reply::error(401, json!({"error": {"message": format!("bad key {KEY}")}})),
    ])
    .await
    .unwrap();
    let endpoint =
        Endpoint::openai_compatible("mine", format!("{}/v1", server.url())).with_key(Secret::new(KEY));
    let client = Client::new(endpoint, Net::new(Settings::default()), ClientOptions::default());
    assert_eq!(try_answer(&client, "small").await.unwrap().answer, "ready");
    let called = try_tool(&client, "small").await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&called.answer).unwrap(), json!({"word": "Heron"}));
    for _ in 0..2 {
        assert_eq!(try_tool(&client, "small").await.unwrap_err().kind, Kind::NoTools);
    }
    let wrong = try_answer(&client, "small").await.unwrap_err();
    assert!(wrong.kind == Kind::WrongKey && !wrong.message.contains(KEY), "{wrong}");
    // Within what was said before.
    assert!(server.requests().iter().all(|request| request.body["max_tokens"].as_u64() <= Some(1_000)));
}

/// A host we know by heart brings its quirks along.
#[test]
fn quirks_are_data_and_understood_in_two_spellings() {
    let mut endpoint = Endpoint::openai_compatible("mine", "https://a.example/v1");
    let fields = json!({
        "maxTokensField": "max_completion_tokens", "reasoningField": "reasoning", "requireReasoning": true,
        "requireFinishReason": false, "requireAssistantAfterTool": true, "supportsPromptCacheKey": true,
        "streamUsage": false, "cacheFormat": "alibaba", "requireSignature": true, "refuses": ["store"],
        "body": {"service_tier": "flex"}, "reasoning": "effort", "nonsense": 1, "parallelToolCalls": "yes",
    });
    let complaints = endpoint.dialect.change(fields.as_object().unwrap());
    assert_eq!(complaints.len(), 2, "{complaints:?}");
    assert!(complaints.iter().any(|text| text.contains("`nonsense`")), "{complaints:?}");
    let dialect = &endpoint.dialect;
    assert_eq!(
        (dialect.max_tokens_field.as_str(), dialect.reasoning_field.as_str()),
        ("max_completion_tokens", "reasoning")
    );
    assert_eq!(dialect.conversation_field.as_deref(), Some("prompt_cache_key"));
    assert!(dialect.ends_without_reason && dialect.assistant_after_results && dialect.signature_required);
    assert!(!dialect.ask_for_usage && dialect.reasoning_required == Some(true));
    assert_eq!(
        (dialect.refuses.as_slice(), &dialect.body["service_tier"]),
        (&["store".to_owned()][..], &json!("flex"))
    );
}

#[tokio::test]
async fn a_slow_server_is_waited_for() {
    let slow = Reply::json(json!({"data": [{"id": "small"}]})).with_pause(Duration::from_secs(1));
    let server = FakeModel::start([]).await.unwrap();
    server.route("/v1/models", slow);
    server.route("/v1/chat/completions", Reply::error(400, json!({"error": "`model` is required"})));
    let seen = look(&format!("{}/v1", server.url()), false, None).await.unwrap();
    assert_eq!(seen.models[0].id, "small");
}
