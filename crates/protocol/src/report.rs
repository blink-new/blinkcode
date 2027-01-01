//! What the program tells the person before and after work: an offer to go on with a job that
//! another agent left, what an undo would do, and what a finished turn can prove.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Cost, EventBody, Usage};

/// An unfinished session of another agent, found in this folder. Made on this machine from
/// that agent's own file: nothing was sent anywhere to make it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Takeover {
    /// Names the offer in `Command::TakeOver`.
    pub id: String,
    /// `Claude Code`, `Codex`, `OpenCode`.
    pub agent: String,
    /// Milliseconds since 1970.
    pub stopped_at: u64,
    /// Such as `usage limit`. Only when the file says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_because: Option<String>,
    /// The other program still has the session open, so two agents could edit the same files.
    /// Absent when there is no telling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still_open: Option<bool>,
    /// The person's own words.
    pub task: String,
    /// Steps of its to-do list: done, all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<(u32, u32)>,
    pub files_changed: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_failure: Option<String>,
    /// Who would go on, where the conversation would be sent, and what reading it costs.
    pub model: String,
    pub host: String,
    pub tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<Cost>,
}

/// The first request of a takeover, word for word as it would be sent. Keys are taken out of
/// it, there as here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakeoverText {
    pub id: String,
    pub host: String,
    pub model: String,
    pub tokens: u64,
    pub text: String,
}

/// What `Command::Rewind` would do. Nothing has changed yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RewindPlan {
    pub to_event: u64,
    /// The beginning of the prompt it goes back to.
    pub prompt: String,
    /// Prompts that go, with their answers, when the conversation goes back too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompts: Option<u64>,
    /// Files that go back, in the order to show them. May be cut short; `file_count` is not.
    pub files: Vec<FileRewind>,
    pub file_count: u64,
    /// How many of them are ignored files, which stand last in `files`.
    #[serde(default, skip_serializing_if = "is_none")]
    pub ignored: u64,
    /// Files somebody else changed since. They stay as they are unless named in `overwrite`.
    pub conflicts: Vec<String>,
    /// Those of `conflicts` that changed while a command ran. Nothing shows that the command
    /// did it, so it may be the person's own work.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maybe_yours: Vec<String>,
    /// What can't come back, and why.
    pub uncovered: Vec<Uncovered>,
    /// What else undo doesn't cover, in a sentence each. No file is known to be lost.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// There is no other prompt to go back to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_only: bool,
    /// It redoes a step back, and this came after that step and would go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_work: Option<NewWork>,
}

/// What was done after a step back. Nobody asked a redo to take it away.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NewWork {
    /// Prompts that go, with their answers.
    pub prompts: u64,
    /// Commands the person ran.
    pub commands: u64,
    /// What happens to the files that changed since, as in a plan. Ignored ones are left out.
    pub files: Vec<FileRewind>,
    /// Of all of them, also when `files` is cut short.
    pub file_count: u64,
}

