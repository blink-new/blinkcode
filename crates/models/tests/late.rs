//! Tools that come in the middle of a conversation, in the way of each maker.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use blinkcode_api::ModelClient;
use blinkcode_models::{Client, ClientOptions, Endpoint};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{Message, ModelRequest, Part, Role, Secret, ToolCall, ToolResult, ToolSpec};
use blinkcode_testkit::{FakeModel, Reply};
use futures_util::StreamExt;
use serde_json::{Value, json};

const WORDS: &str = "mcp__git__log: shows the last commits";

fn spec(name: &str, about: &str) -> ToolSpec {
    let input_schema = json!({"type": "object", "properties": {"path": {"type": "string"}}});
    ToolSpec { name: name.into(), description: about.into(), input_schema }
}

fn call(id: &str, name: &str) -> Message {
    let call = ToolCall { id: id.into(), name: name.into(), arguments: "{}".into() };
    Message { role: Role::Assistant, parts: vec![Part::ToolCall(call)] }
}

fn found(id: &str, tools: Vec<ToolSpec>) -> Message {
    let result = Part::ToolResult(ToolResult::ok(id, WORDS));
    Message { role: Role::Tool, parts: vec![result, Part::LateTools { call_id: id.into(), tools }] }
}

fn talk() -> Vec<Message> {
    vec![
        Message::user("What changed?"),
        call("c1", "ToolSearch"),
        found("c1", vec![spec("mcp__git__log", "Shows commits"), spec("Read", "Reads a file")]),
        call("c2", "mcp__git__log"),
        Message { role: Role::Tool, parts: vec![Part::ToolResult(ToolResult::ok("c2", "One commit."))] },
    ]
}

/// The bodies of a request before anything was loaded, and of one after it.
async fn sent(provider: &str, model: &str, talk: Vec<Message>, replies: Vec<Reply>) -> Vec<Value> {
    let server = FakeModel::start(replies).await.unwrap();
    let endpoint = Endpoint::preset(provider).unwrap().moved_to(format!("{}/v1", server.url()));
    let endpoint = endpoint.with_key(Secret::new("sk-test-of-nobody"));
    let client = Client::new(endpoint, Net::new(Settings::default()), ClientOptions::default());
    for messages in [talk[..1].to_vec(), talk] {
        let request = ModelRequest {
            model: model.into(),
            conversation: None,
            system: "Be good.".into(),
            messages: messages.into_iter().map(Into::into).collect(),
            tools: vec![spec("Read", "Reads a file"), spec("ToolSearch", "Finds tools")],
            effort: None,
            temperature: None,
            max_output_tokens: None,
            output_schema: None,
        };
        // Only what was asked counts here, and the scripted answers are all in one form.
        if let Ok(mut answer) = client.stream(request).await {
            while answer.next().await.is_some() {}
        }
    }
    server.requests().into_iter().map(|request| request.body).collect()
}

fn answers(count: usize) -> Vec<Reply> {
    (0..count).map(|_| Reply::text("Good.")).collect()
}

