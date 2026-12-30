//! What the agent did to the person's files, and the way back.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_api::{FileChange, FileJournal, ToolError};
use serde::{Deserialize, Serialize};

use crate::{Result, StoreError};

/// Every change to a file goes through here: reads are remembered, old contents are saved,
/// and what shell commands changed is found out.
///
/// Every agent has its own handle ([`for_agent`](Self::for_agent)), because what one agent
/// read, another has not seen.
///
/// **What undo covers after a command:** everything in the project except `.git` and its
/// like, folders your ignore files name (such as `node_modules` and `target`), folders
/// marked as a cache, and files larger than [`ChangeLimits::command_file`]. An ignored
/// *file* outside such a folder, such as `.env`, is covered. [`CommandChanges::uncovered`]
/// names what was left out. Edits by the agent's own tools are always covered.
#[derive(Clone)]
pub struct ChangeJournal {
    _private: (),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeLimits {
    /// Contents kept for one project. The oldest changes go first.
    pub disk: u64,
    /// Changes older than this are forgotten.
    pub age: Duration,
    /// A file larger than this is not covered when a command changes it.
    pub command_file: u64,
    /// In a project with more files than this, undo covers commands only in part.
    pub command_files: usize,
}

impl Default for ChangeLimits {
    fn default() -> Self {
        Self {
            disk: 2 << 30,
            age: Duration::from_secs(30 * 24 * 60 * 60),
            command_file: 10 << 20,
            command_files: 200_000,
        }
    }
}

impl FileJournal for ChangeJournal {
    fn read(&self, _path: &Path) -> Result<Vec<u8>, ToolError> {
        Err(ToolError::Failed("the change journal is not built yet".into()))
    }

    fn apply(&self, _call_id: &str, _changes: Vec<FileChange>) -> Result<(), ToolError> {
        Err(ToolError::Failed("the change journal is not built yet".into()))
    }
}

impl ChangeJournal {
    /// The same journal for another agent, which has read nothing yet.
    pub fn for_agent(&self, _agent_id: Option<&str>) -> Self {
        self.clone()
    }

    /// Replace the folders this session may write in, after `/add-dir` or `/cd`.
    pub fn set_roots(&self, _roots: Vec<PathBuf>) {}

    /// The person allowed this one call to write these files outside the folders. Pass real
    /// paths: a symlink that leads elsewhere when the write happens is refused.
    pub fn allow(&self, _call_id: &str, _paths: Vec<PathBuf>) {}

    /// Look at the project before a command that may write. Keep the watch until the
    /// command has ended, also for one that goes on in the background.
    pub fn watch_command(&self, _call_id: &str) -> Result<CommandWatch> {
        Err(StoreError::Unfinished("the change journal"))
    }

    /// Do the slow part of the first [`watch_command`](Self::watch_command) ahead of time.
    pub fn prepare(&self) -> Result<()> {
        Err(StoreError::Unfinished("the change journal"))
    }

    /// Files this session changed since just before an event, compared with then.
    pub fn changed_since(&self, _event: u64) -> Result<Vec<ChangedFile>> {
        Err(StoreError::Unfinished("the change journal"))
    }

    /// A saved content, for a diff.
    pub fn content(&self, _id: &ContentId) -> Result<Vec<u8>> {
        Err(StoreError::Unfinished("the change journal"))
    }

    /// What going back to just before an event would do. Changes nothing.
    ///
    /// Going back to a prompt is undo. Going back to a `Rewound` event is redo.
    pub fn plan_rewind(&self, _to_event: u64, _scope: RewindScope) -> Result<RewindPlan> {
        Err(StoreError::Unfinished("undo"))
    }

    /// Do it: files first, then the `Rewound` event. After a crash in between, the next
    /// start completes it. What the files hold now is saved first, so this can be undone.
    pub fn rewind(&self, _plan: &RewindPlan, _on_conflict: OnConflict) -> Result<RewindReport> {
        Err(StoreError::Unfinished("undo"))
    }

    /// Bytes on disk for this project.
    pub fn disk_used(&self) -> Result<u64> {
        Err(StoreError::Unfinished("the change journal"))
    }

    /// Forget what is past [`ChangeLimits`]. Run it in the background.
    pub fn clean(&self) -> Result<u64> {
        Err(StoreError::Unfinished("the change journal"))
    }
}

/// The project as it was before a command. Dropping it without
/// [`finish`](Self::finish) still records what changed.
pub struct CommandWatch {
    pub(crate) before: Vec<Uncovered>,
}

impl CommandWatch {
    /// What undo won't cover for this command, known before it runs.
    pub fn uncovered(&self) -> &[Uncovered] {
        &self.before
    }

    /// Compare, save and record. Call it when the command has ended, however it ended.
    pub fn finish(self) -> Result<CommandChanges> {
        Err(StoreError::Unfinished("the change journal"))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandChanges {
    pub files: Vec<ChangedFile>,
    /// What changed, or may have changed, and can't be taken back.
    pub uncovered: Vec<Uncovered>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uncovered {
    pub path: PathBuf,
    pub reason: UncoveredReason,
    /// It did change, and that change can't be undone.
    pub changed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UncoveredReason {
    /// A folder your ignore files name.
    Ignored,
    /// Larger than [`ChangeLimits::command_file`].
    TooLarge,
    /// The project has more files than [`ChangeLimits::command_files`].
    TooManyFiles,
    /// We may not read it.
    Unreadable,
    /// It kept changing while it was being saved.
    Busy,
    /// The disk is full, or [`ChangeLimits::disk`] is reached.
    NoSpace,
}

/// Names a content by its hash.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ContentId(pub(crate) String);

/// What was, or is, at a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileState {
    Absent,
    File { content: ContentId, bytes: u64, mode: u32 },
    Link { target: PathBuf },
    Folder { mode: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub before: FileState,
    pub after: FileState,
    pub source: ChangeSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSource {
    Edit,
    Command,
    Rewind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RewindScope {
    Both,
    Files,
    Conversation,
}

/// What a rewind would do, to show before it happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindPlan {
    pub to_event: u64,
    pub scope: RewindScope,
    /// Each file as it is now (`before`) and as it will be (`after`).
    pub files: Vec<ChangedFile>,
    /// Files among them that somebody else changed since the agent did.
    pub conflicts: Vec<Conflict>,
    /// Changes in this stretch that can't be taken back.
    pub uncovered: Vec<Uncovered>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub path: PathBuf,
    /// What the agent left there.
    pub expected: FileState,
    /// What is there now.
    pub found: FileState,
}

/// What to do with files somebody else changed since. There is no default on purpose: the
/// person chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnConflict {
    /// Change nothing at all when there is a conflict.
    Stop,
    /// Leave those files as they are and restore the rest.
    Keep,
    /// Restore these too. Their present content is saved first.
    Overwrite(Vec<PathBuf>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RewindReport {
    pub restored: Vec<PathBuf>,
    /// Left alone because somebody else had changed them.
    pub kept: Vec<PathBuf>,
    /// The `Rewound` event. Rewind to it to take this back.
    pub event: Option<u64>,
}
