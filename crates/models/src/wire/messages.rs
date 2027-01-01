//! Anthropic Messages.
//!
//! Thinking blocks go back exactly as they came. Newer models check that nothing before them
//! has changed either, so history is only ever added to.

use std::collections::HashMap;

use blinkcode_api::ModelError;
use blinkcode_protocol::{ToolSpec, Usage};
use serde_json::{Map, Value, json};

use super::{Call, Decoder, Emitter, Trouble, chat::read_cost, object, string, thinking_budget, tool_schema};
use crate::{
    ChosenEffort, ReasoningStyle, Thinking,
    history::{Outcome, Piece, Shown, Turn},
    json::Read,
};

/// This form wants a limit, also when nobody has an opinion about it.
const DEFAULT_LIMIT: u32 = 32_000;

pub(super) fn body(call: &Call) -> Map<String, Value> {
    let dialect = &call.endpoint.dialect;
    let marks = dialect.cache_marks && call.may_send("cache_control");
    let limit = call.output_tokens().unwrap_or(DEFAULT_LIMIT);
    let mut body = Map::new();
    match &dialect.version_in_body {
        // Then the address names the model.
        Some(version) => body.insert("anthropic_version".into(), json!(version)),
        None => body.insert("model".into(), json!(call.request.model)),
    };
    body.insert("stream".into(), json!(true));
    call.add_conversation(&mut body);
    let thinks_by_budget = add_thinking(call, limit, &mut body);
    // An older model that thinks takes no temperature.
    if let Some(temperature) = call.temperature().filter(|_| !thinks_by_budget) {
        body.insert("temperature".into(), json!(temperature));
    }
    if let Some(schema) = call.output_schema() {
        let config = body.entry("output_config").or_insert_with(|| json!({}));
        config["format"] = json!({"type": "json_schema", "schema": schema});
    }
    let described = |tool: &ToolSpec| {
        let mut sent = json!({
            "name": call.names.send(&tool.name),
            "description": tool.description,
            "input_schema": tool_schema(&tool.input_schema),
        });
        if dialect.eager_tools && call.may_send("eager_input_streaming") {
            sent["eager_input_streaming"] = json!(true);
        }
        sent
    };
    let mut tools: Vec<Value> = call.request.tools.iter().map(described).collect();
    let system = call.request.system.trim();
    if marks
        && system.is_empty()
        && let Some(last) = tools.last_mut()
    {
        last["cache_control"] = mark(call);
    }
    let turns = call.turns();
    // They stand outside what is cached, and a result further down brings each of them in.
    tools.extend(late_tools(call, &turns).into_iter().map(|tool| {
        let mut sent = described(tool);
        sent["defer_loading"] = json!(true);
        sent
    }));
    if !tools.is_empty() {
        body.insert("tools".into(), Value::Array(tools));
    }
    if !system.is_empty() {
        let mut block = json!({"type": "text", "text": call.request.system});
        if marks {
            // Tools stand before the system prompt, so this covers them as well.
            block["cache_control"] = mark(call);
        }
        body.insert("system".into(), json!([block]));
    }
    let mut messages = messages(call, turns);
    if marks {
        mark_messages(&mut messages, &mark(call));
    }
    body.insert("messages".into(), Value::Array(messages));
    body.insert("max_tokens".into(), json!(limit));
    body
}

/// Returns whether a budget was set, the way older models want it.
fn add_thinking(call: &Call, limit: u32, body: &mut Map<String, Value>) -> bool {
    if call.endpoint.dialect.reasoning == ReasoningStyle::Object {
        if let Some(reasoning) = call.reasoning_object() {
            body.insert("reasoning".into(), reasoning);
        }
        return false;
    }
    let effort = call.effort();
    match call.profile.thinking {
        Thinking::Never => {}
        Thinking::Budget => {
            let Some(budget) = thinking_budget(call.request.effort) else { return false };
            // It has to be below the limit, with room left for an answer.
            let budget = budget.min(limit / 2);
            if budget < 1_024 {
                return false;
            }
            body.insert("thinking".into(), json!({"type": "enabled", "budget_tokens": budget}));
            return true;
        }
        Thinking::Always | Thinking::Optional => {
            if effort == ChosenEffort::Off {
                body.insert("thinking".into(), json!({"type": "disabled"}));
                return false;
            }
            let mut thinking = json!({"type": "adaptive"});
            // Without this Claude sends thinking blocks without any text.
            if call.profile.family == "claude" && call.may_send("display") {
                thinking["display"] = json!("summarized");
            }
            body.insert("thinking".into(), thinking);
            if let ChosenEffort::Level(word) = effort {
                body.insert("output_config".into(), json!({"effort": word}));
            }
        }
    }
    false
}

