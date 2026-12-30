//! A bounded, read-only three-turn check of the five gateway wire formats.
//!
//! The key is read from standard input. This program never runs a tool and never opens a file.

use std::{
    io::{self, Read, Write},
    sync::Arc,
    time::Duration,
};

use blinkcode_api::{ModelClient, ModelError};
use blinkcode_models::{Client, ClientOptions, Endpoint};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{
    Cost, Effort, Message, ModelEvent, ModelRequest, Part, Role, Secret, ToolCall, ToolContent, ToolResult,
    ToolSpec, Usage,
};
use futures_util::StreamExt;
use serde_json::{Value, json};

const TOOL_NAME: &str = "Read";

struct Answer {
    message: Message,
    usage: Usage,
    cost: Option<Cost>,
    fixture: Vec<Value>,
}

impl Default for Answer {
    fn default() -> Self {
        Self {
            message: Message { role: Role::Assistant, parts: Vec::new() },
            usage: Usage::default(),
            cost: None,
            fixture: Vec::new(),
        }
    }
}

fn request(model: &str, conversation: &str, messages: &[Message], tools: &[ToolSpec]) -> ModelRequest {
    ModelRequest {
        model: model.to_owned(),
        conversation: Some(conversation.to_owned()),
        system: "This is a bounded protocol check. Never run tools or request access to a machine.".into(),
        messages: messages.iter().cloned().map(Arc::new).collect(),
        tools: tools.to_owned(),
        effort: Some(Effort::Low),
        temperature: None,
        max_output_tokens: Some(300),
        output_schema: None,
    }
}

async fn answer(client: &Client, request: ModelRequest) -> Result<Answer, ModelError> {
    let mut stream = client.stream(request).await?;
    let mut answer =
        Answer { message: Message { role: Role::Assistant, parts: Vec::new() }, ..Answer::default() };
    let mut calls: Vec<usize> = Vec::new();
    while let Some(event) = stream.next().await {
        let event = event?;
        answer.fixture.push(fixture(&event));
        match event {
            ModelEvent::TextDelta { text } => append_text(&mut answer.message.parts, text),
            ModelEvent::ReasoningDelta { text } => append_reasoning(&mut answer.message.parts, text),
            ModelEvent::ReasoningOpaque { value } => {
                if let Some(Part::Reasoning { opaque, .. }) = answer.message.parts.last_mut() {
                    *opaque = Some(value);
                }
            }
            ModelEvent::ToolCallStart { id, name, .. } => {
                calls.push(answer.message.parts.len());
                answer.message.parts.push(Part::ToolCall(ToolCall { id, name, arguments: String::new() }));
            }
            ModelEvent::ToolCallDelta { index, arguments } => {
                if let Some(Part::ToolCall(call)) =
                    calls.get(index).and_then(|at| answer.message.parts.get_mut(*at))
                {
                    call.arguments.push_str(&arguments);
                }
            }
            ModelEvent::Usage { usage, cost } => {
                answer.usage = usage;
                answer.cost = cost;
            }
            ModelEvent::Start { .. }
            | ModelEvent::ToolCallEnd { .. }
            | ModelEvent::Notice { .. }
            | ModelEvent::Finish { .. } => {}
        }
    }
    Ok(answer)
}

fn append_text(parts: &mut Vec<Part>, text: String) {
    match parts.last_mut() {
        Some(Part::Text { text: all }) => all.push_str(&text),
        _ => parts.push(Part::Text { text }),
    }
}

fn append_reasoning(parts: &mut Vec<Part>, text: String) {
    match parts.last_mut() {
        Some(Part::Reasoning { text: all, .. }) => all.push_str(&text),
        _ => parts.push(Part::Reasoning { text, opaque: None }),
    }
}

