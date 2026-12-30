//! The conversation as the next request will hold it.
//!
//! It is only ever added to. That keeps the start of every request the same byte for byte,
//! which is what makes a provider's cache work. The agent keeps it whole: every call has one
//! result, and nothing that was cut off is in it. What a provider's own form needs beyond
//! that is up to the model client.

use std::sync::Arc;

use blinkcode_models::estimate_message;
use blinkcode_protocol::{Message, Part, Role, ToolCall, ToolContent, Usage};

#[derive(Debug, Default)]
pub(crate) struct History {
    entries: Vec<Entry>,
    /// How full the context was after the answer at this place, as the provider counted it.
    counted: Option<(usize, u64)>,
    /// How far our guess was off at the last count.
    scale: Option<f64>,
}

#[derive(Debug)]
struct Entry {
    message: Arc<Message>,
    tokens: u64,
    /// The number of its event. Messages of an earlier run have none.
    number: Option<u64>,
}

impl History {
    pub fn push(&mut self, message: Message, number: Option<u64>) {
        let tokens = estimate_message(&message);
        self.entries.push(Entry { message: Arc::new(message), tokens, number });
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether a provider has read this history before, and so may have it cached.
    pub fn was_counted(&self) -> bool {
        self.counted.is_some()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The provider's own count of the request and the answer that was just added. `fixed` is
    /// our guess for the prompt and the tools.
    pub fn counted(&mut self, usage: &Usage, fixed: u64) {
        if usage.context() == 0 {
            return;
        }
        let guess = fixed + self.guess(0);
        // A server that counts nonsense must not turn our guess into nonsense.
        self.scale = Some((usage.context() as f64 / guess.max(1) as f64).clamp(0.5, 2.0));
        self.counted = Some((self.entries.len(), usage.context()));
    }

    /// How many tokens the next request will hold.
    pub fn context_tokens(&self, fixed: u64) -> u64 {
        match self.counted {
            Some((from, base)) => base + self.scaled(self.guess(from)),
            None => self.scaled(fixed + self.guess(0)),
        }
    }

    fn guess(&self, from: usize) -> u64 {
        self.entries[from..].iter().map(|entry| entry.tokens).sum()
    }

    fn scaled(&self, tokens: u64) -> u64 {
        (tokens as f64 * self.scale.unwrap_or(1.0)) as u64
    }

    /// Nothing but messages of the person, so there is nothing that could be summarised.
    pub fn is_only_the_person(&self) -> bool {
        self.entries.iter().all(|entry| entry.message.role == Role::User)
    }

    /// The model said its last word and waits for the person.
    pub fn ends_with_answer(&self) -> bool {
        self.entries.last().is_some_and(|entry| {
            entry.message.role == Role::Assistant && entry.message.tool_calls().next().is_none()
        })
    }

    /// The last words of the model.
    pub fn last_answer(&self) -> String {
        let last = self.entries.iter().rev().find(|entry| entry.message.role == Role::Assistant);
        last.map(|entry| entry.message.plain_text()).unwrap_or_default()
    }

    /// How many messages come before the newest ones that hold about `fresh` tokens.
    pub fn older_than(&self, fresh: u64) -> usize {
        let mut size = 0;
        self.entries
            .iter()
            .rposition(|entry| {
                size += self.scaled(entry.tokens);
                size > fresh
            })
            .unwrap_or(0)
    }

    /// What clearing the results in the first `upto` messages would free.
    pub fn clearable_tokens(&self, upto: usize) -> u64 {
        let freed: u64 = self.entries[..upto]
            .iter()
            .filter(|entry| entry.message.role == Role::Tool)
            .map(|entry| entry.tokens.saturating_sub(estimate_message(&cleared(&entry.message))))
            .sum();
        self.scaled(freed)
    }

    pub fn clear_before(&mut self, upto: usize) {
        for entry in self.entries[..upto].iter_mut().filter(|entry| entry.message.role == Role::Tool) {
            entry.message = Arc::new(cleared(&entry.message));
            entry.tokens = estimate_message(&entry.message);
        }
        self.counted = None;
    }

    /// The number of the event of the first message from `place` on.
    pub fn number_from(&self, place: usize) -> Option<u64> {
        self.entries.get(place..)?.iter().find_map(|entry| entry.number)
    }

    /// Puts one message in place of the first `upto`.
    pub fn replace_start(&mut self, upto: usize, start: Message) {
        let tokens = estimate_message(&start);
        let entry = Entry { message: Arc::new(start), tokens, number: None };
        self.entries.splice(..upto, [entry]);
        self.counted = None;
    }

    /// What takes the most room, for the person.
    pub fn largest(&self) -> Option<String> {
        let entry = self.entries.iter().max_by_key(|entry| entry.tokens)?;
        let size = self.scaled(entry.tokens);
        let what = match entry.message.role {
            Role::User | Role::System => "a message of yours".to_owned(),
            Role::Assistant => "an answer of the model".to_owned(),
            Role::Tool => match self.call_behind(&entry.message) {
                Some(call) => {
                    let arguments: String = call.arguments.chars().take(120).collect();
                    format!("the result of {} {arguments}", call.name)
                }
                None => "a tool result".to_owned(),
            },
        };
        Some(format!("{what}, about {size} tokens"))
    }

    /// The call whose result is the longest one in a message.
    fn call_behind(&self, results: &Message) -> Option<ToolCall> {
        let longest = results
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::ToolResult(result) => Some(result),
                _ => None,
            })
            .max_by_key(|result| {
                result
                    .content
                    .iter()
                    .map(|c| if let ToolContent::Text { text } = c { text.len() } else { 0 })
                    .sum::<usize>()
            })?;
        self.entries
            .iter()
            .flat_map(|e| e.message.tool_calls())
            .find(|call| call.id == longest.call_id)
            .cloned()
    }

    /// The messages for a request, shared with this history.
    pub fn messages(&self) -> Vec<Arc<Message>> {
        self.entries.iter().map(|entry| Arc::clone(&entry.message)).collect()
    }
}

fn cleared(message: &Message) -> Message {
    let mut message = message.clone();
    message.clear_results();
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-187
    #[test]
    fn the_count_of_the_provider_wins_over_the_guess() {
        let mut history = History::default();
        history.push(Message::user("hello there"), None);
        let guess = history.context_tokens(500);
        assert!((500..600).contains(&guess));
        history.push(Message::assistant("hi"), None);
        let usage = Usage { input: 100_000, cache_read: 90_000, output: 50, ..Usage::default() };
        history.counted(&usage, 500);
        assert_eq!(history.context_tokens(500), 100_050);
        history.push(Message::user("more"), None);
        assert!(history.context_tokens(500) > 100_050);
    }
}
