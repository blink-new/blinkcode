//! OpenAI Chat Completions, as spoken by nearly everybody, each a little differently.

use blinkcode_protocol::{PaidInCredits, ToolSpec, Usage};
use serde_json::{Map, Value, json};

use super::{Call, Decoder, Emitter, Trouble, data_url, is_closed, object, string, tool_schema};
use crate::{
    ChosenEffort, Marks, ReasoningStyle, Replay,
    history::{Outcome, Piece, Shown, Turn},
    json::Read,
    price,
};

/// The names reasoning text goes by, in the order they are looked for.
const REASONING_FIELDS: [&str; 3] = ["reasoning_content", "reasoning", "reasoning_text"];
const THINK: &str = "<think>";
const END_THINK: &str = "</think>";

/// What changes least comes first and the messages come last, so that each body begins with
/// the bytes of the one before.
pub(super) fn body(call: &Call) -> Map<String, Value> {
    let dialect = &call.endpoint.dialect;
    let mut body = Map::new();
    body.insert("model".into(), json!(call.request.model));
    body.insert("stream".into(), json!(true));
    if dialect.ask_for_usage {
        body.insert("stream_options".into(), json!({"include_usage": true}));
    }
    call.add_conversation(&mut body);
    add_effort(call, &mut body);
    if let Some(temperature) = call.temperature() {
        body.insert("temperature".into(), json!(temperature));
    }
    if let Some(schema) = call.output_schema() {
        let format = json!({"name": "answer", "schema": schema, "strict": is_closed(schema)});
        body.insert("response_format".into(), json!({"type": "json_schema", "json_schema": format}));
    }
    if !call.request.tools.is_empty() {
        body.insert("tools".into(), tools(call, &call.request.tools));
        if call.parallel_calls() {
            body.insert("parallel_tool_calls".into(), json!(true));
        }
    }
    let mut messages = messages(call);
    let marks = match dialect.chat_cache_marks {
        Marks::ByModel if call.profile.chat_cache_marks => Marks::Messages,
        Marks::ByModel => Marks::None,
        others => others,
    };
    if marks != Marks::None && call.may_send("cache_control") {
        if marks == Marks::Everywhere
            && let Some(last) =
                body.get_mut("tools").and_then(Value::as_array_mut).and_then(|all| all.last_mut())
        {
            last["cache_control"] = json!({"type": "ephemeral"});
        }
        mark_messages(&mut messages);
    }
    body.insert("messages".into(), Value::Array(messages));
    if let Some(limit) = call.output_tokens() {
        body.insert(dialect.max_tokens_field.clone(), json!(limit));
    }
    body
}

fn tools(call: &Call, tools: &[ToolSpec]) -> Value {
    let tool = |tool: &ToolSpec| {
        json!({"type": "function", "function": {
            "name": call.names.send(&tool.name),
            "description": tool.description,
            "parameters": tool_schema(&tool.input_schema),
        }})
    };
    tools.iter().map(tool).collect()
}

fn add_effort(call: &Call, body: &mut Map<String, Value>) {
    let effort = call.effort();
    match call.endpoint.dialect.reasoning {
        ReasoningStyle::None => {}
        ReasoningStyle::Object => {
            if let Some(reasoning) = call.reasoning_object() {
                body.insert("reasoning".into(), reasoning);
            }
        }
        ReasoningStyle::Effort => match effort {
            ChosenEffort::Unset => {}
            ChosenEffort::Off => drop(body.insert("reasoning_effort".into(), json!("none"))),
            ChosenEffort::Level(word) => drop(body.insert("reasoning_effort".into(), json!(word))),
        },
        ReasoningStyle::Thinking => {
            // GLM throws earlier reasoning away unless it is told not to.
            let mut thinking =
                json!({"type": if effort == ChosenEffort::Off { "disabled" } else { "enabled" }});
            if call.profile.family == "glm" {
                thinking["clear_thinking"] = json!(false);
            }
            body.insert("thinking".into(), thinking);
            if let ChosenEffort::Level(word) = effort {
                body.insert("reasoning_effort".into(), json!(word));
            }
        }
    }
}

