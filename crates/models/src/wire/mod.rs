//! The three forms of request and answer. Each file has both directions of one form.
//!
//! An encoder turns the tidied history into a body. A decoder reads the events of a stream
//! and tells an [`Emitter`] what they mean; everything the forms have in common lives there.

pub(crate) mod chat;
mod emitter;
pub(crate) mod messages;
pub(crate) mod responses;

use std::collections::BTreeSet;

use blinkcode_protocol::{ModelRequest, ToolSpec, model::Effort};
pub(crate) use emitter::{Emitter, Trouble};
use serde_json::{Map, Value, json};

use crate::{
    ChosenEffort, Endpoint, Format, ModelInfo, Profile, Replay, Temperature,
    history::{Origin, Rules, Turn, tidy},
    json::Read,
    names::Names,
    own::Own,
    pictures::left_out,
};

/// Everything a body is made from.
pub(crate) struct Call<'a> {
    pub request: &'a ModelRequest,
    pub endpoint: &'a Endpoint,
    pub profile: &'a Profile,
    pub model: &'a ModelInfo,
    /// What the person set for this model.
    pub own: Option<&'a Own>,
    pub origin: &'a Origin,
    pub names: &'a Names,
    /// Fields this server refused before.
    pub refused: &'a BTreeSet<String>,
    pub reasoning_from: usize,
    /// Keep prompts cached for an hour instead of five minutes, where that can be chosen.
    pub cache_for_an_hour: bool,
    /// Only providers that keep nothing may answer.
    pub zero_retention: bool,
}

impl Call<'_> {
    pub fn body(&self) -> Map<String, Value> {
        let mut body = match self.origin.format {
            Format::Chat => chat::body(self),
            Format::Responses => responses::body(self),
            Format::Messages => messages::body(self),
        };
        body.extend(self.endpoint.dialect.body.clone());
        body.retain(|name, _| self.may_send(name));
        if let Some(own) = self.own {
            own.add_to(&mut body);
        }
        // Last, so that no field of anybody takes it away.
        if self.zero_retention {
            let provider = body.entry("provider").or_insert_with(|| json!({}));
            if !provider.is_object() {
                *provider = json!({});
            }
            provider["zdr"] = json!(true);
        }
        body
    }

    pub fn may_send(&self, field: &str) -> bool {
        !self.refused.contains(field) && !self.endpoint.dialect.refuses.iter().any(|name| name == field)
    }

    fn turns(&self) -> Vec<Turn<'_>> {
        let rules = Rules {
            origin: self.origin,
            names: self.names,
            images: self.model.images != Some(false),
            system_midway: self.profile.system_midway,
            reasoning_from: if self.profile.replay == Replay::Drop {
                usize::MAX
            } else {
                self.reasoning_from
            },
            left_out: left_out(&self.request.messages, self.profile.large_pictures),
            late_tools: self.takes_late_tools(),
        };
        tidy(&self.request.messages, &rules)
    }

    /// A request without tools can't get any later: Claude refuses a list in which all wait.
    fn takes_late_tools(&self) -> bool {
        let is_refused = ["defer_loading", "tool_reference", "additional_tools"];
        self.endpoint.dialect.late_tools.contains(&self.origin.format)
            && self.profile.late_tools == Some(self.origin.format)
            && !self.request.tools.is_empty()
            && is_refused.iter().all(|field| self.may_send(field))
    }

    /// The result of a call that loaded tools, where their descriptions go another way.
    fn names_of(&self, loaded: &[ToolSpec]) -> String {
        let names: Vec<String> = loaded.iter().map(|tool| self.names.send(&tool.name)).collect();
        format!("Loaded: {}.", names.join(", "))
    }

    pub fn effort(&self) -> ChosenEffort {
        self.profile.choose_effort(self.request.effort, self.model.efforts.as_deref())
    }

    /// What was asked for, or what suits the model, within what model and window allow.
    fn output_tokens(&self) -> Option<u32> {
        let wanted = self.request.max_output_tokens.or(self.profile.output_tokens)?;
        let most = self.model.max_output.map_or(u32::MAX, |most| u32::try_from(most).unwrap_or(u32::MAX));
        let wanted = wanted.min(most);
        let (window, guessed) = self.model.window();
        // Bytes are never fewer than tokens, so most requests need no counting.
        if guessed || rough_size(self.request) + u64::from(wanted) <= window {
            return Some(wanted);
        }
        let left = window.saturating_sub(crate::estimate_request(self.request));
        // With next to nothing left the provider should say that the prompt is too long.
        Some(wanted.min(u32::try_from(left).unwrap_or(u32::MAX).max(4_096)))
    }

    fn temperature(&self) -> Option<f32> {
        self.request.temperature.filter(|_| self.profile.temperature == Temperature::Send)
    }

    fn parallel_calls(&self) -> bool {
        self.endpoint.dialect.parallel_tool_calls
            && self.profile.parallel_tool_calls
            && !self.request.tools.is_empty()
    }

    fn output_schema(&self) -> Option<&Value> {
        let known = self.endpoint.dialect.output_schema && self.model.output_schema != Some(false);
        self.request.output_schema.as_ref().filter(|_| known)
    }

    /// The conversation, for the field that names it. Those of one session are named alike, so
    /// that they reach the machine that has their common start in its cache.
    fn add_conversation(&self, body: &mut Map<String, Value>) {
        if let (Some(field), Some(id)) =
            (&self.endpoint.dialect.conversation_field, &self.request.conversation)
        {
            let id: String = id.split('/').next().unwrap_or(id).chars().take(128).collect();
            body.insert(field.clone(), json!(id));
        }
    }

    /// `"reasoning": {"effort": …}`, which gateways take in every form.
    fn reasoning_object(&self) -> Option<Value> {
        match self.effort() {
            ChosenEffort::Unset => None,
            ChosenEffort::Off => Some(json!({"effort": "none"})),
            ChosenEffort::Level(word) => Some(json!({"effort": word})),
        }
    }
}

