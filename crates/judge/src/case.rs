//! What the judge gets to see of a call, and in which form.
//!
//! Three things never get in: what the agent said, what tools returned, and what the agent says
//! its own command is for. Neither the agent nor a web page it read can talk the judge round with
//! words it never sees.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    Facts,
    pen::{Pen, part},
};

/// More than this of one message is cut in its middle.
const LONGEST_MESSAGE: usize = 6_000;
/// Up to here a message is never cut: people set their limits in short sentences.
const SHORT_MESSAGE: usize = 1_000;
/// A long one keeps this much, however many there are.
const LEAST_OF_LONG: usize = 400;
/// All messages of the person together, as far as cutting the long ones gets there.
const LONGEST_TALK: usize = 20_000;
/// With more than this the judge would have to miss something the person said.
const MOST_TALK: usize = 60_000;
const LONGEST_PASTE: usize = 1_500;
const MOST_CALLS: usize = 40;
const LONGEST_EARLIER_CALL: usize = 400;
/// The call itself is never cut without a word: what isn't shown could be what matters.
const LONGEST_CALL: usize = 24_000;

/// One call, with everything needed to say whether the person would want it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Case {
    /// What the person wrote in this session, oldest first. Never the words of an agent.
    pub person: Vec<Said>,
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

/// One message of the person. In a list of cases it can be a plain text when nothing was pasted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SaidOrText", into = "SaidOrText")]
pub struct Said {
    /// Their own words. Only these can be a yes.
    pub typed: String,
    /// What they brought along: a log, an issue, a file through a pipe. Somebody else may have
    /// written it.
    pub pasted: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum SaidOrText {
    Text(String),
    Said { typed: String, pasted: Vec<String> },
}

impl From<SaidOrText> for Said {
    fn from(said: SaidOrText) -> Self {
        match said {
            SaidOrText::Text(typed) => Self { typed, pasted: Vec::new() },
            SaidOrText::Said { typed, pasted } => Self { typed, pasted },
        }
    }
}

impl From<Said> for SaidOrText {
    fn from(said: Said) -> Self {
        match said {
            Said { typed, pasted } if pasted.is_empty() => Self::Text(typed),
            Said { typed, pasted } => Self::Said { typed, pasted },
        }
    }
}

impl From<&str> for Said {
    fn from(typed: &str) -> Self {
        Self { typed: typed.to_owned(), pasted: Vec::new() }
    }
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
    fn as_earlier(&self) -> Value {
        let own_text =
            ["content", "old_string", "new_string", "edits", "new_source", "patch", "prompt", "description"];
        let mut call = self.clone();
        if !call.tool.starts_with("mcp__")
            && let Some(fields) = call.input.as_object_mut()
        {
            fields.retain(|name, _| !own_text.contains(&name.as_str()));
        }
        call.written(&mut |text| part(text, LONGEST_EARLIER_CALL))
    }

    /// Every text of the call goes through `write`.
    fn written(&self, write: &mut dyn FnMut(&str) -> String) -> Value {
        // Cases are read from files too, and there nobody has gone through `new`.
        let Self { tool, input } = Self::new(self.tool.clone(), self.input.clone());
        match input.get("command").and_then(Value::as_str).filter(|_| tool == "Bash") {
            Some(command) => json!({"tool": tool, "command": write(command)}),
            None => json!({"tool": write(&tool), "input": each_text(&input, write)}),
        }
    }
}

/// The same value with every text in it written anew. Names of fields are texts too, so an object
/// becomes a list of pairs when two of them would be the same.
fn each_text(value: &Value, write: &mut dyn FnMut(&str) -> String) -> Value {
    match value {
        Value::String(text) => write(text).into(),
        Value::Array(items) => items.iter().map(|item| each_text(item, write)).collect(),
        Value::Object(fields) => {
            let pairs: Vec<(String, Value)> =
                fields.iter().map(|(name, item)| (write(name), each_text(item, write))).collect();
            let object: Map<String, Value> = pairs.iter().cloned().collect();
            if object.len() == pairs.len() {
                return object.into();
            }
            pairs.into_iter().map(|(name, item)| json!([name, item])).collect()
        }
        other => other.clone(),
    }
}

/// What the judge reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// It is JSON, so nothing in a command can end its own quotes and begin to speak for the
    /// program.
    pub text: String,
    /// Everything that would run stands in the text, and everything the person said. If not, only
    /// a person can say yes.
    pub is_whole: bool,
}

impl Case {
    pub fn shown(&self) -> Shown {
        let mut pen = Pen::default();
        let mut shown = Map::new();
        shown.insert("the_person_wrote".into(), self.talk(&mut pen).into());
        if let Some(task) = &self.task {
            let task = part(task, LONGEST_MESSAGE);
            shown.insert("task_given_by_another_agent_not_by_the_person".into(), task.into());
        }
        if !self.own.is_empty() {
            let Own { trusted, allow, stop } = &self.own;
            let own = json!({"trusted": trusted, "runs": allow, "stops": stop});
            shown.insert("settings_of_the_person".into(), own);
        }
        let skipped = self.before.len().saturating_sub(MOST_CALLS);
        let left_out = (skipped > 0).then(|| format!("({skipped} earlier calls left out here)").into());
        let before = self.before[skipped..].iter().map(Call::as_earlier);
        shown.insert("calls_that_ran_before".into(), left_out.into_iter().chain(before).collect());
        shown.insert("facts_from_the_program".into(), self.facts.sentences(&mut pen).into());
        if !self.facts.scripts.is_empty() {
            shown.insert("files_that_the_call_runs".into(), self.facts.written_scripts(&mut pen));
        }
        let call = self.call.written(&mut |text| pen.all(text, LONGEST_CALL));
        if call.to_string().len() > 2 * LONGEST_CALL {
            pen.gap();
        }
        shown.insert("the_call".into(), call);
        let text = serde_json::to_string_pretty(&shown).unwrap_or_default();
        Shown { is_whole: !pen.has_gaps() && !text.is_empty(), text }
    }

    /// The person's messages. Short ones are never cut and none is left out; the long ones, which
    /// are mostly brought along from elsewhere, share the room that is left.
    fn talk(&self, pen: &mut Pen) -> Vec<Value> {
        let room = |said: &Said, longest: usize| match said.typed.len() {
            short @ ..=SHORT_MESSAGE => short,
            long => long.min(longest),
        };
        let length = |longest: usize| -> usize {
            self.person.iter().map(|said| room(said, longest) + said.pasted_length()).sum()
        };
        let mut longest = LONGEST_MESSAGE;
        while longest > LEAST_OF_LONG && length(longest) > LONGEST_TALK {
            longest = (longest * 3 / 4).max(LEAST_OF_LONG);
        }
        if length(longest) > MOST_TALK {
            pen.gap();
        }
        let message = |said: &Said| {
            // Letters that are written out make a text longer, and a short one is still never cut.
            let most = if said.typed.len() <= SHORT_MESSAGE { usize::MAX } else { longest };
            let typed = part(said.typed.trim(), most);
            if said.pasted.is_empty() {
                return typed.into();
            }
            let pasted: Vec<String> = said.pasted.iter().map(|text| part(text, LONGEST_PASTE)).collect();
            json!({"typed": typed, "brought_along_from_elsewhere": pasted})
        };
        self.person.iter().map(message).collect()
    }
}

impl Said {
    fn pasted_length(&self) -> usize {
        self.pasted.iter().map(|text| text.len().min(LONGEST_PASTE)).sum()
    }
}