fn messages(call: &Call) -> Vec<Value> {
    let mut messages = Vec::new();
    if !call.request.system.trim().is_empty() {
        messages.push(json!({"role": "system", "content": call.request.system}));
    }
    let mut follows_results = false;
    for turn in call.turns() {
        let is_user = matches!(turn, Turn::User(_));
        if is_user && follows_results && call.endpoint.dialect.assistant_after_results {
            messages.push(json!({"role": "assistant", "content": "Done."}));
        }
        follows_results = matches!(turn, Turn::Results(_));
        match turn {
            Turn::System(text) => messages.push(json!({"role": "system", "content": text})),
            Turn::User(shown) => {
                messages.push(object([("role", string("user")), ("content", content(&shown))]))
            }
            Turn::Assistant(pieces) => messages.push(assistant(call, &pieces)),
            Turn::Results(outcomes) => {
                add_results(call, &mut messages, &outcomes);
                // Kimi's way. Such a message may have no content.
                let loaded = outcomes.iter().filter(|outcome| !outcome.loaded.is_empty());
                messages.extend(
                    loaded.map(|outcome| json!({"role": "system", "tools": tools(call, outcome.loaded)})),
                );
            }
        }
    }
    messages
}

/// Marks the system prompt and the end of the last two messages that aren't the model's, which is
/// where the last request wrote the cache and where this one does.
fn mark_messages(messages: &mut [Value]) {
    let is_from =
        |message: &Value, roles: &[&str]| message.text("role").is_some_and(|role| roles.contains(&role));
    let first = messages.iter().position(|message| is_from(message, &["system"]));
    let others = messages.iter().enumerate().rev().filter(|(_, message)| is_from(message, &["user", "tool"]));
    let places: Vec<usize> = first.into_iter().chain(others.map(|(at, _)| at).take(2)).collect();
    for at in places {
        let content = &mut messages[at]["content"];
        if let Value::String(text) = content {
            *content = json!([{"type": "text", "text": std::mem::take(text)}]);
        }
        if let Some(last) = content.as_array_mut().and_then(|parts| parts.last_mut()) {
            last["cache_control"] = json!({"type": "ephemeral"});
        }
    }
}

fn content(shown: &[Shown]) -> Value {
    if shown.iter().all(|part| matches!(part, Shown::Text(_))) {
        return Value::String(joined(shown));
    }
    shown
        .iter()
        .map(|part| match part {
            Shown::Text(text) => object([("type", string("text")), ("text", string(*text))]),
            Shown::Image { media_type, data } => object([
                ("type", string("image_url")),
                ("image_url", object([("url", Value::String(data_url(media_type, data)))])),
            ]),
        })
        .collect()
}

fn joined(shown: &[Shown]) -> String {
    let texts: Vec<&str> = shown
        .iter()
        .filter_map(|part| match part {
            Shown::Text(text) => Some(*text),
            Shown::Image { .. } => None,
        })
        .collect();
    texts.join("\n\n")
}

/// A tool message holds text only, so pictures follow in a user message once all results are
/// there.
fn add_results(call: &Call, messages: &mut Vec<Value>, outcomes: &[Outcome]) {
    let mut pictures: Vec<Shown> = Vec::new();
    let mut titles: Vec<String> = Vec::new();
    for outcome in outcomes {
        let mut text = match outcome.loaded {
            [] => joined(&outcome.content),
            loaded => call.names_of(loaded),
        };
        if outcome.content.iter().any(|part| matches!(part, Shown::Image { .. })) {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str("[The picture is in the next message.]");
            titles.push(outcome.name.clone());
        }
        messages.push(object([
            ("role", string("tool")),
            ("tool_call_id", string(&outcome.id)),
            ("content", Value::String(text)),
        ]));
    }
    for outcome in outcomes {
        pictures.extend(outcome.content.iter().filter(|part| matches!(part, Shown::Image { .. })).cloned());
    }
    if !pictures.is_empty() {
        let title = format!("Pictures from the results of {}:", titles.join(", "));
        pictures.insert(0, Shown::Text(&title));
        messages.push(object([("role", string("user")), ("content", content(&pictures))]));
    }
}

