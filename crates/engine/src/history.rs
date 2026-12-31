//! The conversation as the next request will hold it.
//!
//! It is only ever added to. That keeps the start of every request the same byte for byte,
//! which is what makes a provider's cache work. The agent keeps it whole: every call has one
//! result, and nothing that was cut off is in it. What a provider's own form needs beyond
//! that is up to the model client.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use blinkcode_models::estimate::{estimate_message, estimate_part};
use blinkcode_protocol::{Message, Part, Role, ToolCall, ToolContent, Usage, report::ContextKind};

use crate::{
    SessionLog,
    compaction::Fit,
    fit::fit_message,
    record::{extras_in, summary_in},
};

#[derive(Debug, Default)]
pub(crate) struct History {
    entries: Vec<Entry>,
    /// How full the context was after the answer at this place, as the provider counted it.
    counted: Option<(usize, u64)>,
    /// How far our guess was off at the last count.
    scale: Option<f64>,
    /// Tokens that are there because of a skill or a server.
    extras: BTreeMap<(ContextKind, String), u64>,
}

#[derive(Debug)]
struct Entry {
    message: Arc<Message>,
    tokens: u64,
    /// The number of its event. Messages of an earlier run have none.
    number: Option<u64>,
}

/// Results that were taken out, and what stood there.
#[derive(Debug)]
pub(crate) struct Withheld {
    /// The number of the event of the message. One of an earlier program has none.
    pub number: Option<u64>,
    at: usize,
    was: Arc<Message>,
}

impl History {
    pub fn push(&mut self, message: Message, number: Option<u64>) {
        let tokens = estimate_message(&message);
        self.entries.push(Entry { message: Arc::new(message), tokens, number });
        self.count_extras(self.entries.len() - 1);
    }

    fn count_extras(&mut self, from: usize) {
        for at in from..self.entries.len() {
            let calls = at.checked_sub(1).map(|before| &*self.entries[before].message);
            for (kind, name, tokens) in extras_in(&self.entries[at].message, calls) {
                *self.extras.entry((kind, name)).or_default() += tokens;
            }
        }
    }

    pub fn extras(&self) -> &BTreeMap<(ContextKind, String), u64> {
        &self.extras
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
        // Our guess is high, but never this much: such a number counts something else.
        if usage.context() * 3 < guess {
            return;
        }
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
        self.is_only_the_person_upto(self.entries.len())
    }

    pub fn is_only_the_person_upto(&self, upto: usize) -> bool {
        self.entries[..upto].iter().all(|entry| entry.message.role == Role::User)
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
            .map(|entry| entry.tokens.saturating_sub(size_when_cleared(&entry.message)))
            .sum();
        self.scaled(freed)
    }

    pub fn clear_before(&mut self, upto: usize, log: &dyn SessionLog) {
        for at in 0..upto {
            if self.entries[at].message.role != Role::Tool {
                continue;
            }
            let calls = at.checked_sub(1).map(|before| Arc::clone(&self.entries[before].message));
            let entry = &mut self.entries[at];
            let mut keep = |text: &str| log.keep(text).map(|path| path.display().to_string());
            Arc::make_mut(&mut entry.message).clear_results(calls.as_deref(), &mut keep);
            entry.tokens = estimate_message(&entry.message);
        }
        self.counted = None;
        self.extras.clear();
        self.count_extras(0);
    }

    /// Takes out the pictures no provider has accepted yet. One that is refused would be refused
    /// with every request from now on. False when there are none.
    pub fn drop_new_pictures(&mut self) -> bool {
        const GONE: &str = "[A picture was here. The provider could not read it.]";
        let from = self.counted.map_or(0, |(from, _)| from);
        let mut found = false;
        for entry in &mut self.entries[from..] {
            if !has_picture(&entry.message) {
                continue;
            }
            found = true;
            for part in &mut Arc::make_mut(&mut entry.message).parts {
                match part {
                    Part::Image { .. } => *part = Part::Text { text: GONE.into() },
                    Part::ToolResult(result) => {
                        for content in &mut result.content {
                            if matches!(content, ToolContent::Image { .. }) {
                                *content = ToolContent::Text { text: GONE.into() };
                            }
                        }
                    }
                    _ => {}
                }
            }
            entry.tokens = estimate_message(&entry.message);
        }
        found
    }

