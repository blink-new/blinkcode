//! What all tools here have in common.

use blinkcode_protocol::ToolSpec;
use serde_json::{Value, json};

pub fn spec(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolSpec {
    ToolSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
    }
}

/// The part of the trait that is the same for every tool with a `spec` field.
macro_rules! from_spec {
    () => {
        fn spec(&self) -> &blinkcode_protocol::ToolSpec {
            &self.spec
        }

        fn prepare(&self, input: serde_json::Value) -> Result<serde_json::Value, blinkcode_api::ToolError> {
            crate::args::prepare(&self.spec, input)
        }
    };
}
pub(crate) use from_spec;

/// An argument as text for a title, on one line.
pub fn shown(input: &Value, name: &str) -> String {
    let text = input[name].as_str().unwrap_or_default();
    let mut words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.len() > 200 {
        words.truncate(floor(&words, 200));
        words.push('…');
    }
    words
}

/// The largest cut at or below `at` that does not split a character.
pub fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}