fn assistant(call: &Call, pieces: &[Piece]) -> Value {
    let mut text = String::new();
    let mut inline = String::new();
    let mut reasoning = Reasoning::default();
    let mut calls: Vec<Value> = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Text(piece) => text.push_str(piece),
            Piece::Reasoning { text: thought, opaque } => {
                if let Some(owner) = opaque.text("call") {
                    let place = pieces.iter().filter_map(|piece| match piece {
                        Piece::Call { original_id, .. } => Some(*original_id),
                        _ => None,
                    });
                    reasoning.of_calls.push((
                        {
                            let mut place = place;
                            place.position(|id| id == owner)
                        },
                        opaque,
                    ));
                } else if opaque.text("field") == Some(THINK) {
                    inline.push_str(THINK);
                    inline.push_str(thought);
                    inline.push_str(END_THINK);
                } else {
                    reasoning.add(thought, opaque);
                }
            }
            Piece::Call { id, name, arguments, .. } => {
                let function = object([("name", string(name)), ("arguments", string(arguments.as_ref()))]);
                calls.push(object([
                    ("id", string(id)),
                    ("type", string("function")),
                    ("function", function),
                ]));
            }
        }
    }
    for (place, opaque) in &reasoning.of_calls {
        if let (Some(place), Some(extra)) = (place, opaque.get("extra_content"))
            && let Some(owner) = calls.get_mut(*place)
        {
            owner["extra_content"] = extra.clone();
        }
    }
    let mut message = object([("role", string("assistant")), ("content", Value::String(inline + &text))]);
    reasoning.write(call, &mut message);
    if !calls.is_empty() {
        message["tool_calls"] = Value::Array(calls);
    }
    message
}

/// The reasoning of one assistant message, back in the shape it came in.
#[derive(Default)]
struct Reasoning<'a> {
    text: String,
    field: Option<&'a str>,
    details: Vec<Value>,
    of_calls: Vec<(Option<usize>, &'a Value)>,
}

impl<'a> Reasoning<'a> {
    fn add(&mut self, text: &str, opaque: &'a Value) {
        self.text.push_str(text);
        self.field = self.field.or(opaque.text("field"));
        for detail in opaque.list("details").into_iter().flatten() {
            let mut detail = detail.clone();
            // The reader leaves this text out, because it is the same as ours.
            if detail.text("type") == Some("reasoning.text") && detail.get("text").is_none() {
                detail["text"] = json!(text);
            }
            add_detail(&mut self.details, &detail);
        }
    }

    fn write(self, call: &Call, message: &mut Value) {
        let default = call.endpoint.dialect.reasoning_field.as_str();
        if !self.details.is_empty() && call.may_send("reasoning_details") {
            message["reasoning_details"] = Value::Array(self.details);
            return;
        }
        let field = self.field.unwrap_or(default);
        // Some makers refuse a message without the field, even when there was no reasoning.
        let dialect = &call.endpoint.dialect;
        let by_profile = call.profile.replay == Replay::Required && dialect.reasoning != ReasoningStyle::None;
        let required = dialect.reasoning_required.unwrap_or(by_profile);
        if (required || !self.text.is_empty()) && call.may_send(field) {
            message[field] = Value::String(self.text);
        }
    }
}