fn mark(call: &Call) -> Value {
    if call.cache_for_an_hour {
        json!({"type": "ephemeral", "ttl": "1h"})
    } else {
        json!({"type": "ephemeral"})
    }
}

/// Marks the end of the last two user messages: the newest one to write the cache, and the one
/// before it, because that is where the last request wrote. From a mark the provider looks back
/// over 20 blocks only. A step with many results can be longer: a run of them counts as one
/// block on Claude's own API, and nobody promises that for other hosts.
///
/// A mark can move on. Blocks marked on an earlier turn need no mark to be read again, says
/// <https://platform.claude.com/docs/en/build-with-claude/prompt-caching> (2026-12-30).
/// With the system prompt that makes three of the four marks a request may have.
fn mark_messages(messages: &mut [Value], mark: &Value) {
    let users = messages.iter_mut().rev().filter(|message| message.text("role") == Some("user"));
    for message in users.take(2) {
        let blocks = message.get_mut("content").and_then(Value::as_array_mut);
        if let Some(last) = blocks.and_then(|blocks| blocks.last_mut()) {
            last["cache_control"] = mark.clone();
        }
    }
}

/// Each once, as it was described last, without those that are there from the start.
fn late_tools<'a>(call: &Call, turns: &[Turn<'a>]) -> Vec<&'a ToolSpec> {
    let mut late: Vec<&ToolSpec> = Vec::new();
    let outcomes = turns.iter().filter_map(|turn| match turn {
        Turn::Results(outcomes) => Some(outcomes),
        _ => None,
    });
    for tool in outcomes.flatten().flat_map(|outcome| outcome.loaded) {
        if call.request.tools.iter().any(|known| known.name == tool.name) {
            continue;
        }
        match late.iter_mut().find(|known| known.name == tool.name) {
            Some(known) => *known = tool,
            None => late.push(tool),
        }
    }
    late
}

fn messages(call: &Call, turns: Vec<Turn>) -> Vec<Value> {
    let mut messages: Vec<Value> = Vec::new();
    for turn in turns {
        let (role, blocks) = match turn {
            Turn::System(text) => ("system", vec![json!({"type": "text", "text": text})]),
            Turn::User(shown) => ("user", shown.iter().map(block).collect()),
            Turn::Results(outcomes) => {
                ("user", outcomes.iter().map(|outcome| result(call, outcome)).collect())
            }
            Turn::Assistant(pieces) => {
                let signed = |piece: &&Piece| match piece {
                    Piece::Reasoning { opaque, .. } => {
                        opaque.get("signature").is_some() || opaque.get("redacted").is_some()
                    }
                    _ => true,
                };
                let all = !call.endpoint.dialect.signature_required;
                let pieces = pieces.iter().filter(|piece| all || signed(piece));
                ("assistant", pieces.filter_map(piece).collect::<Vec<_>>())
            }
        };
        // All results of an answer share one message, and what the person says next joins them.
        match messages.last_mut().filter(|last| last.text("role") == Some(role)) {
            Some(last) => {
                if let Some(all) = last.get_mut("content").and_then(Value::as_array_mut) {
                    all.extend(blocks);
                }
            }
            None => messages.push(object([("role", string(role)), ("content", Value::Array(blocks))])),
        }
    }
    // The first message has to be the person's. After a compaction it may not be.
    if messages.first().is_some_and(|first| first.text("role") != Some("user")) {
        messages.insert(0, json!({"role": "user", "content": [{"type": "text", "text": "Go on."}]}));
    }
    messages
}

