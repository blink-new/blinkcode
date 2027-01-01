//! What our own code adds to a model call: reading an answer, and writing a long history.
//! `cargo bench -p blinkcode-models`. The limits are in docs/performance.md.
#![allow(clippy::print_stdout, clippy::unwrap_used)]

use std::{
    hint::black_box,
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_api::ModelClient;
use blinkcode_models::{Client, ClientOptions, Endpoint, Format, decode_pieces};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{Message, ModelRequest, Part, Role, Secret, ToolCall, ToolResult};
use serde_json::{Value, json};

const EVENTS: usize = 1_000;

/// The middle one of many runs, so that one interruption doesn't count.
fn measure(mut run: impl FnMut()) -> Duration {
    let mut times: Vec<Duration> = (0..61)
        .map(|_| {
            let started = Instant::now();
            run();
            started.elapsed()
        })
        .collect();
    times.sort_unstable();
    times[times.len() / 2]
}

fn chat() -> Vec<u8> {
    let event = |delta: Value| {
        json!({"id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1_798_640_773, "model": "zai/glm-5.4",
               "choices": [{"index": 0, "delta": delta, "logprobs": null, "finish_reason": null}], "system_fingerprint": "fp"})
    };
    let mut out = String::new();
    for n in 0..EVENTS {
        let delta = match n % 3 {
            0 if n < EVENTS / 2 => json!({"reasoning": " a thought", "reasoning_details":
                [{"type": "reasoning.text", "text": " a thought", "format": "unknown", "index": 0}]}),
            1 if n >= EVENTS / 2 => {
                json!({"tool_calls": [{"index": 0, "function": {"arguments": "abc def"}}]})
            }
            _ => json!({"content": " and a word"}),
        };
        out.push_str(&format!("data: {}\n\n", event(delta)));
    }
    out.push_str(
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
    );
    out.into_bytes()
}

fn named(start: &[Value], delta: Value, end: &[Value]) -> Vec<u8> {
    let events = start.iter().chain(std::iter::repeat_n(&delta, EVENTS)).chain(end);
    events
        .map(|event| format!("event: {}\ndata: {event}\n\n", event["type"].as_str().unwrap()))
        .collect::<String>()
        .into()
}

fn long_history() -> Vec<Arc<Message>> {
    let file = "    let total = items.iter().map(|item| item.price).sum::<u64>();\n".repeat(120);
    let mut messages = vec![Arc::new(Message::user("Fix the bug."))];
    for n in 0..500 {
        let id = format!("call_{n}");
        let call = ToolCall {
            id: id.clone(),
            name: "Read".into(),
            arguments: json!({"file_path": format!("src/{n}.rs")}).to_string(),
        };
        messages.push(Arc::new(Message {
            role: Role::Assistant,
            parts: vec![Part::Text { text: "Next.".into() }, Part::ToolCall(call)],
        }));
        messages.push(Arc::new(Message {
            role: Role::Tool,
            parts: vec![Part::ToolResult(ToolResult::ok(id, file.clone()))],
        }));
    }
    messages
}

fn main() {
    let messages = named(
        &[
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        ],
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": " and a word"}}),
        &[
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
            json!({"type": "message_stop"}),
        ],
    );
    let responses = named(
        &[json!({"type": "response.created", "response": {"id": "r"}})],
        json!({"type": "response.output_text.delta", "item_id": "msg_1", "output_index": 0, "content_index": 0, "delta": " and a word"}),
        &[json!({"type": "response.completed", "response": {"status": "completed"}})],
    );
    for (name, format, bytes) in [
        ("chat", Format::Chat, chat()),
        ("messages", Format::Messages, messages),
        ("responses", Format::Responses, responses),
    ] {
        let time = measure(|| {
            let items = decode_pieces(format, "zai/glm-5.4", None, bytes.chunks(1_460));
            assert!(items.last().unwrap().is_ok());
            black_box(items);
        });
        println!("read {EVENTS} events, {name}: {time:?}");
    }

    // Nobody listens there, so this is all our own work up to the first packet.
    let history = long_history();
    let size: usize = history.iter().map(|message| format!("{message:?}").len()).sum();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    for (id, model) in
        [("deepseek", "deepseek-v4.1-flash"), ("anthropic", "claude-opus-5-6"), ("openai", "gpt-6.2-sol")]
    {
        let mut endpoint = Endpoint::preset(id).unwrap().with_key(Secret::new("key"));
        endpoint.base_url = "http://127.0.0.1:9/v1".into();
        endpoint.urls.clear();
        let client = Client::new(endpoint, Net::new(Settings::default()), ClientOptions::default());
        let request = ModelRequest {
            model: model.into(),
            conversation: None,
            system: "Be good.".into(),
            messages: history.clone(),
            tools: vec![],
            effort: None,
            temperature: None,
            max_output_tokens: None,
            output_schema: None,
            needs_price: false,
        };
        runtime.block_on(client.stream(request.clone())).err().unwrap();
        let time = measure(|| {
            runtime.block_on(client.stream(request.clone())).err().unwrap();
        });
        println!("write a history of {} MB, {id}: {time:?}", size / 1_000_000);
    }
}