/// Pieces of one detail belong together: the same place and the same type.
fn add_detail(details: &mut Vec<Value>, piece: &Value) {
    let same = details.last_mut().filter(|last| {
        ["type", "index", "id"]
            .iter()
            .all(|name| last.get(name) == piece.get(name) || piece.get(name).is_none())
    });
    let (Some(last), Some(piece)) = (same.and_then(Value::as_object_mut), piece.as_object()) else {
        details.push(piece.clone());
        return;
    };
    for (name, value) in piece {
        match (last.get_mut(name), value) {
            (Some(Value::String(all)), Value::String(more))
                if matches!(name.as_str(), "text" | "summary" | "data" | "signature") =>
            {
                all.push_str(more);
            }
            (Some(old), value) if old.is_null() => *old = value.clone(),
            (Some(_), _) => {}
            (None, value) => drop(last.insert(name.clone(), value.clone())),
        }
    }
}

/// Where the text of a server that doesn't take thinking out of it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tags {
    /// Nothing but white space or the start of a tag has come.
    Start,
    Thinking,
    /// The rest is the answer, whatever is in it.
    Answer,
}

pub(crate) struct Reader {
    tags: Tags,
    /// Text that may be the first half of a tag.
    held: String,
    thinking: Thinking,
    calls: Vec<Slot>,
}

/// The current run of reasoning.
#[derive(Default)]
struct Thinking {
    open: bool,
    text: String,
    field: Option<&'static str>,
    details: Vec<Value>,
}

/// One call as the server numbers it.
struct Slot {
    index: Option<i64>,
    id: String,
    /// The number the emitter gave, and the id it goes by. Absent until the name has come.
    number: Option<(usize, String)>,
    /// Arguments that came before the name.
    early: String,
}

impl Reader {
    pub fn new(think_tags: bool) -> Self {
        Self {
            tags: if think_tags { Tags::Start } else { Tags::Answer },
            held: String::new(),
            thinking: Thinking::default(),
            calls: Vec::new(),
        }
    }

    fn read_reasoning(&mut self, delta: &Value, to: &mut Emitter) {
        // Two names in one event hold the same text.
        let named = REASONING_FIELDS.into_iter().find_map(|field| Some((field, delta.text(field)?)));
        let details = delta.list("reasoning_details").unwrap_or_default();
        let from_details: String;
        let text = match named {
            Some((field, text)) => {
                self.thinking.field.get_or_insert(field);
                text
            }
            None => {
                let texts = details.iter().filter_map(|d| d.text("text").or_else(|| d.text("summary")));
                from_details = texts.collect();
                &from_details
            }
        };
        if text.is_empty() && details.is_empty() {
            return;
        }
        // It has a field of its own here, so tags in the text are just text.
        self.tags = Tags::Answer;
        self.thinking.open = true;
        self.thinking.text.push_str(text);
        details.iter().for_each(|detail| add_detail(&mut self.thinking.details, detail));
        to.reasoning(text);
    }

    fn end_reasoning(&mut self, to: &mut Emitter) {
        let mut run = std::mem::take(&mut self.thinking);
        if !run.open {
            return;
        }
        if let [detail] = run.details.as_mut_slice()
            && detail.text("type") == Some("reasoning.text")
            && detail.text("text") == Some(&run.text)
            && let Some(detail) = detail.as_object_mut()
        {
            // The message holds this text already. Twice would double the session file.
            detail.shift_remove("text");
        }
        let mut fields = Map::new();
        fields.extend(run.field.map(|field| ("field".to_owned(), json!(field))));
        if !run.details.is_empty() {
            fields.insert("details".into(), Value::Array(run.details));
        }
        to.end_reasoning(Value::Object(fields));
    }

    fn read_text(&mut self, text: &str, to: &mut Emitter) {
        if self.tags == Tags::Answer {
            return self.show(text, to);
        }
        self.held.push_str(text);
        if self.tags == Tags::Start {
            let start = self.held.trim_start();
            if start.len() < THINK.len() && THINK.starts_with(start) {
                return;
            }
            let Some(rest) = start.strip_prefix(THINK) else {
                self.tags = Tags::Answer;
                let held = std::mem::take(&mut self.held);
                return self.show(&held, to);
            };
            self.held = rest.to_owned();
            self.tags = Tags::Thinking;
        }
        if let Some((thought, answer)) = self.held.split_once(END_THINK) {
            to.reasoning(thought);
            to.end_reasoning(json!({"field": THINK}));
            self.tags = Tags::Answer;
            let answer = answer.to_owned();
            self.held.clear();
            return self.show(&answer, to);
        }
        // The end may be the first half of the closing tag.
        let half = (1..END_THINK.len()).rev().find(|n| self.held.ends_with(&END_THINK[..*n])).unwrap_or(0);
        let rest = self.held.split_off(self.held.len() - half);
        to.reasoning(&std::mem::replace(&mut self.held, rest));
    }