fn block(shown: &Shown) -> Value {
    match shown {
        Shown::Text(text) => object([("type", string("text")), ("text", string(*text))]),
        Shown::Image { media_type, data } => {
            let source = object([
                ("type", string("base64")),
                ("media_type", string(*media_type)),
                ("data", string(*data)),
            ]);
            object([("type", string("image")), ("source", source)])
        }
    }
}

fn result(call: &Call, outcome: &Outcome) -> Value {
    let reference =
        |tool: &ToolSpec| json!({"type": "tool_reference", "tool_name": call.names.send(&tool.name)});
    let content: Vec<Value> = match outcome.loaded {
        [] => outcome.content.iter().map(block).collect(),
        loaded => loaded.iter().map(reference).collect(),
    };
    let mut block = object([
        ("type", string("tool_result")),
        ("tool_use_id", string(&outcome.id)),
        ("content", Value::Array(content)),
    ]);
    if outcome.is_error {
        block["is_error"] = json!(true);
    }
    block
}

fn piece(piece: &Piece) -> Option<Value> {
    Some(match piece {
        Piece::Text(text) => object([("type", string("text")), ("text", string(*text))]),
        Piece::Reasoning { text, opaque } => match (opaque.get("redacted"), opaque.get("signature")) {
            (Some(data), _) => json!({"type": "redacted_thinking", "data": data}),
            (None, Some(signature)) => json!({"type": "thinking", "thinking": text, "signature": signature}),
            (None, None) => json!({"type": "thinking", "thinking": text}),
        },
        Piece::Call { id, name, arguments, .. } => {
            // The tidied arguments are an object. One nested too deep to read is the exception.
            let input = serde_json::from_str::<Value>(arguments)
                .unwrap_or_else(|_| json!({"invalid_arguments": arguments}));
            object([
                ("type", string("tool_use")),
                ("id", string(id)),
                ("name", string(name)),
                ("input", input),
            ])
        }
    })
}

#[derive(Default)]
pub(crate) struct Reader {
    /// The open blocks by the number the server gives them.
    blocks: HashMap<u64, Block>,
    /// The last closed block was thinking. An empty text after it may matter.
    after_thinking: bool,
}

enum Block {
    Text {
        empty: bool,
    },
    Thinking {
        signature: Option<String>,
    },
    Redacted {
        data: Value,
    },
    /// `whole` are arguments that came with the start instead of in pieces.
    Call {
        number: usize,
        whole: Option<Value>,
    },
    Other,
}

impl Reader {
    fn start_block(&mut self, index: u64, block: &Value, to: &mut Emitter) {
        let kind = match block.text("type").unwrap_or_default() {
            "text" => {
                let text = block.text("text").unwrap_or_default();
                to.text(text);
                Block::Text { empty: text.is_empty() }
            }
            "thinking" => {
                to.reasoning(block.text("thinking").unwrap_or_default());
                Block::Thinking {
                    signature: block.text("signature").filter(|s| !s.is_empty()).map(str::to_owned),
                }
            }
            "redacted_thinking" => Block::Redacted { data: block.get("data").cloned().unwrap_or_default() },
            "tool_use" => {
                let name = block.text("name").unwrap_or_default();
                let (number, _) = to.start_call(block.text("id").unwrap_or_default(), name);
                let whole = block.at("input").filter(|input| input.as_object().is_none_or(|o| !o.is_empty()));
                Block::Call { number, whole: whole.cloned() }
            }
            // Tools that run at the provider. We ask for none.
            _ => Block::Other,
        };
        self.blocks.insert(index, kind);
    }

    fn add(&mut self, index: u64, delta: &Value, to: &mut Emitter) {
        let Some(block) = self.blocks.get_mut(&index) else { return };
        match (block, delta.text("type").unwrap_or_default()) {
            (Block::Text { empty }, "text_delta") => {
                let text = delta.text("text").unwrap_or_default();
                *empty &= text.is_empty();
                to.text(text);
            }
            (Block::Thinking { .. }, "thinking_delta") => {
                to.reasoning(delta.text("thinking").unwrap_or_default());
            }
            (Block::Thinking { signature }, "signature_delta") => {
                signature.get_or_insert_default().push_str(delta.text("signature").unwrap_or_default());
            }
            (Block::Call { number, .. }, "input_json_delta") => {
                to.call_arguments(*number, delta.text("partial_json").unwrap_or_default());
            }
            _ => {}
        }
    }