fn names(tools: &Value) -> Vec<&str> {
    let name = |tool: &'_ Value| tool.pointer("/function/name").is_some();
    tools
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| if name(tool) { &tool["function"]["name"] } else { &tool["name"] })
        .map(|name| name.as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn claude_gets_a_reference_and_a_description_that_waits() {
    let bodies = sent("anthropic", "claude-opus-5-6", talk(), answers(2)).await;
    let [before, after] = &bodies[..] else { panic!("{bodies:?}") };
    let tools = after["tools"].as_array().unwrap();
    assert_eq!(names(&after["tools"]), ["Read", "ToolSearch", "mcp__git__log"], "each once");
    assert_eq!(tools[..2], before["tools"].as_array().unwrap()[..], "what is cached stays as it was");
    assert_eq!(tools[2]["defer_loading"], true);
    assert_eq!(tools[2]["input_schema"]["properties"]["path"]["type"], "string");
    assert!(tools[2].get("cache_control").is_none(), "Claude refuses a mark there");
    let result = &after["messages"][2]["content"][0];
    assert_eq!(
        result["content"],
        json!([
            {"type": "tool_reference", "tool_name": "mcp__git__log"},
            {"type": "tool_reference", "tool_name": "Read"}
        ])
    );
}

/// Blink hands that on.
#[tokio::test]
async fn at_blink_claude_gets_the_same() {
    let bodies = sent("blink", "anthropic/claude-haiku-5.5", talk(), answers(2)).await;
    let [before, after] = &bodies[..] else { panic!("{bodies:?}") };
    let tools = after["tools"].as_array().unwrap();
    assert_eq!(names(&after["tools"]), ["Read", "ToolSearch", "mcp__git__log"]);
    assert_eq!(tools[..2], before["tools"].as_array().unwrap()[..], "what is cached stays as it was");
    assert_eq!(tools[2]["defer_loading"], true);
    assert!(after["messages"][2].to_string().contains("tool_reference"), "{after}");
}

/// At Blink, too. It refuses any other field in this item.
#[tokio::test]
async fn gpt_6_gets_an_item_behind_the_result() {
    for (provider, model) in [("openai", "gpt-6.3-astra"), ("blink", "openai/gpt-6-luna")] {
        gpt_6_gets_it_at(provider, model).await;
    }
}

async fn gpt_6_gets_it_at(provider: &str, model: &str) {
    let bodies = sent(provider, model, talk(), answers(2)).await;
    let [before, after] = &bodies[..] else { panic!("{bodies:?}") };
    assert_eq!(after["tools"], before["tools"]);
    let input = after["input"].as_array().unwrap();
    let kinds: Vec<&str> = input.iter().filter_map(|item| item["type"].as_str()).collect();
    let expected = [
        "function_call",
        "function_call_output",
        "additional_tools",
        "function_call",
        "function_call_output",
    ];
    assert_eq!(kinds, expected);
    assert_eq!(input[2]["output"], "Loaded: mcp__git__log, Read.");
    assert_eq!(
        (&input[3]["role"], names(&input[3]["tools"])),
        (&json!("developer"), vec!["mcp__git__log", "Read"])
    );
    assert_eq!(input[3]["tools"][0]["type"], "function");
    let fields = |value: &Value| value.as_object().unwrap().keys().cloned().collect::<BTreeSet<_>>();
    assert_eq!(fields(&input[3]), ["role", "tools", "type"].map(str::to_owned).into());
    let of_a_tool = ["description", "name", "parameters", "strict", "type"];
    assert_eq!(fields(&input[3]["tools"][0]), of_a_tool.map(str::to_owned).into());
}

#[tokio::test]
async fn kimi_gets_a_system_message_without_content() {
    let bodies = sent("moonshot", "kimi-k3.1-pro", talk(), answers(2)).await;
    let [before, after] = &bodies[..] else { panic!("{bodies:?}") };
    assert_eq!(after["tools"], before["tools"]);
    let messages = after["messages"].as_array().unwrap();
    let roles: Vec<&str> = messages.iter().map(|message| message["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool", "system", "assistant", "tool"]);
    assert_eq!(messages[3]["content"], "Loaded: mcp__git__log, Read.");
    assert_eq!(names(&messages[4]["tools"]), ["mcp__git__log", "Read"]);
    assert!(messages[4].get("content").is_none(), "Kimi refuses both together");
}

/// Models that know no such thing, and servers that don't say they hand it on, get the words of
/// the result, and the same list as before.
#[tokio::test]
async fn everybody_else_reads_the_description() {
    let others = [
        ("moonshot", "kimi-k2.6"),
        ("openai", "gpt-5.5"),
        ("deepseek", "deepseek-v4.1-flash"),
        ("openrouter", "moonshotai/kimi-k3.1-pro"),
        ("blink", "moonshotai/kimi-k3.2-flash"),
    ];
    for (provider, model) in others {
        let bodies = sent(provider, model, talk(), answers(2)).await;
        let [before, after] = &bodies[..] else { panic!("{provider}: {bodies:?}") };
        assert_eq!(names(&after["tools"]), ["Read", "ToolSearch"], "{provider}");
        assert_eq!(after["tools"], before["tools"], "{provider}");
        let text = after.to_string();
        assert!(text.contains(WORDS), "{provider}: {text}");
        let ways = ["defer_loading", "tool_reference", "additional_tools"];
        assert!(!ways.iter().any(|way| text.contains(way)), "{provider}: {text}");
    }
}

/// A server that refuses the maker's way is asked again with the words.
#[tokio::test]
async fn a_refusal_brings_the_words_back() {
    let refused = Reply::error(
        400,
        json!({"error": {"message": "tools.2.defer_loading: Extra inputs are not permitted"}}),
    );
    let replies = vec![Reply::text("Good."), refused, Reply::text("Good.")];
    let bodies = sent("anthropic", "claude-opus-5-6", talk(), replies).await;
    assert_eq!(bodies.len(), 3);
    assert!(bodies[1].to_string().contains("defer_loading"));
    assert!(!bodies[2].to_string().contains("tool_reference") && bodies[2].to_string().contains(WORDS));
    assert_eq!(names(&bodies[2]["tools"]), ["Read", "ToolSearch"]);
}