    fn show(&mut self, text: &str, to: &mut Emitter) {
        if !text.is_empty() {
            self.end_reasoning(to);
            to.text(text);
        }
    }

    fn end_text(&mut self, to: &mut Emitter) {
        let held = std::mem::take(&mut self.held);
        match self.tags {
            Tags::Thinking => {
                to.reasoning(&held);
                to.end_reasoning(json!({"field": THINK}));
            }
            Tags::Start | Tags::Answer => self.show(&held, to),
        }
        self.tags = Tags::Answer;
    }

    /// Finds the call a piece belongs to: by number, else by id, else the last one. A new id
    /// under a known number is a new call.
    fn slot(&mut self, piece: &Value) -> usize {
        let index = piece.at("index").and_then(|index| {
            index.as_i64().or_else(|| index.as_str()?.trim().parse().ok()).filter(|index| *index >= 0)
        });
        let id = piece.text("id").unwrap_or_default().trim();
        let named = piece.text("function.name").is_some_and(|name| !name.is_empty());
        let found = match index {
            Some(_) => self.calls.iter().rposition(|slot| slot.index == index),
            None if !id.is_empty() => self.calls.iter().rposition(|slot| slot.id == id),
            // Without a number and an id, a name begins a call.
            None if named => None,
            None => self.calls.len().checked_sub(1),
        };
        match found {
            Some(at) if id.is_empty() || self.calls[at].id.is_empty() || self.calls[at].id == id => {
                if self.calls[at].id.is_empty() {
                    self.calls[at].id = id.to_owned();
                }
                at
            }
            _ => {
                self.calls.push(Slot { index, id: id.to_owned(), number: None, early: String::new() });
                self.calls.len() - 1
            }
        }
    }

    fn read_call(&mut self, piece: &Value, to: &mut Emitter) {
        self.end_text(to);
        self.end_reasoning(to);
        let at = self.slot(piece);
        let slot = &mut self.calls[at];
        // A name comes once. Servers that repeat it in every piece mean the same call.
        if slot.number.is_none()
            && let Some(name) = piece.text("function.name").filter(|name| !name.is_empty())
        {
            let (number, id) = to.start_call(&slot.id, name);
            to.call_arguments(number, &std::mem::take(&mut slot.early));
            slot.number = Some((number, id));
        }
        let written = match piece.at("function.arguments") {
            Some(Value::String(text)) => text.clone(),
            // Some servers send the object itself.
            Some(value) => value.to_string(),
            None => String::new(),
        };
        match &slot.number {
            Some((number, id)) => {
                if let Some(extra) = piece.at("extra_content") {
                    to.attach_to_call(id, "extra_content", extra);
                }
                to.call_arguments(*number, &written);
            }
            None => slot.early.push_str(&written),
        }
    }

    /// Calls that never got a name still need an answer, and that answer names real tools.
    fn start_nameless_calls(&mut self, to: &mut Emitter) {
        for slot in self.calls.iter_mut().filter(|slot| slot.number.is_none()) {
            let (number, id) = to.start_call(&slot.id, "");
            to.call_arguments(number, &std::mem::take(&mut slot.early));
            slot.number = Some((number, id));
        }
    }

