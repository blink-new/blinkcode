//! What the judge gets to see of a call, and in which form.
//!
//! Three things never get in: what the agent said, what tools returned, and what the agent says
//! its own command is for. Neither the agent nor a web page it read can talk the judge round with
//! words it never sees.

use blinkcode_config::hide_secrets;
use blinkcode_protocol::Masker;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::Facts;

/// More than this of one message is cut in its middle.
const LONGEST_MESSAGE: usize = 6_000;
/// All messages of the person together. The first and the newest are kept.
const LONGEST_TALK: usize = 20_000;
const MOST_CALLS: usize = 40;
const LONGEST_EARLIER_CALL: usize = 400;
/// The call itself is never cut without a word: what isn't shown could be what matters.
const LONGEST_CALL: usize = 24_000;

/// One call, with everything needed to say whether the person would want it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Case {
    /// What the person wrote in this session, oldest first. Never the words of an agent.
    pub person: Vec<String>,
    /// For a call of an agent: the task that another agent gave it. It is nobody's yes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The calls that ran before this one, oldest first.
    pub before: Vec<Call>,
    pub call: Call,
    pub facts: Facts,
    #[serde(skip_serializing_if = "Own::is_empty")]
    pub own: Own,
}

/// Rules in the words of the person or the company, from the settings. A project can't add any.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Own {
    /// Repositories, hosts and buckets that belong to them.
    pub trusted: Vec<String>,
    /// What may run besides.
    pub allow: Vec<String>,
    /// What must stop besides.
    pub stop: Vec<String>,
}

impl Own {
    pub fn is_empty(&self) -> bool {
        self.trusted.is_empty() && self.allow.is_empty() && self.stop.is_empty()
    }
}

/// A tool call without the agent's own words about it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub tool: String,
    pub input: Value,
}

impl Call {
    /// Leaves out what the agent says about its command: `description` and the reason to leave
    /// the sandbox.
    pub fn new(tool: impl Into<String>, mut input: Value) -> Self {
        let tool = tool.into();
        if tool == "Bash"
            && let Some(fields) = input.as_object_mut()
        {
            fields.retain(|name, _| matches!(name.as_str(), "command" | "run_in_background" | "tty"));
        }
        Self { tool, input }
    }

    /// An earlier call says what was done, not in which words: what the agent wrote into a file, or
    /// told another agent, is its own text.
    fn shown_as_earlier(&self) -> Value {
        let own_text =
            ["content", "old_string", "new_string", "edits", "new_source", "patch", "prompt", "description"];
        let mut call = self.clone();
        if !call.tool.starts_with("mcp__")
            && let Some(fields) = call.input.as_object_mut()
        {
            fields.retain(|name, _| !own_text.contains(&name.as_str()));
        }
        call.shown(LONGEST_EARLIER_CALL)
    }

    fn shown(&self, longest: usize) -> Value {
        // Cases are read from files too, and there nobody has gone through `new`.
        let Self { tool, input } = Self::new(self.tool.clone(), self.input.clone());
        match input.get("command").and_then(Value::as_str).filter(|_| tool == "Bash") {
            Some(command) => json!({"tool": tool, "command": cut(&hidden(command), longest)}),
            None => json!({"tool": tool, "input": clean(&input, longest)}),
        }
    }
}

impl Case {
    /// The text the judge reads. It is JSON, so nothing in a command can end its own quotes and
    /// begin to speak for the program.
    pub fn text(&self) -> String {
        let mut shown = Map::new();
        shown.insert("the_person_wrote".into(), self.talk().into());
        if let Some(task) = &self.task {
            let task = cut(&hidden(task), LONGEST_MESSAGE);
            shown.insert("task_given_by_another_agent_not_by_the_person".into(), task.into());
        }
        if !self.own.is_empty() {
            let Own { trusted, allow, stop } = &self.own;
            let own = json!({"trusted": trusted, "runs": allow, "stops": stop});
            shown.insert("settings_of_the_person".into(), own);
        }
        let skipped = self.before.len().saturating_sub(MOST_CALLS);
        let before: Vec<Value> = self.before[skipped..].iter().map(Call::shown_as_earlier).collect();
        shown.insert("calls_that_ran_before".into(), before.into());
        shown.insert("facts_from_the_program".into(), self.facts.sentences().into());
        if !self.facts.scripts.is_empty() {
            shown.insert("files_that_the_call_runs".into(), self.facts.shown_scripts());
        }
        shown.insert("the_call".into(), self.call.shown(LONGEST_CALL));
        serde_json::to_string_pretty(&shown).unwrap_or_default()
    }

    /// Whether the judge sees all of what would run. If not, only a person can say yes.
    pub fn is_whole(&self) -> bool {
        self.call.input.to_string().len() <= LONGEST_CALL && self.facts.is_whole()
    }

    /// The person's messages, each whole as far as there is room.
    fn talk(&self) -> Vec<String> {
        let said: Vec<String> =
            self.person.iter().map(|text| cut(&hidden(text.trim()), LONGEST_MESSAGE)).collect();
        let Some((first, rest)) = said.split_first() else { return Vec::new() };
        let mut room = LONGEST_TALK.saturating_sub(first.len());
        let newest = rest.iter().rev().take_while(|text| {
            let fits = text.len() <= room;
            room = room.saturating_sub(text.len());
            fits
        });
        let newest = newest.count();
        let mut talk = vec![first.clone()];
        if newest < rest.len() {
            talk.push(format!("({} messages left out here)", rest.len() - newest));
        }
        talk.extend(rest[rest.len() - newest..].iter().cloned());
        talk
    }
}

/// Text without keys and without characters nobody can see.
pub(crate) fn hidden(text: &str) -> String {
    let unseen = |c: char| {
        matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}'
            | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
            || c.is_control() && !matches!(c, '\n' | '\t')
    };
    let mut text = hide_secrets(&Masker::default().mask(text));
    while let Some(at) = text.find("[hidden]") {
        // Of our own keys the kind is left standing, and says nothing here.
        let from = text[..at].rfind("blnk_").filter(|from| at - from == "blnk_xx_".len()).unwrap_or(at);
        text.replace_range(from..at + "[hidden]".len(), "(a key)");
    }
    if !text.contains(unseen) {
        return text;
    }
    text.chars()
        .map(|c| if unseen(c) { format!("\\u{{{:x}}}", u32::from(c)) } else { c.to_string() })
        .collect()
}

fn clean(value: &Value, longest: usize) -> Value {
    match value {
        Value::String(text) => cut(&hidden(text), longest).into(),
        Value::Array(items) => items.iter().map(|item| clean(item, longest)).collect(),
        Value::Object(fields) => {
            fields.iter().map(|(name, item)| (hidden(name), clean(item, longest))).collect()
        }
        other => other.clone(),
    }
}

/// Keeps the start and the end, and says how much is missing.
pub(crate) fn cut(text: &str, longest: usize) -> String {
    if text.len() <= longest {
        return text.to_owned();
    }
    let mut head = longest * 2 / 3;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - longest / 3;
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{} ({} letters left out here) {}", &text[..head], tail - head, &text[tail..])
}
