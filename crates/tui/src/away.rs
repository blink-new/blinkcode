//! What ended while the window was in the back, for who comes back to it.

use blinkcode_protocol::{Event, EventBody, event::TurnOutcome};

use crate::format;

/// Who was gone for less knows what they were doing.
const LONG_MS: u64 = 5 * 60_000;

#[derive(Debug)]
pub struct Away {
    since: u64,
    done: usize,
    failed: usize,
    /// `cargo test failed`, in their order.
    commands: Vec<String>,
}

impl Away {
    pub fn new(since: u64) -> Self {
        Self { since, done: 0, failed: 0, commands: Vec::new() }
    }

    pub fn hear(&mut self, event: &Event) {
        if let EventBody::TurnFinished { outcome, .. } = &event.body
            && event.agent_id.is_none()
        {
            match outcome {
                TurnOutcome::Done => self.done += 1,
                _ => self.failed += 1,
            }
        }
    }

    pub fn command_ended(&mut self, words: String) {
        self.commands.push(words);
    }

    /// Nothing about a single one: that is on the screen, or the last row says it already.
    pub fn in_words(&self, now: u64) -> Option<String> {
        if now.saturating_sub(self.since) < LONG_MS || self.done + self.failed + self.commands.len() < 2 {
            return None;
        }
        let mut parts = match &self.commands[..] {
            few @ ([] | [_] | [_, _]) => few.to_vec(),
            [first, rest @ ..] => vec![first.clone(), format!("{} other commands ended", rest.len())],
        };
        let prompts = |count: usize, what: &str| {
            (count > 0).then(|| format!("{} {what}", format::plural(count, "prompt", "prompts")))
        };
        parts.extend(prompts(self.failed, "stopped early"));
        parts.extend(prompts(self.done, "answered"));
        Some(format!("While you were away: {}", parts.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_nobody_sees_at_once_is_said() {
        let after = |done, failed, commands: &[&str], minutes: u64| {
            let commands = commands.iter().map(|words| (*words).to_owned()).collect();
            Away { since: 0, done, failed, commands }.in_words(minutes * 60_000)
        };
        assert_eq!(after(3, 0, &[], 4), None, "they know what they were doing");
        assert_eq!(after(1, 0, &[], 60), None, "the answer is there");
        assert_eq!(after(0, 0, &["cargo test failed"], 60), None, "the last row says it");
        let said = |words: &str| Some(format!("While you were away: {words}"));
        assert_eq!(after(3, 0, &[], 60), said("3 prompts answered"));
        assert_eq!(
            after(1, 1, &["cargo test failed"], 60),
            said("cargo test failed, 1 prompt stopped early, 1 prompt answered")
        );
        assert_eq!(
            after(0, 0, &["a ended", "b ended", "c failed"], 60),
            said("a ended, 2 other commands ended")
        );
    }
}
