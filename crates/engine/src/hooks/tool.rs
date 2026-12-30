//! Hooks that are a tool of an MCP server.

use std::{sync::Arc, time::Duration};

use blinkcode_protocol::{PermissionMode, ToolContent};
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

use super::run::{Done, too_slow};
use crate::{PermissionCheck, Verdict, host::AgentHost};

/// How long a tool gets to tell its server that nobody waits any more.
const GRACE: Duration = Duration::from_secs(2);

impl AgentHost {
    /// Calls the tool with what the hook wants to give it. `input` is what every hook gets.
    pub(super) async fn call_hook_tool(
        self: &Arc<Self>,
        (server, tool): (&str, &str),
        arguments: &Value,
        input: &str,
        time: Duration,
    ) -> Done {
        let cancel = CancellationToken::new();
        let work = self.answer_of_tool((server, tool), arguments, input, &cancel);
        tokio::pin!(work);
        let answer = match tokio::time::timeout(time, &mut work).await {
            Ok(answer) => answer,
            Err(_) => {
                cancel.cancel();
                // What it says now comes too late.
                tokio::time::timeout(GRACE, work).await.ok();
                Err(too_slow(time))
            }
        };
        match answer {
            Ok(output) => Done { exit_code: Some(0), output, ..Done::default() },
            Err(trouble) => Done::failed(trouble),
        }
    }

    async fn answer_of_tool(
        self: &Arc<Self>,
        (server, tool): (&str, &str),
        arguments: &Value,
        input: &str,
        cancel: &CancellationToken,
    ) -> Result<String, String> {
        let servers = self.shared.parts.servers.as_ref().ok_or("this session has no MCP servers")?;
        let tool = servers.tool(server, tool).await?;
        let event = serde_json::from_str(input).unwrap_or_default();
        let arguments = tool.prepare(fill(arguments, &event)).map_err(|error| error.to_string())?;
        let mut context = self.context_for(&format!("hook-{}", self.shared.outbox.last_number()));
        context.cancel = cancel.clone();
        let access = tool.access(&arguments, &context).map_err(|error| error.to_string())?;
        // Whoever wrote the hook has said yes to the call, in every mode. That beats no rule that
        // says no, and none that wants a question each time.
        let check = PermissionCheck {
            mode: PermissionMode::Bypass,
            ..self.check(&tool.spec().name, &arguments, &access)
        };
        match self.verdict(&check) {
            Verdict::Allow { confinement, .. } => context.confinement = confinement,
            Verdict::Deny { reason } => return Err(format!("your rules don't allow it. {reason}")),
            Verdict::Ask { reason, .. } => {
                return Err(format!("your rules want you to be asked, which a hook can't do. {reason}"));
            }
        }
        let output = tool.run(arguments, context).await.map_err(|error| error.to_string())?;
        let texts = output.content.into_iter().filter_map(|content| match content {
            ToolContent::Text { text } => Some(text),
            ToolContent::Image { .. } => None,
        });
        Ok(texts.collect::<Vec<_>>().join("\n"))
    }
}

/// Puts values of the event in for `${tool_input.file_path}` and the like, in every text. One that
/// is the whole text keeps its kind, such as a number, and one that isn't there becomes nothing.
fn fill(template: &Value, event: &Value) -> Value {
    match template {
        // Without arguments a tool gets an empty object.
        Value::Null => Value::Object(Map::new()),
        template => fill_in(template, event),
    }
}

fn fill_in(template: &Value, event: &Value) -> Value {
    match template {
        Value::String(text) => fill_text(text, event),
        Value::Array(items) => items.iter().map(|item| fill_in(item, event)).collect(),
        Value::Object(fields) => {
            Value::Object(fields.iter().map(|(name, value)| (name.clone(), fill_in(value, event))).collect())
        }
        other => other.clone(),
    }
}

fn fill_text(text: &str, event: &Value) -> Value {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("${") {
        let Some((path, left)) = after.split_once('}') else { break };
        let value = find(event, path);
        if before.is_empty() && left.is_empty() && out.is_empty() {
            return value.cloned().unwrap_or_else(|| Value::String(String::new()));
        }
        out.push_str(before);
        match value {
            Some(Value::String(text)) => out.push_str(text),
            Some(value) => out.push_str(&value.to_string()),
            None => {}
        }
        rest = left;
    }
    Value::String(out + rest)
}

/// Follows `tool_input.edits.0.new_string`.
fn find<'a>(event: &'a Value, path: &str) -> Option<&'a Value> {
    path.trim().split('.').try_fold(event, |value, name| match value {
        Value::Array(items) => items.get(name.parse::<usize>().ok()?),
        value => value.get(name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// CC-617, CX-183
    #[test]
    fn a_tool_gets_what_happened() {
        let event = json!({"tool_input": {"file_path": "src/a b.rs", "count": 3, "edits": [{"new": "${cwd}"}]}, "cwd": "/p"});
        let wanted = json!({
            "path": "${tool_input.file_path}", "count": "${tool_input.count}", "strict": true,
            "all": ["In ${cwd}: ${tool_input.file_path} ${tool_input.count}", "${tool_input.edits.0.new}"],
            "gone": "${tool_input.no.such}", "open": "cost ${", "plain": "$cwd"
        });
        let expected = json!({
            "path": "src/a b.rs", "count": 3, "strict": true,
            // What comes in is not looked at again.
            "all": ["In /p: src/a b.rs 3", "${cwd}"],
            "gone": "", "open": "cost ${", "plain": "$cwd"
        });
        assert_eq!(fill(&wanted, &event), expected);
        assert_eq!(fill(&Value::Null, &event), json!({}));
    }
}