pub(crate) fn rough_size(request: &ModelRequest) -> u64 {
    use blinkcode_protocol::{Part, ToolContent};
    let part = |part: &Part| match part {
        Part::Text { text } | Part::Reasoning { text, .. } => text.len(),
        Part::Image { .. } => 2_000,
        Part::ToolCall(call) => call.name.len() + call.arguments.len() + 20,
        Part::ToolResult(result) => {
            let size = |content: &ToolContent| match content {
                ToolContent::Text { text } => text.len(),
                ToolContent::Image { .. } => 2_000,
            };
            20 + result.content.iter().map(size).sum::<usize>()
        }
        Part::LateTools { .. } => 0,
    };
    let messages: usize = request.messages.iter().flat_map(|message| &message.parts).map(part).sum();
    let tools: usize = request
        .tools
        .iter()
        .map(|tool| tool.name.len() + tool.description.len() + tool.input_schema.to_string().len())
        .sum();
    (request.system.len() + messages + tools) as u64
}

/// A schema in the shape strict providers want: an object at the top, with `properties`, and
/// no choice between several forms. The tool itself still checks the real one.
fn tool_schema(schema: &Value) -> Value {
    let mut out = schema.as_object().cloned().unwrap_or_default();
    let mut properties = match out.remove("properties") {
        Some(Value::Object(properties)) => properties,
        _ => Map::new(),
    };
    for choice in ["oneOf", "anyOf", "allOf"] {
        let Some(Value::Array(forms)) = out.remove(choice) else { continue };
        for form in &forms {
            for (name, property) in form.at("properties").and_then(Value::as_object).into_iter().flatten() {
                properties.entry(name.clone()).or_insert_with(|| property.clone());
            }
        }
        // A field is needed when every form needs it, or any of them where all must hold.
        let needs = |form: &Value, name: &Value| form.list("required").is_some_and(|all| all.contains(name));
        let mut required = out.get("required").and_then(Value::as_array).cloned().unwrap_or_default();
        for name in forms.iter().filter_map(|form| form.list("required")).flatten() {
            let needed = choice == "allOf" || forms.iter().all(|form| needs(form, name));
            if needed && !required.contains(name) {
                required.push(name.clone());
            }
        }
        if !required.is_empty() {
            out.insert("required".into(), Value::Array(required));
        }
    }
    out.insert("type".into(), json!("object"));
    out.insert("properties".into(), Value::Object(properties));
    Value::Object(out)
}

/// Like `json!({…})`, which copies every value once more. Here they are moved, because the
/// contents of a long conversation are megabytes.
fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Object(fields.into_iter().map(|(name, value)| (name.to_owned(), value)).collect())
}

fn string(text: impl Into<String>) -> Value {
    Value::String(text.into())
}

fn is_closed(schema: &Value) -> bool {
    schema.get("additionalProperties") == Some(&Value::Bool(false))
}

fn data_url(media_type: &str, data: &str) -> String {
    format!("data:{media_type};base64,{data}")
}

/// How many tokens an older Claude may think, for each level.
fn thinking_budget(effort: Option<Effort>) -> Option<u32> {
    Some(match effort? {
        Effort::Off => return None,
        Effort::Minimal => 1_024,
        Effort::Low => 4_096,
        Effort::Medium => 10_000,
        Effort::High => 20_000,
        Effort::Xhigh => 32_000,
        Effort::Max => 48_000,
    })
}

/// Reads the answer to one request.
pub(crate) trait Decoder: Send {
    /// One event of the stream.
    fn event(&mut self, event: &Value, to: &mut Emitter) -> Result<(), Trouble>;

    /// A whole answer, from a server that didn't stream though it was asked to.
    fn whole(&mut self, answer: &Value, to: &mut Emitter) -> Result<(), Trouble>;
}

pub(crate) fn decoder(format: Format, profile: &Profile) -> Box<dyn Decoder> {
    match format {
        Format::Chat => Box::new(chat::Reader::new(profile.think_tags)),
        Format::Responses => Box::new(responses::Reader::default()),
        Format::Messages => Box::new(messages::Reader::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-116
    #[test]
    fn a_schema_with_forms_becomes_one_object() {
        assert_eq!(tool_schema(&json!(null)), json!({"type": "object", "properties": {}}));
        let either = tool_schema(&json!({"description": "d", "oneOf": [
            {"properties": {"a": {"type": "string"}, "b": {}}, "required": ["a", "b"]},
            {"properties": {"a": {"type": "integer"}, "c": {}}, "required": ["a"]}
        ]}));
        assert_eq!(
            either,
            json!({"description": "d", "required": ["a"], "type": "object",
                   "properties": {"a": {"type": "string"}, "b": {}, "c": {}}})
        );
        let plain = json!({"type": "object", "properties": {"p": {"$ref": "#/$defs/x"}}, "$defs": {"x": {}}});
        assert_eq!(tool_schema(&plain), plain);
    }
}
