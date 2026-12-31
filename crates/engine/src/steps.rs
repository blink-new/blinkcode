//! What was done, put down by the program and not by a model: for when a conversation has to
//! make room and no summary can be had.

use std::sync::Arc;

use blinkcode_models::estimate_tokens;
use blinkcode_protocol::{Message, Part, Role, ToolContent, ToolResult};

use crate::{filling::about, fit::within};

/// Bytes of an answer of the model. The last one says most about where the work stands.
const LAST_ANSWER: usize = 3_000;
const ANSWER: usize = 300;
/// Bytes of what went wrong in a call.
const FAILURE: usize = 300;

/// The steps of a conversation in at most about `room` tokens, the newest kept first.
/// `earlier` is what the summary before this one said.
pub(crate) fn written_down(messages: &[Arc<Message>], earlier: Option<&str>, room: u64) -> String {
    let head = "The program wrote this list, because no summary could be had. Look at the files before you \
                rely on it.";
    let mut left = room.saturating_sub(estimate_tokens(head));
    let mut text = String::from(head);
    if let Some(earlier) = earlier.filter(|earlier| !earlier.trim().is_empty()) {
        // It may have half of the room: what came after it is not in it.
        let earlier = within(earlier, left / 2);
        left = left.saturating_sub(estimate_tokens(&earlier));
        text.push_str(&format!("\n\nWhat was known before:\n{earlier}"));
    }
    let steps = steps(messages);
    let mut kept: Vec<&str> = Vec::new();
    for step in steps.iter().rev() {
        let tokens = estimate_tokens(step) + 1;
        if tokens > left {
            break;
        }
        left -= tokens;
        kept.push(step);
    }
    let left_out = steps.len() - kept.len();
    text.push_str("\n\nThe last steps, oldest first:\n");
    if left_out > 0 {
        text.push_str(&format!("- {left_out} steps before these are left out\n"));
    }
    for step in kept.iter().rev() {
        text.push_str(step);
        text.push('\n');
    }
    text.trim_end().to_owned()
}

fn steps(messages: &[Arc<Message>]) -> Vec<String> {
    let last = messages
        .iter()
        .rposition(|message| message.role == Role::Assistant && !message.plain_text().trim().is_empty());
    let mut steps = Vec::new();
    for (at, message) in messages.iter().enumerate().filter(|(_, message)| message.role == Role::Assistant) {
        // An id is unique only within one answer, and the results stand right behind it.
        let results = messages.get(at + 1).map_or(&[][..], |next| &next.parts);
        let result_of = |id: &str| {
            results.iter().find_map(|part| match part {
                Part::ToolResult(result) if result.call_id == id => Some(result),
                _ => None,
            })
        };
        for part in &message.parts {
            match part {
                Part::Text { text } if !text.trim().is_empty() => {
                    let most = if Some(at) == last { LAST_ANSWER } else { ANSWER };
                    steps.push(format!("- you said: {}", start_of(text.trim(), most)));
                }
                Part::ToolCall(call) => {
                    let end = result_of(&call.id).map(came_of).unwrap_or_default();
                    steps.push(format!("- {}{end}", about(call)));
                }
                _ => {}
            }
        }
    }
    steps
}

/// How a call ended, when it didn't end well.
fn came_of(result: &ToolResult) -> String {
    if !result.is_error {
        return String::new();
    }
    let text = result.content.iter().find_map(|content| match content {
        ToolContent::Text { text } if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    });
    format!(" (failed: {})", start_of(text.unwrap_or("nothing was said"), FAILURE).replace('\n', " "))
}

fn start_of(text: &str, most: usize) -> String {
    let end = (0..=most.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
    if end < text.len() { format!("{}…", &text[..end]) } else { text.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_protocol::ToolCall;

    #[test]
    fn the_newest_steps_and_what_failed_are_there() {
        let call = |id: usize, name: &str, arguments: &str| {
            let call = ToolCall { id: id.to_string(), name: name.into(), arguments: arguments.into() };
            Arc::new(Message { role: Role::Assistant, parts: vec![Part::ToolCall(call)] })
        };
        let result = |result| Arc::new(Message { role: Role::Tool, parts: vec![Part::ToolResult(result)] });
        let mut messages = vec![Arc::new(Message::user("Fix it"))];
        for n in 0..200 {
            messages.push(call(n, "Read", &format!("{{\"file_path\":\"src/{n}.rs\"}}")));
            messages.push(result(ToolResult::ok(n.to_string(), "text of a file")));
        }
        messages.push(call(900, "Bash", "{\"command\":\"cargo test\"}"));
        messages.push(result(ToolResult::error("900", "error[E0308]\nmismatched types")));
        // The same id once more, for a call that went well.
        messages.push(call(900, "Bash", "{\"command\":\"cargo fmt\"}"));
        messages.push(result(ToolResult::ok("900", "")));
        messages.push(Arc::new(Message::assistant("The parser is wrong in line 7.")));
        let text = written_down(&messages, Some("Port 8080 is taken."), 1_000);
        assert!(estimate_tokens(&text) <= 1_100, "{}", estimate_tokens(&text));
        for piece in [
            "Port 8080 is taken.",
            "- Read src/199.rs\n",
            "- Bash cargo test (failed: error[E0308] mismatched types)",
            "- Bash cargo fmt\n",
            "- you said: The parser is wrong in line 7.",
            "steps before these are left out",
        ] {
            assert!(text.contains(piece), "{piece}: {text}");
        }
        assert!(!text.contains("text of a file") && !text.contains("src/0.rs"));
        assert!(!written_down(&messages, None, 0).is_empty());
    }
}
