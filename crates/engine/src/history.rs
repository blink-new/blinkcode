//! The conversation as the next request will hold it.
//!
//! It is only ever added to. That keeps the start of every request the same byte for byte,
//! which is what makes a provider's cache work.

use std::{collections::HashSet, sync::Arc};

use blinkcode_protocol::{Message, Part, Role, ToolCall, ToolContent, ToolResult, Usage};

use crate::{
    arguments::{is_json_object, parse_arguments},
    tokens::message_tokens,
};

#[derive(Debug, Default)]
pub(crate) struct History {
    entries: Vec<Entry>,
    /// Every call id so far.
    pub used_ids: HashSet<String>,
    /// How full the context was after the answer at this place, as the provider counted it.
    counted: Option<(usize, u64)>,
    /// How far our guess was off at the last count.
    scale: Option<f64>,
}

#[derive(Debug)]
struct Entry {
    message: Arc<Message>,
    /// The model that wrote it. Its thinking means nothing to another one.
    model: Option<String>,
    tokens: u64,
    /// The number of its event. Messages of an earlier run have none.
    number: Option<u64>,
}

impl History {
    /// Adds a message in a form every provider accepts. The session file keeps the original.
    pub fn push(&mut self, mut message: Message, model: Option<&str>, number: Option<u64>) {
        for part in &mut message.parts {
            if let Part::ToolCall(call) = part {
                self.used_ids.insert(call.id.clone());
                make_sendable(call);
            }
        }
        message.parts.retain(|part| !matches!(part, Part::Text { text } if text.trim().is_empty()));
        if message.parts.is_empty() {
            return;
        }
        let tokens = message_tokens(&message);
        self.entries.push(Entry {
            message: Arc::new(message),
            model: model.map(str::to_owned),
            tokens,
            number,
        });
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
            .map(|entry| entry.tokens.saturating_sub(message_tokens(&cleared(&entry.message))))
            .sum();
        self.scaled(freed)
    }

    pub fn clear_before(&mut self, upto: usize) {
        for entry in self.entries[..upto].iter_mut().filter(|entry| entry.message.role == Role::Tool) {
            entry.message = Arc::new(cleared(&entry.message));
            entry.tokens = message_tokens(&entry.message);
        }
        self.counted = None;
    }

    /// The number of the event of the first message from `place` on.
    pub fn number_from(&self, place: usize) -> Option<u64> {
        self.entries.get(place..)?.iter().find_map(|entry| entry.number)
    }

    /// Puts one message in place of the first `upto`.
    pub fn replace_start(&mut self, upto: usize, start: Message) {
        let tokens = message_tokens(&start);
        let entry = Entry { message: Arc::new(start), model: None, tokens, number: None };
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

    /// The messages for a request to `model`. They are shared with this history; only one that
    /// has to look different to this model is copied.
    pub fn messages_for(&self, model: &str, accepts_images: bool) -> Vec<Arc<Message>> {
        let mut messages: Vec<Arc<Message>> = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let mut message = Arc::clone(&entry.message);
            let foreign = entry.model.as_deref().is_some_and(|author| author != model);
            if foreign && message.parts.iter().any(is_reasoning) {
                Arc::make_mut(&mut message).parts.retain(|part| !is_reasoning(part));
            }
            if !accepts_images && message.parts.iter().any(has_image) {
                Arc::make_mut(&mut message).parts.iter_mut().for_each(describe_images);
            }
            if message.parts.is_empty() {
                continue;
            }
            match messages.last_mut() {
                // Some chat templates refuse two messages of one person in a row.
                Some(last) if last.role == Role::User && message.role == Role::User => {
                    Arc::make_mut(last).parts.extend(message.parts.iter().cloned());
                }
                _ => messages.push(message),
            }
        }
        messages
    }
}

fn cleared(message: &Message) -> Message {
    let mut message = message.clone();
    message.clear_results();
    message
}

fn is_reasoning(part: &Part) -> bool {
    matches!(part, Part::Reasoning { .. })
}

fn has_image(part: &Part) -> bool {
    match part {
        Part::Image { .. } => true,
        Part::ToolResult(result) => result.content.iter().any(|c| matches!(c, ToolContent::Image { .. })),
        _ => false,
    }
}

