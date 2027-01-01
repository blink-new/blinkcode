//! OpenAI Responses.
//!
//! Nothing is stored at the provider, so every item goes back whole, with its encrypted
//! reasoning and without its id: an id would be looked up and not found.

use std::collections::HashMap;

use blinkcode_protocol::{ToolSpec, Usage};
use serde_json::{Map, Value, json};

use super::{
    Call, Decoder, Emitter, Trouble, chat::read_cost, data_url, is_closed, object, string, tool_schema,
};
use crate::{
    ChosenEffort, ReasoningStyle,
    history::{Piece, Shown, Turn},
    json::Read,
};

pub(super) fn body(call: &Call) -> Map<String, Value> {
    let mut body = Map::new();
    body.insert("model".into(), json!(call.request.model));
    body.insert("stream".into(), json!(true));
    body.insert("store".into(), json!(false));
    body.insert("include".into(), json!(["reasoning.encrypted_content"]));
    call.add_conversation(&mut body);
    match call.endpoint.dialect.reasoning {
        ReasoningStyle::None => {}
        ReasoningStyle::Object => {
            if let Some(reasoning) = call.reasoning_object() {
                body.insert("reasoning".into(), reasoning);
            }
        }
        ReasoningStyle::Effort | ReasoningStyle::Thinking => {
            let reasoning = match call.effort() {
                ChosenEffort::Off => json!({"effort": "none"}),
                ChosenEffort::Unset => json!({"summary": "auto"}),
                ChosenEffort::Level(word) => json!({"effort": word, "summary": "auto"}),
            };
            // A model that doesn't think refuses the whole field.
            if !call.profile.effort.values.is_empty() {
                body.insert("reasoning".into(), reasoning);
            }
        }
    }
    if let Some(temperature) = call.temperature() {
        body.insert("temperature".into(), json!(temperature));
    }
    if let Some(schema) = call.output_schema() {
        let strict = is_closed(schema);
        let format = json!({"type": "json_schema", "name": "answer", "schema": schema, "strict": strict});
        body.insert("text".into(), json!({"format": format}));
    }
    if !call.request.tools.is_empty() {
        body.insert("tools".into(), tools(call, &call.request.tools));
        if call.parallel_calls() {
            body.insert("parallel_tool_calls".into(), json!(true));
        }
    }
    if !call.request.system.trim().is_empty() {
        body.insert("instructions".into(), json!(call.request.system));
    }
    body.insert("input".into(), Value::Array(input(call)));
    if let Some(limit) = call.output_tokens() {
        body.insert("max_output_tokens".into(), json!(limit));
    }
    body
}

fn tools(call: &Call, tools: &[ToolSpec]) -> Value {
    let tool = |tool: &ToolSpec| {
        json!({
            "type": "function",
            "name": call.names.send(&tool.name),
            "description": tool.description,
            "parameters": tool_schema(&tool.input_schema),
            // Strict is the default here, and it refuses optional arguments.
            "strict": false,
        })
    };
    tools.iter().map(tool).collect()
}

fn input(call: &Call) -> Vec<Value> {
    let mut items = Vec::new();
    for turn in call.turns() {
        match turn {
            Turn::System(text) => {
                items.push(json!({"role": "developer", "content": [{"type": "input_text", "text": text}]}));
            }
            Turn::User(shown) => {
                items.push(object([
                    ("role", string("user")),
                    ("content", shown.iter().map(content).collect()),
                ]));
            }
            Turn::Results(outcomes) => {
                items.extend(outcomes.iter().map(|outcome| {
                    let output = match (outcome.loaded, outcome.content.as_slice()) {
                        ([], [Shown::Text(text)]) => string(*text),
                        ([], several) => several.iter().map(content).collect(),
                        (loaded, _) => Value::String(call.names_of(loaded)),
                    };
                    object([
                        ("type", string("function_call_output")),
                        ("call_id", string(&outcome.id)),
                        ("output", output),
                    ])
                }));
                let loaded = outcomes.iter().filter(|outcome| !outcome.loaded.is_empty());
                items.extend(loaded.map(|outcome| {
                    let tools = tools(call, outcome.loaded);
                    json!({"type": "additional_tools", "role": "developer", "tools": tools})
                }));
            }
            Turn::Assistant(pieces) => add_answer(&pieces, &mut items),
        }
    }
    items
}

fn content(shown: &Shown) -> Value {
    match shown {
        Shown::Text(text) => object([("type", string("input_text")), ("text", string(*text))]),
        Shown::Image { media_type, data } => object([
            ("type", string("input_image")),
            ("image_url", Value::String(data_url(media_type, data))),
        ]),
    }
}