impl NewWork {
    /// `2 files, 1 prompt and 1 command`, or `A file you changed by hand` when nothing else is new.
    pub fn in_words(&self) -> String {
        let count = |number: u64, what: &str| match number {
            0 => None,
            1 => Some(format!("1 {what}")),
            _ => Some(format!("{number} {what}s")),
        };
        let parts =
            [count(self.file_count, "file"), count(self.prompts, "prompt"), count(self.commands, "command")];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        match parts.split_last() {
            None => "A file you changed by hand".into(),
            Some((last, [])) => last.clone(),
            Some((last, others)) => format!("{} and {last}", others.join(", ")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRewind {
    pub path: String,
    pub action: RewindAction,
    /// Lines the file gains and loses by going back. Absent for a file that isn't text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<(u64, u64)>,
    /// Git could not have brought it back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_in_git: bool,
    /// An ignore file names it, or it lies in a folder that programs fill by themselves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_ignored: bool,
}

pub(crate) fn is_none(count: &u64) -> bool {
    *count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindAction {
    /// It was deleted and comes back.
    Restore,
    /// It gets its earlier content.
    Revert,
    /// It was made since, and goes away.
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uncovered {
    pub path: String,
    /// Such as `ignored folder`.
    pub reason: String,
}

/// What fills the context window. The parts add up to `used`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextReport {
    pub model: String,
    /// How much this model can read, in tokens.
    pub window: u64,
    /// The older part is summarised at this size. Absent when that is switched off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_at: Option<u64>,
    pub used: u64,
    /// No provider has counted this conversation yet, so all numbers are our own estimate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_estimate: bool,
    /// The largest first.
    pub parts: Vec<ContextPart>,
    /// MCP servers that are still starting. Nobody knows yet what they add.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub starting: Vec<String>,
    /// What would make room, the most useful first. Empty when nothing stands out.
    pub advice: Vec<String>,
}

impl ContextReport {
    /// Servers that are starting and have no number yet. One that has just got its tools can stand among both.
    pub fn uncounted(&self) -> impl Iterator<Item = &String> {
        let is_counted =
            |name: &str| self.parts.iter().any(|part| part.kind == ContextKind::Server && part.name == name);
        self.starting.iter().filter(move |name| !is_counted(name))
    }

    /// What stands out, the most useful first. Mostly that is nothing.
    pub fn hints(&self) -> Vec<ContextHint<'_>> {
        let room = self.room_of_a_summary();
        let summary = (room > 0 && room >= self.window / 10).then_some(ContextHint::Summary(room));
        summary.into_iter().chain(self.parts.iter().filter_map(|part| self.hint(part))).collect()
    }

    fn hint<'a>(&self, part: &'a ContextPart) -> Option<ContextHint<'a>> {
        let is_large = |percent: u64| part.tokens >= self.window * percent / 100;
        match part.kind {
            ContextKind::Server if part.is_unused && is_large(1) => Some(ContextHint::Unused(part)),
            ContextKind::Result if part.count > 1 && part.name.starts_with("Read ") && is_large(1) => {
                Some(ContextHint::Again(part))
            }
            ContextKind::Instructions if is_large(3) || part.tokens >= LONG_INSTRUCTIONS => {
                Some(ContextHint::Long(part))
            }
            _ => None,
        }
    }

    /// What a summary takes the place of. The person's own words and the skills in use stay, and the summary itself
    /// takes a little of it.
    fn room_of_a_summary(&self) -> u64 {
        let goes = |part: &&ContextPart| {
            matches!(
                part.kind,
                ContextKind::Result
                    | ContextKind::Answers
                    | ContextKind::Thinking
                    | ContextKind::Attachment
                    | ContextKind::Pictures
            )
        };
        self.parts.iter().filter(goes).map(|part| part.tokens).sum::<u64>() * 9 / 10
    }
}

/// From here on instructions are long in every window.
const LONG_INSTRUCTIONS: u64 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextPart {
    pub kind: ContextKind,
    /// A file, a tool with what it was asked for, a server. Empty for what there is only one of.
    pub name: String,
    pub tokens: u64,
    /// The tools of a server, the names of skills, the pictures, or how often the same call was made. Absent when there is one, or when
    /// nobody counted.
    #[serde(default, skip_serializing_if = "is_one")]
    pub count: u32,
    /// A server whose tools weren't called since the conversation began.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_unused: bool,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde asks for it")]
fn is_one(count: &u32) -> bool {
    *count <= 1
}

/// Something about the window that a person can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextHint<'a> {
    /// A summary now makes so much room.
    Summary(u64),
    /// A server that takes much and wasn't used.
    Unused(&'a ContextPart),
    /// A file that stands there more than once.
    Again(&'a ContextPart),
    /// Instructions that are long, and go with every request.
    Long(&'a ContextPart),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextKind {
    /// Our own instructions.
    Program,
    /// The description of one of our tools.
    Tool,
    /// The descriptions of all tools of an MCP server.
    Server,
    /// An instruction file such as `AGENTS.md`.
    Instructions,
    Skill,
    /// The names of all skills, with what each is for.
    Skills,
    /// Notes from earlier sessions.
    Notes,
    /// Facts about the place, lists of agents and tools, and notices.
    Facts,
    Attachment,
    /// What the person wrote.
    Prompts,
    Answers,
    Thinking,
    /// A tool call and its result.
    Result,
    Pictures,
    /// The record of an earlier part of the conversation.
    Summary,
}

impl ContextKind {
    /// What a person reads. A name can follow it.
    pub fn words(self) -> &'static str {
        match self {
            Self::Program => "our instructions",
            Self::Tool => "tool",
            Self::Server => "tools of the MCP server",
            Self::Instructions => "instructions",
            Self::Skill => "skill",
            Self::Skills => "names of your skills",
            Self::Notes => "notes from earlier sessions",
            Self::Facts => "facts, lists and notices",
            Self::Attachment => "attached",
            Self::Prompts => "your words",
            Self::Answers => "answers",
            Self::Thinking => "thinking",
            Self::Result => "result of",
            Self::Pictures => "pictures",
            Self::Summary => "summary of earlier work",
        }
    }
}

/// Where the tokens and the money of a session went. Made from its events, so the numbers are the
/// same on the screen, in a script and after a restart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageReport {
    pub usage: Usage,
    pub usd: f64,
    /// Some calls had no price, so the real sum is higher.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
    /// By who made the calls and with which model. They add up to the total.
    pub parts: Vec<UsagePart>,
    /// By skill and server: what each added to the requests. The rest was the work itself.
    pub carried: Vec<CarriedPart>,
    /// The tasks of the agents that were started.
    #[serde(skip)]
    tasks: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsagePart {
    /// `None` is the main agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// What the agent was started for. Empty for the main one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task: String,
    pub model: String,
    pub calls: u64,
    pub usage: Usage,
    pub usd: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarriedPart {
    /// `Server` or `Skill`.
    pub kind: ContextKind,
    pub name: String,
    /// Of all requests together.
    pub tokens: u64,
    /// Its share of the price of reading. Zero when the price is not known.
    pub usd: f64,
}

impl UsageReport {
    pub fn take(&mut self, agent: Option<&str>, body: &EventBody) {
        match body {
            EventBody::AgentStarted { id, task, .. } => {
                self.tasks.entry(id.clone()).or_insert_with(|| task.clone());
            }
            EventBody::UsageUpdated { model, usage, cost, .. } => {
                let usd = cost.map_or(0.0, |cost| cost.usd);
                self.usage += *usage;
                self.usd += usd;
                self.incomplete |= cost.is_none();
                let known =
                    self.parts.iter().position(|part| part.agent.as_deref() == agent && part.model == *model);
                let at = known.unwrap_or_else(|| {
                    self.parts.push(UsagePart {
                        agent: agent.map(str::to_owned),
                        task: agent.and_then(|id| self.tasks.get(id)).cloned().unwrap_or_default(),
                        model: model.clone(),
                        calls: 0,
                        usage: Usage::default(),
                        usd: 0.0,
                    });
                    self.parts.len() - 1
                });
                let part = &mut self.parts[at];
                part.calls += 1;
                part.usage += *usage;
                part.usd += usd;
            }
            EventBody::Carried { parts } => {
                for new in parts {
                    let same = |part: &&mut CarriedPart| part.kind == new.kind && part.name == new.name;
                    match self.carried.iter_mut().find(same) {
                        Some(part) => {
                            part.tokens += new.tokens;
                            part.usd += new.usd;
                        }
                        None => self.carried.push(new.clone()),
                    }
                }
            }
            _ => {}
        }
    }
}

/// How a finished turn ends: what was proved, what wasn't, and what it cost.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    /// Commands that checked the work as it is now. One that ran before the last change
    /// proves nothing about it and doesn't belong here.
    pub checks: Vec<Check>,
    /// What the answer claims, or the task asks for, that no command proved.
    pub unproved: Vec<String>,
    /// What was checked, but by a command that hides how that ended. In words for the person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    /// Why a review that was begun came to no end. Without one the receipt says nothing about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_reviewed: Option<String>,
    pub files: FileCount,
    /// All calls of the turn, subagents and reviewer included.
    pub usage: Usage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<Cost>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub command: String,
    pub exit_code: i32,
    /// Such as `12 passed`, read from its output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

/// What the fresh reviewer said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    /// False when something it found is still open.
    pub passed: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileCount {
    pub changed: u64,
    pub created: u64,
    pub deleted: u64,
    pub lines_added: u64,
    pub lines_removed: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(kind: ContextKind, name: &str, tokens: u64) -> ContextPart {
        ContextPart { kind, name: name.into(), tokens, count: 1, is_unused: false }
    }

    fn report(window: u64, parts: Vec<ContextPart>) -> ContextReport {
        let used = parts.iter().map(|part| part.tokens).sum();
        ContextReport {
            model: "m".into(),
            window,
            summary_at: None,
            used,
            is_estimate: false,
            parts,
            starting: Vec::new(),
            advice: Vec::new(),
        }
    }

    /// Nothing is said of what is small or was useful.
    #[test]
    fn only_what_stands_out_is_a_hint() {
        let read = ContextPart { count: 3, ..part(ContextKind::Result, "Read a.rs", 24_000) };
        let server = ContextPart { count: 9, is_unused: true, ..part(ContextKind::Server, "web", 6_000) };
        let long = part(ContextKind::Instructions, "AGENTS.md", 12_000);
        let calm = [
            part(ContextKind::Instructions, "CLAUDE.md", 900),
            part(ContextKind::Server, "tides", 5_000),
            part(ContextKind::Prompts, "", 3_000),
            ContextPart { count: 4, ..part(ContextKind::Result, "Bash make", 2_100) },
        ];
        let all = [&[read.clone(), long.clone(), server.clone()], &calm[..]].concat();
        let expected = [
            ContextHint::Summary((24_000 + 2_100) * 9 / 10),
            ContextHint::Again(&read),
            ContextHint::Long(&long),
            ContextHint::Unused(&server),
        ];
        assert_eq!(report(200_000, all).hints(), expected);
        assert_eq!(report(200_000, calm.to_vec()).hints(), []);
        assert_eq!(report(0, Vec::new()).hints(), []);
    }

    /// What earlier versions wrote can be read, and what there is only one of takes no room.
    #[test]
    fn a_part_without_a_count_is_one() {
        let json = r#"{"kind":"server","name":"web","tokens":5}"#;
        let old: ContextPart = serde_json::from_str(json).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!((old.count, old.is_unused), (0, false));
        assert_eq!(serde_json::to_string(&old).unwrap_or_default(), json);
    }
}