/// Text that isn't JSON would make a provider refuse this and every later request.
fn make_sendable(call: &mut ToolCall) {
    if !is_json_object(&call.arguments) {
        call.arguments = parse_arguments(&call.arguments).map_or_else(|_| "{}".into(), |v| v.to_string());
    }
}

const NO_IMAGE: &str = "[A picture was here. This model can't see pictures.]";

fn describe_images(part: &mut Part) {
    match part {
        Part::Image { .. } => *part = Part::Text { text: NO_IMAGE.into() },
        Part::ToolResult(ToolResult { content, .. }) => {
            for item in content.iter_mut().filter(|item| matches!(item, ToolContent::Image { .. })) {
                *item = ToolContent::Text { text: NO_IMAGE.into() };
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(id: &str, arguments: &str) -> Part {
        Part::ToolCall(ToolCall { id: id.into(), name: "Read".into(), arguments: arguments.into() })
    }

    /// MODEL-104, MODEL-092
    #[test]
    fn what_is_sent_is_always_valid_json() {
        let mut history = History::default();
        let parts =
            vec![call("a", "{\"p\":1,}"), call("b", "{broken"), call("c", ""), call("d", "{\"p\": 1}")];
        history.push(Message { role: Role::Assistant, parts }, Some("m"), None);
        let sent: Vec<String> =
            history.messages_for("m", true)[0].tool_calls().map(|call| call.arguments.clone()).collect();
        assert_eq!(sent, ["{\"p\":1}", "{}", "{}", "{\"p\": 1}"]);
    }

    /// MODEL-133, MODEL-135, MODEL-158, MODEL-239
    #[test]
    fn empty_messages_are_left_out_and_neighbours_joined() {
        let mut history = History::default();
        history.push(Message::user("one"), None, None);
        history.push(Message::assistant(" \n"), Some("m"), None);
        let image = Part::Image { media_type: "image/png".into(), data: "AA".into() };
        let parts = vec![Part::Text { text: String::new() }, image.clone()];
        history.push(Message { role: Role::User, parts }, None, None);
        let messages = history.messages_for("m", true);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].parts, [Part::Text { text: "one".into() }, image]);
    }

    /// MODEL-146, MODEL-220, MODEL-222
    #[test]
    fn another_model_gets_neither_foreign_thinking_nor_pictures_it_cannot_see() {
        let mut history = History::default();
        let thinking = Part::Reasoning { text: "hm".into(), opaque: Some(json!("S")) };
        let parts = vec![thinking.clone(), Part::Text { text: "hi".into() }];
        history.push(Message { role: Role::Assistant, parts }, Some("claude"), None);
        let picture = ToolContent::Image { media_type: "image/png".into(), data: "AA".into() };
        let result = ToolResult { call_id: "c".into(), content: vec![picture], is_error: false };
        history.push(Message { role: Role::Tool, parts: vec![Part::ToolResult(result)] }, None, None);

        let other = history.messages_for("deepseek", false);
        assert_eq!(other[0].parts, [Part::Text { text: "hi".into() }]);
        assert!(
            matches!(&other[1].parts[0], Part::ToolResult(r) if r.content == [ToolContent::Text { text: NO_IMAGE.into() }])
        );
        let same = history.messages_for("claude", true);
        assert_eq!(same[0].parts[0], thinking);
        assert!(
            matches!(&same[1].parts[0], Part::ToolResult(r) if matches!(r.content[0], ToolContent::Image { .. }))
        );
    }

    /// MODEL-187
    #[test]
    fn the_count_of_the_provider_wins_over_the_guess() {
        let mut history = History::default();
        history.push(Message::user("hello there"), None, None);
        let guess = history.context_tokens(500);
        assert!((500..600).contains(&guess));
        history.push(Message::assistant("hi"), Some("m"), None);
        let usage = Usage { input: 100_000, cache_read: 90_000, output: 50, ..Usage::default() };
        history.counted(&usage, 500);
        assert_eq!(history.context_tokens(500), 100_050);
        history.push(Message::user("more"), None, None);
        assert!(history.context_tokens(500) > 100_050);
    }
}