fn fixture(event: &ModelEvent) -> Value {
    match event {
        ModelEvent::Start { model, .. } => json!({"type":"start", "model":model}),
        ModelEvent::TextDelta { text } => json!({"type":"text", "text":text}),
        ModelEvent::ReasoningDelta { text } => json!({"type":"reasoning", "text":text}),
        ModelEvent::ReasoningOpaque { value } => json!({"type":"reasoning_opaque", "value":value}),
        ModelEvent::ToolCallStart { index, name, .. } => {
            json!({"type":"tool_start", "index":index, "name":name})
        }
        ModelEvent::ToolCallDelta { index, arguments } => {
            json!({"type":"tool_delta", "index":index, "arguments":arguments})
        }
        ModelEvent::ToolCallEnd { index } => json!({"type":"tool_end", "index":index}),
        ModelEvent::Usage { usage, cost } => json!({"type":"usage", "usage":usage, "cost":cost}),
        ModelEvent::Notice { text } => json!({"type":"notice", "text":text}),
        ModelEvent::Finish { reason } => json!({"type":"finish", "reason":reason}),
    }
}

fn tool() -> ToolSpec {
    ToolSpec {
        name: TOOL_NAME.into(),
        description: "Read one named text file. The caller supplies a made-up result.".into(),
        input_schema: json!({"type":"object", "properties":{"path":{"type":"string"}}, "required":["path"], "additionalProperties":false}),
    }
}

fn add_tool_results(messages: &mut Vec<Message>, answer: &Answer) {
    for call in answer.message.tool_calls() {
        messages.push(Message {
            role: Role::Tool,
            parts: vec![Part::ToolResult(ToolResult {
                call_id: call.id.clone(),
                content: vec![ToolContent::Text {
                    text: "Made-up result: README.md is a short example document.".into(),
                }],
                is_error: false,
            })],
        });
    }
}

async fn run_model(client: &Client, model: &str, cancellation: bool) -> Result<(), ModelError> {
    let tools = vec![tool()];
    let conversation = format!("live-check-{}", model.replace('/', "-"));
    let mut messages = vec![Message::user(
        "Use the Read tool on README.md. Do not answer until the made-up tool result arrives.",
    )];
    let first = answer(client, request(model, &conversation, &messages, &tools)).await?;
    messages.push(first.message.clone());
    add_tool_results(&mut messages, &first);
    messages
        .push(Message::user("Use the made-up Read result and explain in one sentence what it contained."));
    let second = answer(client, request(model, &conversation, &messages, &tools)).await?;
    messages.push(second.message.clone());
    messages.push(Message::user("Give the final one-sentence conclusion from the same conversation."));
    let third = answer(client, request(model, &conversation, &messages, &tools)).await?;
    output(
        io::stdout(),
        format!(
            "model={} turn2_reasoning_accepted=true turn3_cache_read={} turn3_cost_usd={}",
            model,
            third.usage.cache_read,
            third.cost.map_or(0.0, |cost| cost.usd)
        ),
    );
    for (turn, recorded) in [(1, first.fixture), (2, second.fixture), (3, third.fixture)] {
        for event in recorded {
            output(io::stdout(), format!("fixture model={} turn={} event={}", model, turn, event));
        }
    }
    if cancellation {
        let mut stream = client.stream(request(model, &conversation, &messages, &tools)).await?;
        let _ = tokio::time::timeout(Duration::from_secs(15), stream.next()).await;
        drop(stream);
        output(io::stdout(), format!("model={} cancellation_stream_dropped=true", model));
    }
    Ok(())
}

fn output(mut stream: impl Write, line: String) {
    let _ = writeln!(stream, "{line}");
}

#[tokio::main]
async fn main() {
    let mut key = String::new();
    if io::stdin().read_to_string(&mut key).is_err() {
        output(io::stderr(), "could not read the key".into());
        return;
    }
    let key = key.trim();
    if key.is_empty() {
        output(io::stderr(), "the key was empty".into());
        return;
    }
    let client = Client::new(
        Endpoint::blink().with_key(Secret::new(key)),
        Net::new(Settings::from_env()),
        ClientOptions::default(),
    );
    for (at, model) in [
        "deepseek/deepseek-v4.1-flash-1214",
        "moonshotai/kimi-k3.2-flash",
        "zai/glm-5.4",
        "anthropic/claude-haiku-5.5",
        "openai/gpt-6-luna",
    ]
    .into_iter()
    .enumerate()
    {
        if let Err(error) = run_model(&client, model, at == 0).await {
            output(io::stderr(), format!("model={} error={}", model, error));
        }
    }
}