    fn end_block(&mut self, index: u64, to: &mut Emitter) {
        let Some(block) = self.blocks.remove(&index) else { return };
        let was_thinking = std::mem::take(&mut self.after_thinking);
        match block {
            Block::Text { empty: true } if was_thinking => to.empty_text(),
            Block::Text { .. } | Block::Other => {}
            Block::Thinking { signature } => {
                self.after_thinking = true;
                to.end_reasoning(signature.map_or_else(|| json!({}), |s| json!({"signature": s})));
            }
            Block::Redacted { data } => {
                self.after_thinking = true;
                to.end_reasoning(json!({"redacted": data}));
            }
            Block::Call { number, whole } => {
                if let Some(whole) = whole.filter(|_| to.arguments(number).is_empty()) {
                    to.call_arguments(number, &whole.to_string());
                }
                to.close_call(number);
            }
        }
    }
}

/// `place` is an event, a message or a whole answer.
fn read_usage(place: Option<&Value>, to: &mut Emitter) {
    let Some((place, usage)) = place.and_then(|place| Some((place, place.at("usage")?))) else { return };
    let before = to.last_usage();
    let count = |name: &str| usage.at(name).and_then(Read::count);
    let (read, written) = (count("cache_read_input_tokens"), count("cache_creation_input_tokens"));
    let cache_read = read.unwrap_or(before.cache_read);
    let cache_write = written.unwrap_or(before.cache_write);
    // Here cached tokens are not part of the input. The last event may name only the output.
    let fresh = count("input_tokens").unwrap_or(before.input - before.cache_read - before.cache_write);
    to.usage(Usage {
        input: fresh.saturating_add(cache_read).saturating_add(cache_write),
        cache_read,
        cache_write,
        output: count("output_tokens").unwrap_or(before.output),
        reasoning: count("output_tokens_details.thinking_tokens")
            .or_else(|| count("output_tokens_details.reasoning_tokens"))
            .unwrap_or(before.reasoning),
    });
    read_cost(usage, place.at("provider_metadata"), to);
}

fn stop(word: &str, details: Option<&Value>, to: &mut Emitter) -> Result<(), Trouble> {
    if word == "pause_turn" {
        // Only a tool at the provider pauses an answer, and we never ask for one.
        let message = "The provider paused its answer, which we can't take up again.".to_owned();
        return Err(Trouble::Sorted(ModelError::Unavailable { message, retry_after: None, status: None }));
    }
    if word == "refusal"
        && let Some(why) = details.and_then(|details| details.text("explanation"))
    {
        to.notice(why);
    }
    to.finish(word)
}

impl Decoder for Reader {
    fn event(&mut self, event: &Value, to: &mut Emitter) -> Result<(), Trouble> {
        let index = event.at("index").and_then(Read::count).unwrap_or(0);
        match event.text("type").unwrap_or_default() {
            "message_start" => {
                to.start(event.text("message.model"), event.text("message.id"));
                read_usage(event.at("message"), to);
            }
            "content_block_start" => {
                to.start(None, None);
                if let Some(block) = event.at("content_block") {
                    self.start_block(index, block, to);
                }
            }
            "content_block_delta" => {
                if let Some(delta) = event.at("delta") {
                    self.add(index, delta, to);
                }
            }
            "content_block_stop" => self.end_block(index, to),
            "message_delta" => {
                read_usage(Some(event), to);
                if let Some(word) = event.text("delta.stop_reason") {
                    stop(word, event.at("delta.stop_details"), to)?;
                }
            }
            "message_stop" => to.done = true,
            _ => {}
        }
        Ok(())
    }

    fn whole(&mut self, answer: &Value, to: &mut Emitter) -> Result<(), Trouble> {
        to.start(answer.text("model"), answer.text("id"));
        for (index, block) in (0..).zip(answer.list("content").unwrap_or_default()) {
            self.start_block(index, block, to);
            self.end_block(index, to);
        }
        read_usage(Some(answer), to);
        stop(answer.text("stop_reason").unwrap_or_default(), answer.at("stop_details"), to)
    }
}
