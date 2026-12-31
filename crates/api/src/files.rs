use std::{
    fs::File,
    path::{Path, PathBuf},
};

use crate::ToolError;

/// Every change to a file goes through here. That is what makes undo complete, and what
/// stops the agent from overwriting an edit it has not seen.
pub trait FileJournal: Send + Sync {
    /// Read a file that is open, and remember this version as the one the agent knows. `real` is where it
    /// is. Whoever may read there opens it, because the name can lead somewhere else a moment later.
    fn read(&self, real: &Path, file: &File) -> Result<Vec<u8>, ToolError>;

    /// Replace, create or delete files as one step: all of them change, or none.
    ///
    /// Fails when a file is not the version the agent last read. The old content is saved
    /// first, and each file is replaced in one move, keeping its mode and line endings.
    fn apply(&self, call_id: &str, changes: Vec<FileChange>) -> Result<(), ToolError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
    /// `None` deletes the file.
    pub content: Option<Vec<u8>>,
}
