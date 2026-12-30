//! Lists and search. Made from the session files, and made again whenever it is missing.

use blinkcode_protocol::Usage;

use crate::{ProjectId, SessionId};

/// What a list shows about a session.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionSummary {
    pub id: SessionId,
    pub project: ProjectId,
    /// The name the person gave, or else the beginning of the first prompt. Text from
    /// outside: clean it before drawing.
    pub title: String,
    pub named: bool,
    pub tags: Vec<String>,
    pub model: Option<String>,
    pub usd: f64,
    pub usage: Usage,
    pub events: u64,
    /// Milliseconds since 1970.
    pub created_at: u64,
    pub used_at: u64,
    pub archived: bool,
    pub deleted_at: Option<u64>,
    pub forked_from: Option<SessionId>,
    /// The other agent this came from, such as `claude-code`.
    pub imported_from: Option<String>,
    /// The file has damage, or nothing in it can be read.
    pub damaged: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    /// `None` lists every project.
    pub project: Option<ProjectId>,
    pub tag: Option<String>,
    /// Part of a title.
    pub title: Option<String>,
    pub archived: bool,
    /// List what can still be brought back instead.
    pub deleted: bool,
    /// 0 means 50.
    pub limit: usize,
    /// [`Page::next`] of the page before.
    pub after: Option<String>,
}

/// Most recently used first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub sessions: Vec<SessionSummary>,
    pub next: Option<String>,
}

/// The words of `text` in any order; the last may be unfinished. No character is special.
#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub text: String,
    pub project: Option<ProjectId>,
    /// 0 means 50.
    pub limit: usize,
}

/// One session that matches, with its newest match. Thinking and tool output are not
/// searched.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub session: SessionSummary,
    /// The event that matches. `None` when only the title does.
    pub seq: Option<u64>,
    /// The text around the match, on one line.
    pub snippet: String,
    /// Bytes of `snippet` to highlight.
    pub matches: Vec<std::ops::Range<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexState {
    Ready,
    /// Being made from the session files. Lists are complete already, search is not yet.
    Building {
        done: usize,
        total: usize,
    },
    /// The disk refuses it. Lists come from the files, and search doesn't work.
    Unavailable,
}