    /// Takes the oldest pictures out when there are more than a provider reads, and then half of
    /// them, so that the start of the conversation doesn't change with every new one. Gives how
    /// many went.
    pub fn limit_pictures(&mut self, most: usize, bytes: usize) -> usize {
        let sizes: Vec<usize> = self.entries.iter().flat_map(|entry| pictures(&entry.message)).collect();
        if sizes.len() <= most && sizes.iter().sum::<usize>() <= bytes {
            return 0;
        }
        let (mut kept, mut size) = (0, 0);
        for next in sizes.iter().rev() {
            size += next;
            // The newest stays in any case. Whoever sent it wants an answer to it.
            if kept > 0 && (kept >= most / 2 || size > bytes / 2) {
                break;
            }
            kept += 1;
        }
        let mut left = sizes.len() - kept;
        let gone = left;
        const OLD: &str =
            "[An older picture was here. It was left out to make room. Read its file again if you need it.]";
        for entry in &mut self.entries {
            if left == 0 {
                break;
            }
            if !has_picture(&entry.message) {
                continue;
            }
            let instead = |left: &mut usize| left.checked_sub(1).map(|rest| *left = rest).is_some();
            for part in &mut Arc::make_mut(&mut entry.message).parts {
                match part {
                    Part::Image { .. } if instead(&mut left) => *part = Part::Text { text: OLD.into() },
                    Part::ToolResult(result) => {
                        for content in &mut result.content {
                            if matches!(content, ToolContent::Image { .. }) && instead(&mut left) {
                                *content = ToolContent::Text { text: OLD.into() };
                            }
                        }
                    }
                    _ => {}
                }
            }
            entry.tokens = estimate_message(&entry.message);
        }
        if gone > 0 {
            self.counted = None;
        }
        gone
    }

    /// Whether a line stands in what a tool gave back.
    pub fn is_in_results(&self, line: &str) -> bool {
        let results = self.entries.iter().rev().flat_map(|entry| &entry.message.parts);
        let mut texts = results.filter_map(|part| {
            if let Part::ToolResult(result) = part { Some(&result.content) } else { None }
        });
        texts.any(|contents| {
            contents
                .iter()
                .any(|content| matches!(content, ToolContent::Text { text } if text.contains(line)))
        })
    }

    /// Takes out the results of the last calls, which no provider has accepted yet. `None` when
    /// the last message is no result.
    pub fn withhold_last(&mut self) -> Option<Withheld> {
        let at = self.entries.iter().rposition(|entry| entry.message.role != Role::User)?;
        let entry = self.entries.get_mut(at).filter(|entry| entry.message.role == Role::Tool)?;
        let was = Arc::clone(&entry.message);
        Arc::make_mut(&mut entry.message).withhold();
        entry.tokens = estimate_message(&entry.message);
        Some(Withheld { number: entry.number, at, was })
    }

    /// They were not what the provider refused.
    pub fn give_back(&mut self, withheld: Withheld) {
        if let Some(entry) = self.entries.get_mut(withheld.at) {
            entry.tokens = estimate_message(&withheld.was);
            entry.message = withheld.was;
        }
    }

    /// The names of the tools whose results these are, each once.
    pub fn tools_of(&self, withheld: &Withheld) -> Vec<String> {
        // The calls stand in the message before.
        let calls = withheld.at.checked_sub(1).and_then(|before| self.entries.get(before));
        let names: BTreeSet<&str> = calls
            .iter()
            .flat_map(|entry| entry.message.tool_calls())
            .map(|call| call.name.as_str())
            .collect();
        names.into_iter().map(str::to_owned).collect()
    }

    /// The number of the event of the first message from `place` on.
    pub fn number_from(&self, place: usize) -> Option<u64> {
        self.entries.get(place..)?.iter().find_map(|entry| entry.number)
    }

    /// Where the part begins that the model has not answered yet. Results stay with their calls.
    pub fn unread_from(&self) -> usize {
        let last = self.entries.iter().rposition(|entry| entry.message.role == Role::Assistant);
        let Some(last) = last else { return 0 };
        let has_results = self.entries.get(last + 1).is_some_and(|entry| entry.message.role == Role::Tool);
        if has_results { last } else { last + 1 }
    }

    /// Tokens of the provider as we would guess them.
    pub fn in_our_count(&self, tokens: u64) -> u64 {
        (tokens as f64 / self.scale.unwrap_or(1.0)) as u64
    }

    /// The size of the messages from `place` on.
    pub fn tokens_from(&self, place: usize) -> u64 {
        self.scaled(self.guess(place))
    }

