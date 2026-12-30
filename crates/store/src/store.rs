//! All sessions of this person.

use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    ChangeJournal, ChangeLimits, ForkPoint, IndexState, ListQuery, NewSession, Page, Result, SearchHit,
    SearchQuery, SessionId, SessionReader, SessionSummary, SessionWriter, StoreError,
};

/// A folder name such as `web-app-3f9a2c1b`. It stays the same when the project moves.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProjectId(pub(crate) String);

impl ProjectId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    /// The real path of the folder.
    pub path: PathBuf,
    /// The same folder was here before. Certain: it is the same folder on the same disk.
    /// Ask before a session that began there runs anything here.
    pub moved_from: Option<PathBuf>,
    /// Projects whose folder is gone and which look like this one (the same Git remote).
    /// Ask, then call [`Store::adopt`].
    pub maybe_moved_from: Vec<(ProjectId, PathBuf)>,
}

/// All sessions of this person. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Store {
    pub(crate) data: PathBuf,
}

impl Store {
    /// `data` is the data folder of the program. Makes nothing until there is something to
    /// save, and works read-only when the disk doesn't take writes.
    pub fn open(data: impl Into<PathBuf>) -> Result<Self> {
        Ok(Self { data: data.into() })
    }

    /// The data folder.
    pub fn data(&self) -> &Path {
        &self.data
    }

    /// The project of a folder: the folder itself, never one with the same name elsewhere.
    pub fn project(&self, _folder: &Path) -> Result<Project> {
        Err(StoreError::Unfinished("projects"))
    }

    /// The person says that `old` is now this folder.
    pub fn adopt(&self, _old: &ProjectId, _folder: &Path) -> Result<Project> {
        Err(StoreError::Unfinished("projects"))
    }

    pub fn create(&self, _new: NewSession) -> Result<SessionWriter> {
        Err(StoreError::Unfinished("writing sessions"))
    }

    /// Go on with a session. [`StoreError::InUse`] when another program has it open.
    pub fn resume(&self, _id: &SessionId) -> Result<SessionWriter> {
        Err(StoreError::Unfinished("writing sessions"))
    }

    /// Read a session without taking it.
    pub fn read(&self, _id: &SessionId) -> Result<SessionReader> {
        Err(StoreError::Unfinished("reading sessions"))
    }

    /// The session of this project that was used last, for `--continue`.
    pub fn latest(&self, _project: &ProjectId) -> Result<Option<SessionSummary>> {
        Err(StoreError::Unfinished("lists"))
    }

    /// Find a session by its id, the beginning of its id, its name, or the path of its file.
    pub fn find(&self, _text: &str, _project: Option<&ProjectId>) -> Result<SessionId> {
        Err(StoreError::Unfinished("lists"))
    }

    /// Copy a session up to a point into a new one, which this program then holds. Works
    /// while another program writes the original, and never changes it.
    pub fn fork(&self, _id: &SessionId, _at: ForkPoint, _new: NewSession) -> Result<SessionWriter> {
        Err(StoreError::Unfinished("forking"))
    }

    /// Give a session a name of up to 200 characters. An empty one takes the name away.
    /// Works while another program has the session open.
    pub fn rename(&self, _id: &SessionId, _title: &str) -> Result<()> {
        Err(StoreError::Unfinished("names"))
    }

    /// Replace the tags of a session.
    pub fn set_tags(&self, _id: &SessionId, _tags: &[String]) -> Result<()> {
        Err(StoreError::Unfinished("names"))
    }

    /// Leave a session out of lists, or bring it back into them.
    pub fn set_archived(&self, _id: &SessionId, _archived: bool) -> Result<()> {
        Err(StoreError::Unfinished("names"))
    }

    /// Take a session out of lists and search now, and remove its files after 30 days.
    pub fn delete(&self, _id: &SessionId) -> Result<()> {
        Err(StoreError::Unfinished("deleting"))
    }

    /// Bring a deleted session back.
    pub fn undelete(&self, _id: &SessionId) -> Result<()> {
        Err(StoreError::Unfinished("deleting"))
    }

    /// Remove a session's files now. There is no way back.
    pub fn erase(&self, _id: &SessionId) -> Result<()> {
        Err(StoreError::Unfinished("deleting"))
    }

    /// Remove what is past its time. Run it in the background after the first frame.
    pub fn clean(&self, _rules: &CleanRules) -> Result<CleanReport> {
        Err(StoreError::Unfinished("cleaning"))
    }

    pub fn list(&self, _query: &ListQuery) -> Result<Page> {
        Err(StoreError::Unfinished("lists"))
    }

    /// Sessions with these words in a title, a prompt or an answer, newest match first.
    pub fn search(&self, _query: &SearchQuery) -> Result<Vec<SearchHit>> {
        Err(StoreError::Unfinished("search"))
    }

    /// Bring the index up to date with the files, or make it again. Run it in the
    /// background after the first frame; lists and search work meanwhile.
    pub fn refresh_index(&self) -> Result<()> {
        Err(StoreError::Unfinished("the index"))
    }

    pub fn index_state(&self) -> IndexState {
        IndexState::Unavailable
    }

    /// Write a session as Markdown or JSON.
    pub fn export(&self, _id: &SessionId, _options: &ExportOptions, _to: &mut dyn Write) -> Result<()> {
        Err(StoreError::Unfinished("exporting"))
    }

    /// The same, into a new file. Never overwrites one, and leaves no half file behind.
    pub fn export_to(&self, _id: &SessionId, _options: &ExportOptions, _path: &Path) -> Result<()> {
        Err(StoreError::Unfinished("exporting"))
    }

    /// Bring in a JSON export, made here or on another machine, as a new session.
    pub fn import_export(&self, _path: &Path, _new: NewSession) -> Result<SessionWriter> {
        Err(StoreError::Unfinished("importing"))
    }

    /// The journal for the files of this session. `roots` are the folders it may write in:
    /// the project, and folders the person added.
    pub fn journal(
        &self,
        _session: &SessionWriter,
        _roots: Vec<PathBuf>,
        _limits: ChangeLimits,
    ) -> Result<ChangeJournal> {
        Err(StoreError::Unfinished("the change journal"))
    }
}

#[derive(Debug, Clone)]
pub struct CleanRules {
    /// How long a deleted session can be brought back.
    pub keep_deleted: Duration,
    /// Delete sessions nobody used for this long. `None`, the default, keeps them all.
    pub delete_unused_after: Option<Duration>,
    /// Only say what would go.
    pub dry_run: bool,
}

impl Default for CleanRules {
    fn default() -> Self {
        Self {
            keep_deleted: Duration::from_secs(30 * 24 * 60 * 60),
            delete_unused_after: None,
            dry_run: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanReport {
    /// Files removed for good.
    pub erased: Vec<SessionId>,
    /// Newly deleted because nobody used them; they can be brought back.
    pub deleted: Vec<SessionId>,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportFormat {
    #[default]
    Markdown,
    /// Every event, complete. [`Store::import_export`] reads it.
    Json,
}

#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    pub format: ExportFormat,
    /// Leave out what was said, read and written; keep the shape, tools, times and cost.
    pub without_content: bool,
    /// Put the model's thinking into Markdown. JSON always has it.
    pub reasoning: bool,
}
