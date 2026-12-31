//! Notices a model that makes the same call again and again and learns nothing from it.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use blinkcode_protocol::{ToolContent, ToolResult};
use serde_json::Value;

/// The third identical call with the identical result changes what the model is told.
const HINT_FROM: u32 = 3;
/// Bytes of a result that is sent again although it is the same.
const SHORT: usize = 400;
/// Arguments that change nothing about what a call does.
const NOISE: [&str; 2] = ["timeout", "description"];

/// Counts calls by what was asked and what came back. A poll whose result changes is never
/// counted, and neither is a call after something was written, because then it may matter.
/// Circles of several calls are found too, since the calls between don't reset the count.
#[derive(Debug, Default)]
pub(crate) struct LoopGuard {
    seen: HashMap<u64, u32>,
}

impl LoopGuard {
    /// Records a finished call. From the third equal result on the model gets a note in its
    /// place: what it says is in the conversation already, and would be paid for with each call.
    pub fn note(&mut self, tool: &str, input: &Value, result: &mut ToolResult, only_reads: bool) {
        let Some(hint) = self.record(tool, input, result, only_reads) else { return };
        if result.text().len() > SHORT {
            result.content.clear();
        }
        result.content.push(ToolContent::Text { text: hint });
    }

    fn record(&mut self, tool: &str, input: &Value, result: &ToolResult, only_reads: bool) -> Option<String> {
        if !only_reads && !result.is_error {
            // A command counts as a write too, so its own repeats are kept.
            let key = key(tool, input, result);
            let count = self.seen.get(&key).copied().unwrap_or(0);
            self.seen.clear();
            self.seen.insert(key, count);
        }
        let count = self.seen.entry(key(tool, input, result)).or_insert(0);
        *count += 1;
        let more = match *count {
            0..HINT_FROM => return None,
            HINT_FROM..5 => {
                "Repeating it won't change anything. Use what you already know, or try a different way. If you are \
                 stuck, say what is missing."
            }
            5..8 => "You are going in circles. Do something else now, or say what stops you.",
            _ => "Stop this. Make another call than this one, or end your turn and say what you need.",
        };
        Some(format!(
            "Note from the program: this is call number {count} to {tool} with the same arguments and the same \
             result, which you have above. {more}"
        ))
    }
}

fn key(tool: &str, input: &Value, result: &ToolResult) -> u64 {
    let mut hasher = DefaultHasher::new();
    tool.hash(&mut hasher);
    match input.as_object() {
        Some(object) => {
            for (name, value) in object.iter().filter(|(name, _)| !NOISE.contains(&name.as_str())) {
                name.hash(&mut hasher);
                value.to_string().hash(&mut hasher);
            }
        }
        None => input.to_string().hash(&mut hasher),
    }
    result.is_error.hash(&mut hasher);
    for content in &result.content {
        match content {
            ToolContent::Text { text } => text.hash(&mut hasher),
            ToolContent::Image { data, .. } => data.hash(&mut hasher),
        }
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hints(calls: &[(&str, Value, &str, bool)]) -> Vec<bool> {
        let mut guard = LoopGuard::default();
        calls
            .iter()
            .map(|(tool, input, result, reads)| {
                guard.record(tool, input, &ToolResult::ok("c", *result), *reads).is_some()
            })
            .collect()
    }

    /// MODEL-112, MODEL-113
    #[test]
    fn the_third_same_call_gets_a_hint_also_in_a_circle() {
        let a = ("Read", json!({"file_path": "a"}), "A", true);
        let b = ("Read", json!({"file_path": "b"}), "B", true);
        assert_eq!(
            hints(&[a.clone(), b.clone(), a.clone(), b.clone(), a.clone(), b]),
            [false, false, false, false, true, true]
        );
        let slow = |timeout: u32| ("Bash", json!({"command": "make", "timeout": timeout}), "no rule", false);
        assert_eq!(hints(&[slow(1), slow(2), slow(3)]), [false, false, true]);
    }

    /// MODEL-113
    #[test]
    fn a_poll_with_news_and_a_check_after_a_change_are_fine() {
        let poll = |result| ("Bash", json!({"command": "gh run view"}), result, true);
        assert_eq!(hints(&[poll("1"), poll("2"), poll("3"), poll("4")]), [false; 4]);
        let test = ("Bash", json!({"command": "cargo test"}), "1 failed", true);
        let edit = |n: u32| ("Edit", json!({"n": n}), "ok", false);
        assert_eq!(
            hints(&[test.clone(), edit(1), test.clone(), edit(2), test.clone(), edit(3), test]),
            [false; 7]
        );
    }

    /// Forty equal calls cost forty lines, not forty files.
    #[test]
    fn an_equal_result_is_sent_twice_at_most() {
        let mut guard = LoopGuard::default();
        let mut sent = Vec::new();
        for _ in 0..40 {
            let mut result = ToolResult::ok("c", "a line of a file\n".repeat(300));
            guard.note("Read", &json!({"file_path": "a"}), &mut result, true);
            sent.push(result.text());
        }
        assert!(sent[1].len() > 5_000 && sent[2].len() < 400);
        assert!(sent[2..].concat().len() < 40 * 400);
        assert!(sent[4].contains("in circles") && sent[7].contains("Stop this."));
        let mut short = ToolResult::ok("c", "done");
        (0..3).for_each(|_| guard.note("Bash", &json!({"command": "x"}), &mut short.clone(), true));
        guard.note("Bash", &json!({"command": "x"}), &mut short, true);
        assert!(short.text().starts_with("done\nNote from the program"));
    }

    #[test]
    fn a_failed_edit_does_not_reset_the_count() {
        let mut guard = LoopGuard::default();
        let failed = ToolResult::error("c", "old_string not found");
        let input = json!({"file_path": "a.rs", "old_string": "x"});
        assert!(guard.record("Edit", &input, &failed, false).is_none());
        assert!(guard.record("Edit", &input, &failed, false).is_none());
        assert!(guard.record("Edit", &input, &failed, false).is_some());
    }
}