    /// Makes what the model has not read yet fit into `room` tokens. Says how many texts lost
    /// something.
    pub fn fit_unread(&mut self, room: u64, opening: Option<&str>, log: &dyn SessionLog) -> usize {
        let from = self.unread_from();
        // The room is in the tokens of the provider, and our guess can be off.
        let mut left = self.in_our_count(room);
        let mut lost = 0;
        for at in (from..self.entries.len()).rev() {
            if self.entries[at].tokens > left {
                let message = Arc::make_mut(&mut self.entries[at].message);
                // The instructions in front of the first prompt have a limit of their own.
                let is_ours =
                    |part: &&Part| matches!(part, Part::Text { text } if Some(text.as_str()) == opening);
                let ours = message.parts.first().filter(is_ours).map_or(0, estimate_part);
                let room = left.saturating_sub(ours);
                let fit = Fit { whole: room, shortened: room };
                lost += fit_message(message, usize::from(ours > 0), fit, log);
                self.entries[at].tokens = estimate_message(&self.entries[at].message);
                // What the provider counted ends before it, so the count still holds.
                self.counted = self.counted.filter(|(counted, _)| *counted <= at);
            }
            left = left.saturating_sub(self.entries[at].tokens);
        }
        lost
    }

    /// What the last summary said, when the conversation begins with one.
    pub fn earlier_summary(&self) -> Option<String> {
        let first = self.entries.first()?;
        first.message.parts.iter().find_map(|part| match part {
            Part::Text { text } => summary_in(text).map(str::to_owned),
            _ => None,
        })
    }

    /// Puts one message in place of the first `upto`.
    pub fn replace_start(&mut self, upto: usize, start: Message) {
        let tokens = estimate_message(&start);
        let entry = Entry { message: Arc::new(start), tokens, number: None };
        self.entries.splice(..upto, [entry]);
        self.counted = None;
        self.extras.clear();
        self.count_extras(0);
    }

    /// What takes the most room, for the person.
    pub fn largest(&self) -> Option<String> {
        let (at, entry) = self.entries.iter().enumerate().max_by_key(|(_, entry)| entry.tokens)?;
        let size = self.scaled(entry.tokens);
        let what = match entry.message.role {
            Role::User | Role::System => "a message of yours".to_owned(),
            Role::Assistant => "an answer of the model".to_owned(),
            Role::Tool => match self.call_behind(at) {
                Some(call) => {
                    let arguments: String = call.arguments.chars().take(120).collect();
                    format!("the result of {} {arguments}", call.name)
                }
                None => "a tool result".to_owned(),
            },
        };
        Some(format!("{what}, about {size} tokens"))
    }

    /// The call whose result is the longest one in the message at this place.
    fn call_behind(&self, at: usize) -> Option<&ToolCall> {
        let longest = self.entries[at]
            .message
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
        // The calls stand in the message before. An id is unique only within one answer.
        let calls = &self.entries.get(at.checked_sub(1)?)?.message;
        calls.tool_calls().find(|call| call.id == longest.call_id)
    }

    /// The messages for a request, shared with this history.
    pub fn messages(&self) -> Vec<Arc<Message>> {
        self.entries.iter().map(|entry| Arc::clone(&entry.message)).collect()
    }
}

/// The sizes of the pictures in a message, as they are sent.
fn pictures(message: &Message) -> Vec<usize> {
    let mut sizes = Vec::new();
    for part in &message.parts {
        match part {
            Part::Image { data, .. } => sizes.push(data.len()),
            Part::ToolResult(result) => sizes.extend(result.content.iter().filter_map(|content| {
                if let ToolContent::Image { data, .. } = content { Some(data.len()) } else { None }
            })),
            _ => {}
        }
    }
    sizes
}

fn has_picture(message: &Message) -> bool {
    message.parts.iter().any(|part| match part {
        Part::Image { .. } => true,
        Part::ToolResult(result) => {
            result.content.iter().any(|content| matches!(content, ToolContent::Image { .. }))
        }
        _ => false,
    })
}

/// The size of a message once its results are cleared. The name of a file takes some room.
fn size_when_cleared(message: &Message) -> u64 {
    let mut message = message.clone();
    message.clear_results(None, &mut |_| Some("x/".repeat(60)));
    estimate_message(&message)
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

    #[test]
    fn the_largest_result_belongs_to_the_call_right_before_it() {
        let mut history = History::default();
        for (command, room) in [("ls", 10), ("cat big", 10_000)] {
            let arguments = format!("{{\"command\":\"{command}\"}}");
            // Some models count their calls from the start again.
            let call = ToolCall { id: "0".into(), name: "Bash".into(), arguments };
            history.push(Message { role: Role::Assistant, parts: vec![Part::ToolCall(call)] }, None);
            let result = blinkcode_protocol::ToolResult::ok("0", "x".repeat(room));
            history.push(Message { role: Role::Tool, parts: vec![Part::ToolResult(result)] }, None);
        }
        assert!(history.largest().is_some_and(|what| what.contains("cat big")));
    }
}
