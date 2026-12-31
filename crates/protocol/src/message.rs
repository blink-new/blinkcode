//! The conversation, in one provider-neutral form.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    ToolSpec,
    cut::{floor, named_in},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Part {
    Text {
        text: String,
    },
    /// The model's thinking. `opaque` is what the provider needs back unchanged on the next
    /// turn (a signature, an encrypted block); it is never shown.
    Reasoning {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opaque: Option<Value>,
    },
    Image {
        media_type: String,
        /// Base64, without a `data:` prefix.
        data: String,
    },
    ToolCall(ToolCall),
    ToolResult(ToolResult),
    /// Tools of servers that were loaded in the middle of a conversation, beside the result of the
    /// call that loaded them. That result describes them in words; a provider that takes tools late
    /// gets this instead, in the way of its maker.
    LateTools {
        call_id: String,
        tools: Vec<ToolSpec>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Exactly what the model wrote. It may not be valid JSON: repairing it is a decision
    /// of the engine, and the original is kept so it can be shown and replayed.
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    pub call_id: String,
    pub content: Vec<ToolContent>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_error: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolContent {
    Text { text: String },
    Image { media_type: String, data: String },
}

/// How texts of the program inside a message of the person begin: facts about the place, notices,
/// the instructions of a skill, what a prompt named with `@`, and a command the person ran.
pub const PROGRAM_MARKS: [&str; 6] =
    ["<environment>\n", "<program-note>\n", "<skill name=", "<attached ", OWN_COMMAND, RECORD];
/// The record that stands in place of the earlier part of a conversation.
pub const RECORD: &str = "<earlier-work>\n";
/// A command the person ran themselves, and what it printed.
pub const OWN_COMMAND: &str = "<own-command>\n";

/// Bytes of a result that isn't worth clearing. What takes its place is shorter.
const SHORT_RESULT: usize = 400;
const CLEARED: &str = "[Cleared to make room";
/// Tools that change nothing, so that a call can be made again at any time.
const ONLY_READ: [&str; 3] = ["Read", "Grep", "Glob"];

/// Around a text that is in the person's message and was written by somebody else: they pasted it, or
/// picked it from what an agent offered.
pub const BROUGHT: (&str, &str) = ("<pasted>\n", "\n</pasted>");

/// The text with that around it.
pub fn brought(text: &str) -> String {
    format!("{}{text}{}", BROUGHT.0, BROUGHT.1)
}

/// What came along, when this whole text is such a one. An end mark inside it ends nothing.
pub fn as_brought(text: &str) -> Option<&str> {
    text.strip_prefix(BROUGHT.0)?.strip_suffix(BROUGHT.1)
}

/// A paste this short, on one line, is a path, an address or a command. Somebody pastes that on
/// purpose, so it counts as typed.
pub fn is_short_paste(text: &str) -> bool {
    text.chars().count() <= 200 && !text.trim_end().contains(['\n', '\r'])
}

/// Whether the program put this text into a message, and not the person.
pub fn is_of_program(text: &str) -> bool {
    PROGRAM_MARKS.iter().any(|mark| text.starts_with(mark))
}

impl Part {
    /// A text that came along from elsewhere, as a part of its own between what was typed.
    pub fn brought(text: &str) -> Self {
        Self::Text { text: brought(text) }
    }
}

impl Message {
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self { role, parts: vec![Part::Text { text: text.into() }] }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self::text(Role::User, text)
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self::text(Role::Assistant, text)
    }

    pub fn tool_calls(&self) -> impl Iterator<Item = &ToolCall> {
        self.parts.iter().filter_map(|part| match part {
            Part::ToolCall(call) => Some(call),
            _ => None,
        })
    }

    /// Makes room: long tool results are replaced by a line that says where they are, but not a
    /// skill. Whoever replays a session does the same, so that a resumed conversation is byte for
    /// byte what it was. `calls` is the message with the calls these results answer.
    ///
    /// Only reading is ever asked for again. A command may have moved a database or pushed a
    /// branch, so what it said is kept: `keep` puts a text into a file and gives its place.
    pub fn clear_results(&mut self, calls: Option<&Self>, keep: &mut dyn FnMut(&str) -> Option<String>) {
        for part in &mut self.parts {
            let Part::ToolResult(result) = part else { continue };
            // What the work goes by is no old result.
            let is_skill = |content: &ToolContent| matches!(content, ToolContent::Text { text } if text.starts_with("<skill name="));
            let size = |content: &ToolContent| match content {
                ToolContent::Text { text } | ToolContent::Image { data: text, .. } => text.len(),
            };
            if result.content.first().is_some_and(is_skill)
                || result.content.iter().map(size).sum::<usize>() <= SHORT_RESULT
            {
                continue;
            }
            let text = result.text();
            if text.contains(CLEARED) {
                continue;
            }
            let call = calls.and_then(|calls| calls.tool_calls().find(|call| call.id == result.call_id));
            let line = if call.is_some_and(|call| ONLY_READ.contains(&call.name.as_str())) {
                format!("{CLEARED}. Read it again if you need it.]")
            } else if let Some(whole) = named_in(&text) {
                format!("{CLEARED}. {whole}]")
            } else if let Some(place) = keep(&text) {
                format!("{CLEARED}. All of it is in {place}.]")
            } else {
                format!("{CLEARED}, and not kept. Don't repeat a command only to see this again.]")
            };
            // Why something failed is short, and worth more than that it did.
            let line = match text.lines().next().filter(|_| result.is_error) {
                Some(first) => format!("{}\n{line}", &first[..floor(first, SHORT_RESULT / 2)]),
                None => line,
            };
            result.content = vec![ToolContent::Text { text: line }];
        }
    }

    /// What the person wrote in it. The program puts texts of its own beside that, each a part
    /// that begins with one of its marks.
    pub fn words_of_person(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|part| match part {
            Part::Text { text } if !is_of_program(text) => Some(text.as_str()),
            _ => None,
        })
    }

    /// What the person sent as they see it: typed and pasted in one, without marks.
    pub fn as_sent(parts: &[Part]) -> String {
        let (mut text, mut follows) = (String::new(), true);
        for part in parts {
            let Part::Text { text: more } = part else {
                follows = text.is_empty();
                continue;
            };
            if !follows {
                text.push('\n');
            }
            text.push_str(as_brought(more).unwrap_or(more));
            follows = true;
        }
        text
    }

    /// The visible text, without thinking, images or tool traffic.
    pub fn plain_text(&self) -> String {
        self.parts
            .iter()
            .filter_map(|part| match part {
                Part::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl ToolResult {
    /// Its texts, one below the other.
    pub fn text(&self) -> String {
        let texts = self.content.iter().filter_map(|content| match content {
            ToolContent::Text { text } => Some(text.as_str()),
            ToolContent::Image { .. } => None,
        });
        texts.collect::<Vec<_>>().join("\n")
    }

    pub fn ok(call_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            call_id: call_id.into(),
            content: vec![ToolContent::Text { text: text.into() }],
            is_error: false,
        }
    }

    pub fn error(call_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self { is_error: true, ..Self::ok(call_id, text) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_results_are_cleared_and_short_ones_stay() {
        let long = ToolResult::error("a", "x".repeat(5_000));
        let short = ToolResult::ok("b", "done");
        let text = Part::Text { text: "y".repeat(5_000) };
        let parts = vec![Part::ToolResult(long), Part::ToolResult(short.clone()), text.clone()];
        let mut message = Message { role: Role::Tool, parts };
        message.clear_results(None, &mut |_| None);
        let Part::ToolResult(cleared) = &message.parts[0] else { panic!() };
        assert!(cleared.is_error && cleared.call_id == "a" && cleared.content.len() == 1);
        assert_eq!(message.parts[1..], [Part::ToolResult(short), text]);
        let once = message.clone();
        message.clear_results(None, &mut |_| panic!("nothing is left to keep"));
        assert_eq!(message, once);
    }

    /// Nobody is asked to run a migration a second time to see what it said.
    #[test]
    fn what_a_command_said_is_kept_and_named() {
        let names = ["Bash", "Read", "mcp__db__migrate", "Bash", "Bash"];
        let ids = ["a", "b", "c", "d", "e"];
        let calls = ids.iter().zip(names).map(|(id, name)| {
            Part::ToolCall(ToolCall { id: (*id).into(), name: name.into(), arguments: "{}".into() })
        });
        let calls = Message { role: Role::Assistant, parts: calls.collect() };
        let long = |what: &str| format!("{what}\n{}", "row\n".repeat(500));
        let place = "The whole output is in /out/shell_1.txt.";
        let results = [
            ToolResult::ok("a", long("moved")),
            ToolResult::ok("b", long("file")),
            ToolResult::ok("c", long("server")),
            ToolResult::ok("d", crate::cut::cut(&long("output"), 600, place).unwrap()),
            ToolResult::error("e", long("relation exists")),
        ];
        let parts = results.into_iter().map(Part::ToolResult).collect();
        let mut message = Message { role: Role::Tool, parts };
        let mut kept = Vec::new();
        message.clear_results(Some(&calls), &mut |text| {
            kept.push(text.lines().next().unwrap().to_owned());
            Some(format!("/out/{}.txt", kept.len()))
        });
        let lines = message.parts.iter().map(|part| match part {
            Part::ToolResult(result) => result.text(),
            _ => panic!("{part:?}"),
        });
        assert_eq!(
            lines.collect::<Vec<_>>(),
            [
                "[Cleared to make room. All of it is in /out/1.txt.]",
                "[Cleared to make room. Read it again if you need it.]",
                "[Cleared to make room. All of it is in /out/2.txt.]",
                "[Cleared to make room. The whole output is in /out/shell_1.txt.]",
                "relation exists\n[Cleared to make room. All of it is in /out/3.txt.]",
            ]
        );
        assert_eq!(kept, ["moved", "server", "relation exists"]);
    }
}
