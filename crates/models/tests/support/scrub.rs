//! Takes everything out of a recorded answer that belongs to an account or to one call.
//!
//! It works by what may stay, not by what must go: a field nobody has thought of is emptied.

use std::collections::HashMap;

use serde_json::{Value, json};

/// Texts that are the answer itself, or words of the protocol.
const TEXTS: &[&str] = &[
    "type",
    "object",
    "role",
    "model",
    "status",
    "text",
    "delta",
    "content",
    "thinking",
    "reasoning",
    "reasoning_content",
    "arguments",
    "partial_json",
    "name",
    "finish_reason",
    "stop_reason",
    "phase",
    "format",
    "effort",
];
/// What a provider wants back unread. It can hold more than anybody sees.
const SEALED: &[&str] = &["signature", "encrypted_content", "data"];
const REMOVED: &str = "removed";

/// Knows each id it replaced, so that a call and its result still belong together.
#[derive(Default)]
pub struct Scrubber {
    ids: HashMap<String, String>,
}

impl Scrubber {
    /// The answer without what must not be kept. An error names what could not be judged, and
    /// then nothing may be written.
    pub fn clean(&mut self, answer: &[u8], secret: &str) -> Result<String, String> {
        let text = std::str::from_utf8(answer).map_err(|_| "the answer is not UTF-8".to_owned())?;
        let mut out = String::new();
        for line in text.lines() {
            if let Some(data) = line.strip_prefix("data:") {
                let data = data.trim();
                if data == "[DONE]" {
                    out.push_str("data: [DONE]\n");
                    continue;
                }
                let mut value: Value =
                    serde_json::from_str(data).map_err(|error| format!("an event is not JSON: {error}"))?;
                self.walk("", &mut value);
                out.push_str(&format!("data: {value}\n"));
            } else if let Some(name) = line.strip_prefix("event:") {
                let name = name.trim();
                if !name.chars().all(|c| c.is_ascii_lowercase() || c == '.' || c == '_') {
                    return Err(format!("an event has the odd name {name:?}"));
                }
                out.push_str(&format!("event: {name}\n"));
            } else if line.starts_with(':') {
                out.push_str(": comment\n");
            } else if line.trim().is_empty() {
                out.push('\n');
            } else {
                return Err("a line is neither data nor a comment".into());
            }
        }
        // A last look, whatever the rules above say.
        if out.contains(secret) || self.ids.keys().any(|id| id.len() > 6 && out.contains(id.as_str())) {
            return Err("the key or an id is still in it".into());
        }
        Ok(out)
    }

    fn walk(&mut self, name: &str, value: &mut Value) {
        match value {
            Value::Object(fields) => fields.iter_mut().for_each(|(name, value)| self.walk(name, value)),
            Value::Array(all) => all.iter_mut().for_each(|value| self.walk(name, value)),
            Value::String(text) if is_id(name) => {
                if !text.is_empty() {
                    let next = format!("id-{}", self.ids.len() + 1);
                    *text = self.ids.entry(text.clone()).or_insert(next).clone();
                }
            }
            Value::String(text) if SEALED.contains(&name) && !text.is_empty() => *text = "sealed".into(),
            Value::String(text) if !TEXTS.contains(&name) && !text.is_empty() => *text = REMOVED.into(),
            Value::Number(_) if !is_count(name) => *value = json!(0),
            _ => {}
        }
    }
}

fn is_id(name: &str) -> bool {
    let name = name.to_lowercase();
    name == "id" || name.ends_with("_id") || name.ends_with("generationid")
}

/// Places, tokens and money of this one call. Times and what is left of an account are neither.
fn is_count(name: &str) -> bool {
    name.ends_with("index") || name.contains("token") || name == "sequence_number" || name == "cost"
}