    fn read_content(&mut self, content: &Value, to: &mut Emitter) {
        match content {
            Value::String(text) => self.read_text(text, to),
            // Mistral sends a list, with thinking as one kind of part.
            Value::Array(parts) => {
                for part in parts {
                    if let Some(thinking) = part.list("thinking") {
                        let text: String = thinking.iter().filter_map(|part| part.text("text")).collect();
                        self.read_reasoning(&json!({"reasoning_content": text}), to);
                    } else if let Some(text) = part.text("text") {
                        self.read_text(text, to);
                    }
                }
            }
            _ => {}
        }
    }

    fn read_choice(&mut self, choice: &Value, part: &str, to: &mut Emitter) -> Result<(), Trouble> {
        if let Some(delta) = choice.at(part) {
            self.read_reasoning(delta, to);
            if let Some(content) = delta.at("content") {
                self.read_content(content, to);
            }
            if let Some(refusal) = delta.text("refusal").filter(|refusal| !refusal.is_empty()) {
                self.read_text(refusal, to);
            }
            for piece in delta.list("tool_calls").unwrap_or_default() {
                self.read_call(piece, to);
            }
        }
        if let Some(word) = choice.text("finish_reason").filter(|word| !word.is_empty())
            && !to.has_finished()
        {
            self.end_text(to);
            self.end_reasoning(to);
            self.start_nameless_calls(to);
            to.finish(word)?;
        }
        Ok(())
    }

    fn read(&mut self, value: &Value, part: &str, to: &mut Emitter) -> Result<(), Trouble> {
        to.start(value.text("model"), value.text("generation_id").or_else(|| value.text("id")));
        read_usage(value, to);
        // We ask for one answer. If more come, the first is ours.
        let ours = |choice: &&Value| choice.at("index").and_then(Read::count).unwrap_or(0) == 0;
        match value.list("choices").unwrap_or_default().iter().find(ours) {
            Some(choice) => self.read_choice(choice, part, to),
            None => Ok(()),
        }
    }
}

fn read_usage(value: &Value, to: &mut Emitter) {
    // Moonshot has put it inside the choice.
    let usage = value.at("usage").or_else(|| value.list("choices")?.first()?.at("usage"));
    let Some(usage) = usage.filter(|usage| usage.is_object()) else { return };
    let count = |names: &[&str]| names.iter().find_map(|name| usage.at(name)?.count());
    let before = to.last_usage();
    to.usage(Usage {
        input: count(&["prompt_tokens"]).unwrap_or(before.input),
        cache_read: count(&[
            "prompt_tokens_details.cached_tokens",
            "prompt_cache_hit_tokens",
            "cached_tokens",
        ])
        .unwrap_or(before.cache_read),
        cache_write: count(&["cache_creation_input_tokens", "prompt_tokens_details.cache_write_tokens"])
            .unwrap_or(before.cache_write),
        output: count(&["completion_tokens"]).unwrap_or(before.output),
        reasoning: count(&["completion_tokens_details.reasoning_tokens"]).unwrap_or(before.reasoning),
    });
    let choice = value.list("choices").and_then(|all| all.first());
    let metadata = ["delta", "message"].iter().find_map(|part| choice?.at(part)?.at("provider_metadata"));
    read_cost(usage, metadata, to);
}

/// The gateway's own fields, the same in every form.
pub(super) fn read_cost(usage: &Value, metadata: Option<&Value>, to: &mut Emitter) {
    if let Some(cost) = price::named(Some(usage), metadata) {
        to.named_cost(cost);
    }
    let credits = usage.at("credits").and_then(Value::as_f64);
    if let Some(credits) = credits.filter(|credits| credits.is_finite() && *credits > 0.0) {
        to.paid(PaidInCredits { credits, whole: usage.text("paid_with") != Some("both") });
    }
    // Its `notice` explains the prices with every call. Nobody wants that in a conversation, and a session
    // would keep it: `paid` says all that is needed.
}

impl Decoder for Reader {
    fn event(&mut self, event: &Value, to: &mut Emitter) -> Result<(), Trouble> {
        self.read(event, "delta", to)
    }

    fn whole(&mut self, answer: &Value, to: &mut Emitter) -> Result<(), Trouble> {
        self.read(answer, "message", to)
    }
}
