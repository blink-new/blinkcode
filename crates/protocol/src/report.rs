//! What the program tells the person before and after work: an offer to go on with a job that
//! another agent left, what an undo would do, and what a finished turn can prove.

use serde::{Deserialize, Serialize};

use crate::{Cost, Usage};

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
    #[serde(default)]
    pub still_open: bool,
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

/// What `Command::Rewind` would do. Nothing has changed yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RewindPlan {
    pub to_event: u64,
    /// The beginning of the prompt it goes back to.
    pub prompt: String,
    /// Files that go back, in the order to show them. May be cut short; `file_count` is not.
    pub files: Vec<FileRewind>,
    pub file_count: u64,
    /// Files somebody else changed since. They stay as they are unless named in `overwrite`.
    pub conflicts: Vec<String>,
    /// What can't come back, and why.
    pub uncovered: Vec<Uncovered>,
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
    /// The largest first.
    pub parts: Vec<ContextPart>,
    /// What would make room, the most useful first. Empty when nothing stands out.
    pub advice: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextPart {
    pub kind: ContextKind,
    /// A file, a tool with what it was asked for, a server. Empty for what there is only one of.
    pub name: String,
    pub tokens: u64,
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
    /// Facts about the place, lists of skills and agents, notes, and notices.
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

/// How a finished turn ends: what was proved, what wasn't, and what it cost.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    /// Commands that checked the work as it is now. One that ran before the last change
    /// proves nothing about it and doesn't belong here.
    pub checks: Vec<Check>,
    /// What the answer claims, or the task asks for, that no command proved.
    pub unproved: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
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
}

/// What the fresh reviewer said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    /// False when something it found is still open.
    pub passed: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCount {
    pub changed: u64,
    pub created: u64,
    pub deleted: u64,
    pub lines_added: u64,
    pub lines_removed: u64,
}
