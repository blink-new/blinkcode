//! Sessions other agents keep on this disk. They are only ever read.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{NewSession, Result, SessionWriter, Store, StoreError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Agent {
    ClaudeCode,
    Codex,
    OpenCode,
}

/// Where each agent keeps its sessions. Tests point these at made-up folders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Homes {
    /// `~/.claude`, or `CLAUDE_CONFIG_DIR`.
    pub claude_code: Option<PathBuf>,
    /// `~/.codex`, or `CODEX_HOME`.
    pub codex: Option<PathBuf>,
    /// `~/.local/share/opencode`.
    pub opencode: Option<PathBuf>,
}

/// A session of another agent, for a list beside ours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignSession {
    pub agent: Agent,
    pub id: String,
    /// The name it has there, or the beginning of the first prompt.
    pub title: String,
    pub cwd: Option<PathBuf>,
    pub used_at: u64,
    /// The file that holds it.
    pub path: PathBuf,
}

/// What came across.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub messages: usize,
    pub tool_calls: usize,
    /// Files the other agent edited, in order. Their old contents are not known, so undo
    /// begins with the import.
    pub edited: Vec<PathBuf>,
    /// Pieces nobody here knows. They are in the session as text.
    pub unknown: usize,
}

impl Homes {
    /// Where the agents installed here keep them, by their own environment variables.
    pub fn of_this_person() -> Self {
        Self::default()
    }

    /// The most recently used sessions, newest first. `project` limits them to a folder and
    /// what is inside it. One agent's damaged files never hide the others.
    pub fn sessions(&self, _project: Option<&Path>, _limit: usize) -> Vec<ForeignSession> {
        Vec::new()
    }
}

impl Store {
    /// Turn a session of another agent into one of ours that can go on where it stopped.
    /// The original is not touched.
    pub fn import(&self, _from: &ForeignSession, _new: NewSession) -> Result<(SessionWriter, ImportReport)> {
        Err(StoreError::Unfinished("importing"))
    }
}
