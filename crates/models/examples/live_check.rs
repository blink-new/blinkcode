//! A short conversation with real models, to see what no scripted server can show: that they
//! take their own reasoning back, that the prompt cache works, and that the price arrives.
//!
//! It costs money: about a dozen small calls. The key is read from standard input. No tool is
//! run and no file is opened; the results the models get are made up.
//!
//! ```sh
//! cargo run -p blinkcode-models --example live_check < key-file
//! cargo run -p blinkcode-models --example live_check -- openai/gpt-6-luna < key-file
//! ```
//!
//! It prints what it saw, and "not shown" where a model gave no occasion to see it.

#[path = "../tests/support/mod.rs"]
mod support;

use std::{
    io::{self, Read, Write},
    process::ExitCode,
    sync::Arc,
};

use blinkcode_api::{ModelClient, ModelError};
use blinkcode_models::{Client, ClientOptions, Endpoint};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{
    Effort, Message, ModelEvent, ModelRequest, Part, Role, Secret, ToolResult, ToolSpec,
};
use futures_util::StreamExt;
use serde_json::json;
use support::Answer;

const MODELS: [&str; 5] = [
    "deepseek/deepseek-v4.1-flash-1214",
    "moonshotai/kimi-k3.2-flash",
    "zai/glm-5.4",
    "anthropic/claude-haiku-5.5",
    "openai/gpt-6-luna",
];

const TASK: &str = "Three files, a.txt, b.txt and c.txt, each hold one number. Exactly one file names the \
     next file to read; start with a.txt and read one file at a time. Before each step, work out \
     what you know so far. At the end, say whether the sum of the numbers is prime.";
const RESULTS: [&str; 3] = ["17. Next: c.txt", "25. Next: b.txt", "31. That was the last one."];

/// Longer than the smallest prompt any of the makers caches (1,024 tokens), and always the same.
fn system() -> String {
    let rules: Vec<String> = (1..=90)
        .map(|n| {
            format!("Rule {n}: keep the files in the order they were named, and never guess number {n}.")
        })
        .collect();
    format!("You solve small puzzles with the Read tool.\n{}", rules.join("\n"))
}

fn request(model: &str, conversation: &str, messages: &[Message]) -> ModelRequest {
    ModelRequest {
        model: model.to_owned(),
        conversation: Some(conversation.to_owned()),
        system: system(),
        messages: messages.iter().cloned().map(Arc::new).collect(),
        tools: vec![ToolSpec {
            name: "Read".into(),
            description: "Reads one text file.".into(),
            input_schema: json!({"type": "object", "properties": {"path": {"type": "string"}},
                "required": ["path"], "additionalProperties": false}),
        }],
        effort: Some(Effort::High),
        temperature: None,
        max_output_tokens: Some(4_000),
        output_schema: None,
        needs_price: false,
    }
}

async fn answer(client: &Client, request: ModelRequest) -> Result<Answer, ModelError> {
    let mut stream = client.stream(request).await?;
    let mut answer = Answer::default();
    while let Some(event) = stream.next().await {
        let event = event?;
        match &event {
            ModelEvent::Notice { text } => say(&format!("  notice: {text}")),
            // With it the gateway names the host that answered.
            ModelEvent::Start { id: Some(id), .. } => say(&format!("  id: {id}")),
            _ => {}
        }
        answer.push(&event);
    }
    Ok(answer)
}

/// Reasoning the provider will see again: blocks that came with what it wants back.
fn reasoning(message: &Message) -> usize {
    let is_reasoning = |part: &&Part| match part {
        // The phase of a text and the signature of a call travel the same way.
        Part::Reasoning { opaque: Some(opaque), .. } => {
            opaque.get("phase").is_none() && opaque.get("call").is_none()
        }
        _ => false,
    };
    message.parts.iter().filter(is_reasoning).count()
}

async fn check(client: &Client, model: &str) -> Result<(), ModelError> {
    say(model);
    // A new conversation each time, or an earlier run would have filled the cache.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let conversation = format!("live-check-{}", now.as_nanos());
    let mut messages = vec![Message::user(TASK)];
    let (mut sent_back, mut beside_calls, mut most_cached, mut unpriced, mut spent) = (0, 0, 0, 0, 0.0);
    for turn in 1..=4 {
        let answer = answer(client, request(model, &conversation, &messages)).await?;
        // It answered, so it took everything that was in the request.
        sent_back = messages.iter().map(reasoning).sum();
        beside_calls = messages.iter().filter(|m| m.tool_calls().next().is_some()).map(reasoning).sum();
        let usage = answer.usage().unwrap_or_default();
        if turn > 1 {
            most_cached = most_cached.max(usage.cache_read);
        }
        match answer.cost() {
            Some(cost) if cost.reported => spent += cost.usd,
            _ => unpriced += 1,
        }
        let message = answer.into_message();
        let calls = message.tool_calls().count();
        say(&format!(
            "  turn {turn}: input {} (cached {}, written {}), output {}, reasoning blocks {}, calls {calls}",
            usage.input,
            usage.cache_read,
            usage.cache_write,
            usage.output,
            reasoning(&message)
        ));
        messages.push(message.clone());
        if calls == 0 {
            break;
        }
        for call in message.tool_calls() {
            let result = ToolResult::ok(&call.id, RESULTS[(turn - 1).min(RESULTS.len() - 1)]);
            messages.push(Message { role: Role::Tool, parts: vec![Part::ToolResult(result)] });
        }
    }
    let shown = |count: usize| if count > 0 { format!("yes ({count})") } else { "not shown".to_owned() };
    say(&format!("  took its reasoning back: {}", shown(sent_back)));
    say(&format!("  took it back beside a tool call: {}", shown(beside_calls)));
    say(&format!("  read from the cache: {most_cached} tokens at most"));
    say(&format!("  price: ${spent:.4} in all, {unpriced} answers without one"));
    Ok(())
}

fn say(line: &str) {
    // Nobody is left to tell when this fails.
    writeln!(io::stdout(), "{line}").ok();
}

#[tokio::main]
async fn main() -> ExitCode {
    let mut key = String::new();
    if io::stdin().read_to_string(&mut key).is_err() || key.trim().is_empty() {
        say("Give the key on standard input.");
        return ExitCode::FAILURE;
    }
    let endpoint = Endpoint::blink().with_key(Secret::new(key.trim()));
    let client = Client::new(endpoint, Net::new(Settings::from_env()), ClientOptions::default());
    let chosen: Vec<String> = std::env::args().skip(1).collect();
    let models = if chosen.is_empty() { MODELS.map(str::to_owned).to_vec() } else { chosen };
    let mut failed = false;
    for model in &models {
        if let Err(error) = check(&client, model).await {
            say(&format!("  failed: {error}"));
            failed = true;
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}