fn add_answer(pieces: &[Piece], items: &mut Vec<Value>) {
    let mut phase = None;
    for (at, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Text(text) => {
                let content = json!([{"type": "output_text", "text": text}]);
                let mut item = json!({"type": "message", "role": "assistant", "content": content});
                if let Some(phase) = phase.take() {
                    item["phase"] = json!(phase);
                }
                items.push(item);
            }
            Piece::Call { id, name, arguments, .. } => {
                let mut item = json!({"type": "function_call", "call_id": id, "name": name});
                item["arguments"] = json!(arguments);
                items.push(item);
            }
            Piece::Reasoning { opaque, .. } => {
                if let Some(said) = opaque.text("phase") {
                    phase = Some(said);
                } else if let Some(item) = opaque.at("item") {
                    // Reasoning that nothing follows was interrupted, and is refused alone.
                    let followed =
                        pieces[at + 1..].iter().any(|next| !matches!(next, Piece::Reasoning { .. }));
                    if followed {
                        items.push(item.clone());
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Reader {
    /// Items that have begun, by their place in the answer.
    items: HashMap<u64, Item>,
    /// How many items were read to their end, for answers that name no place.
    finished: u64,
}

#[derive(Default)]
struct Item {
    /// The number of the call this is.
    call: Option<usize>,
    /// Something of its text was already shown.
    shown: bool,
    done: bool,
}

impl Reader {
    fn start_item(&mut self, place: u64, item: &Value, to: &mut Emitter) {
        if self.items.contains_key(&place) {
            return;
        }
        let mut begun = Item::default();
        match item.text("type").unwrap_or_default() {
            "function_call" => {
                let id = item.text("call_id").or_else(|| item.text("id")).unwrap_or_default();
                begun.call = Some(to.start_call(id, item.text("name").unwrap_or_default()).0);
            }
            "message" => {
                // Told before the text, so that it stands before it in the history.
                if let Some(phase) = item.text("phase") {
                    to.end_reasoning(json!({"phase": phase}));
                }
            }
            _ => {}
        }
        self.items.insert(place, begun);
    }

    /// The item as a whole. Some servers send nothing else, and then it is all news.
    fn end_item(&mut self, place: u64, item: &Value, to: &mut Emitter) {
        self.start_item(place, item, to);
        let Some(begun) = self.items.get_mut(&place).filter(|begun| !begun.done) else { return };
        begun.done = true;
        self.finished += 1;
        match item.text("type").unwrap_or_default() {
            "function_call" => {
                let Some(number) = begun.call else { return };
                let whole = item.text("arguments").unwrap_or_default();
                let so_far = to.arguments(number);
                // Only what is missing. If the pieces say something else, they are what was shown.
                if let Some(rest) = whole.strip_prefix(so_far).map(str::to_owned) {
                    to.call_arguments(number, &rest);
                }
                to.close_call(number);
            }
            "message" if !begun.shown => {
                for part in item.list("content").unwrap_or_default() {
                    to.text(part.text("text").or_else(|| part.text("refusal")).unwrap_or_default());
                }
            }
            "reasoning" => {
                if !begun.shown {
                    to.reasoning(&summary(item));
                }
                let mut kept = item.clone();
                if let Some(kept) = kept.as_object_mut() {
                    kept.shift_remove("id");
                    kept.shift_remove("status");
                }
                to.end_reasoning(json!({"item": kept}));
            }
            _ => {}
        }
    }

    fn show(&mut self, place: u64) {
        self.items.entry(place).or_default().shown = true;
    }

    fn read_end(&mut self, response: Option<&Value>, to: &mut Emitter) -> Result<(), Trouble> {
        let Some(response) = response else { return Ok(()) };
        to.start(response.text("model"), response.text("id"));
        for (place, item) in (0..).zip(response.list("output").unwrap_or_default()) {
            self.end_item(place, item, to);
        }
        read_usage(response, to);
        match response.text("status") {
            Some("incomplete") => {
                to.finish(response.text("incomplete_details.reason").unwrap_or("max_output_tokens"))
            }
            Some("failed" | "cancelled") => Err(Trouble::Said(response.clone())),
            _ => to.finish("completed"),
        }
    }
}

fn summary(item: &Value) -> String {
    let texts = |name: &str| {
        let parts = item.list(name).unwrap_or_default();
        parts.iter().filter_map(|part| part.text("text")).collect::<Vec<_>>().join("\n\n")
    };
    let summary = texts("summary");
    if summary.is_empty() { texts("content") } else { summary }
}

fn read_usage(response: &Value, to: &mut Emitter) {
    let Some(usage) = response.at("usage") else { return };
    let count = |name: &str| usage.at(name).and_then(Read::count).unwrap_or(0);
    to.usage(Usage {
        input: count("input_tokens"),
        cache_read: count("input_tokens_details.cached_tokens"),
        cache_write: count("input_tokens_details.cache_write_tokens"),
        output: count("output_tokens"),
        reasoning: count("output_tokens_details.reasoning_tokens"),
    });
    read_cost(usage, response.at("provider_metadata"), to);
}

impl Decoder for Reader {
    fn event(&mut self, event: &Value, to: &mut Emitter) -> Result<(), Trouble> {
        let place = event.at("output_index").and_then(Read::count).unwrap_or(self.finished);
        let delta = event.text("delta").unwrap_or_default();
        let kind = event.text("type").unwrap_or_default();
        if kind.starts_with("response.output") || kind.starts_with("response.reasoning") {
            to.start(None, None);
        }
        match kind {
            "response.created" | "response.in_progress" => {
                to.start(event.text("response.model"), event.text("response.id"));
            }
            "response.output_item.added" => {
                if let Some(item) = event.at("item") {
                    self.start_item(place, item, to);
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                self.show(place);
                to.text(delta);
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                self.show(place);
                to.reasoning(delta);
            }
            "response.reasoning_summary_part.added" => {
                if self.items.get(&place).is_some_and(|item| item.shown) {
                    to.reasoning("\n\n");
                }
            }
            "response.function_call_arguments.delta" => {
                if let Some(number) = self.items.get(&place).and_then(|item| item.call) {
                    to.call_arguments(number, delta);
                }
            }
            "response.output_item.done" => {
                if let Some(item) = event.at("item") {
                    self.end_item(place, item, to);
                }
            }
            "response.completed" | "response.incomplete" => {
                self.read_end(event.at("response"), to)?;
                to.done = true;
            }
            "response.failed" => return Err(Trouble::Said(event.clone())),
            _ => {}
        }
        Ok(())
    }

    fn whole(&mut self, answer: &Value, to: &mut Emitter) -> Result<(), Trouble> {
        self.read_end(Some(answer), to)
    }
}
