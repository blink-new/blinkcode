//! A tool that is not in the list of a request runs through one that always is: `CallTool {name,
//! arguments}`. The list stands before the conversation, so it never changes: one more tool in it, and
//! the provider would read everything again at full price.
//!
//! The envelope exists only on the way to the model and back. An answer is opened as soon as it
//! is whole, and a request is closed when it is written. Rules, hooks, events, receipts and the
//! session file know the real tool, because nothing else is there to know.

use std::sync::Arc;

use blinkcode_protocol::{Message, Part, Role, ToolCall, ToolSpec};
use serde_json::{Map, Value};

use crate::arguments::parse_arguments;

pub(crate) const CALL_TOOL: &str = "CallTool";

/// The call that is meant. One that can't be read stays as it is, and the tool itself says what
/// is wrong with it.
pub(crate) fn open(call: ToolCall) -> ToolCall {
    if call.name != CALL_TOOL {
        return call;
    }
    let Ok(Value::Object(mut fields)) = parse_arguments(&call.arguments) else { return call };
    let Some(Value::String(name)) = fields.shift_remove("name") else { return call };
    if name.trim().is_empty() || name == CALL_TOOL {
        return call;
    }
    let arguments = match fields.shift_remove("arguments") {
        // Some models write JSON into a text.
        Some(Value::String(text)) => text,
        Some(Value::Null) => "{}".into(),
        Some(arguments) => arguments.to_string(),
        // And some put the arguments beside the name.
        None => Value::Object(fields).to_string(),
    };
    ToolCall { id: call.id, name, arguments }
}

/// The name in an envelope that is still being written.
pub(crate) fn name_in(partial: &str) -> Option<String> {
    let rest = partial.split_once("\"name\"")?.1.trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    (!rest[..end].contains('\\')).then(|| rest[..end].to_owned())
}

/// The messages of a request with this list of tools. The same call always gives the same
/// text, so that a provider finds what it has read before.
pub(crate) fn close(messages: Vec<Arc<Message>>, tools: &[ToolSpec]) -> Vec<Arc<Message>> {
    let is_listed = |name: &str| tools.iter().any(|tool| tool.name == name);
    if !is_listed(CALL_TOOL) {
        return messages;
    }
    let is_other = |part: &Part| matches!(part, Part::ToolCall(call) if !is_listed(&call.name));
    let closed = messages.into_iter().map(|message| {
        if message.role != Role::Assistant || !message.parts.iter().any(is_other) {
            return message;
        }
        let parts = message.parts.iter().map(|part| match part {
            Part::ToolCall(call) if !is_listed(&call.name) => Part::ToolCall(wrapped(call)),
            other => other.clone(),
        });
        Arc::new(Message { role: message.role, parts: parts.collect() })
    });
    closed.collect()
}

fn wrapped(call: &ToolCall) -> ToolCall {
    let arguments =
        parse_arguments(&call.arguments).unwrap_or_else(|_| Value::String(call.arguments.clone()));
    let mut fields = Map::new();
    fields.insert("name".into(), Value::String(call.name.clone()));
    fields.insert("arguments".into(), arguments);
    ToolCall { id: call.id.clone(), name: CALL_TOOL.into(), arguments: Value::Object(fields).to_string() }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn call(name: &str, arguments: &str) -> ToolCall {
        ToolCall { id: "c".into(), name: name.into(), arguments: arguments.into() }
    }

    #[test]
    fn an_envelope_is_opened_however_it_was_written() {
        let meant = call("mcp__git__log", r#"{"path":"a","max":3}"#);
        for written in [
            r#"{"name": "mcp__git__log", "arguments": {"path": "a", "max": 3}}"#,
            r#"{"arguments": {"path": "a", "max": 3}, "name": "mcp__git__log"}"#,
            r#"{"name": "mcp__git__log", "path": "a", "max": 3}"#,
        ] {
            assert_eq!(open(call(CALL_TOOL, written)), meant, "{written}");
        }
        let as_text = open(call(CALL_TOOL, r#"{"name": "x", "arguments": "{\"a\": 1}"}"#));
        assert_eq!(as_text, call("x", r#"{"a": 1}"#));
        assert_eq!(open(call(CALL_TOOL, r#"{"name": "x"}"#)), call("x", "{}"));
        for wrong in
            ["", "{", r#"{"arguments": {}}"#, r#"{"name": 5}"#, r#"{"name": " "}"#, r#"{"name": "CallTool"}"#]
        {
            assert_eq!(open(call(CALL_TOOL, wrong)), call(CALL_TOOL, wrong), "{wrong}");
        }
        assert_eq!(open(call("Read", r#"{"name": "x"}"#)), call("Read", r#"{"name": "x"}"#));
    }

    #[test]
    fn the_name_is_known_before_the_envelope_is_whole() {
        for (partial, name) in [
            (r#"{"name": "mcp__a__b", "argu"#, Some("mcp__a__b")),
            (r#"{"name":"mcp__a__b""#, Some("mcp__a__b")),
            (r#"{"name": "mcp__a"#, None),
            (r#"{"na"#, None),
            ("", None),
        ] {
            assert_eq!(name_in(partial).as_deref(), name, "{partial}");
        }
    }

    #[test]
    fn only_what_is_not_listed_is_wrapped() {
        let tool =
            |name: &str| ToolSpec { name: name.into(), description: String::new(), input_schema: json!({}) };
        let text = Part::Text { text: "I look.".into() };
        let parts = vec![
            text,
            Part::ToolCall(call("Read", "{}")),
            Part::ToolCall(call("mcp__a__b", r#"{"z":1,"a":2}"#)),
        ];
        let messages =
            vec![Arc::new(Message::user("go")), Arc::new(Message { role: Role::Assistant, parts })];
        let closed = close(messages.clone(), &[tool("Read"), tool(CALL_TOOL)]);
        assert!(Arc::ptr_eq(&closed[0], &messages[0]));
        let calls: Vec<&ToolCall> = closed[1].tool_calls().collect();
        assert_eq!(calls[0], &call("Read", "{}"));
        assert_eq!(calls[1], &call(CALL_TOOL, r#"{"name":"mcp__a__b","arguments":{"z":1,"a":2}}"#));
        assert_eq!(&open(calls[1].clone()), messages[1].tool_calls().nth(1).unwrap());
        // Without the envelope in the list there is no better way than the name itself.
        assert_eq!(close(messages.clone(), &[tool("Read")]), messages);
    }
}
