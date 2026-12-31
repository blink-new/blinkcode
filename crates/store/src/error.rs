use std::{io, path::PathBuf};

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Each message says what happened and, where there is a way on, what to do next.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("Session {0} not found")]
    NoSuchSession(String),
    #[error("Session {0} was deleted and can still be restored")]
    Deleted(String),
    #[error("Project {0} not found")]
    NoSuchProject(String),
    #[error("Several sessions are named \"{0}\". Use the session ID.")]
    AmbiguousName(String),
    #[error("Invalid session ID \"{0}\". Use 1 to 64 letters, digits, hyphens or underscores.")]
    BadSessionId(String),
    #[error("Session {0} already exists")]
    SessionExists(String),
    /// Reading and forking still work.
    #[error("This session is open in another program{}. Read it here or fork it to continue.", holder.as_deref().map(|h| format!(" ({h})")).unwrap_or_default())]
    InUse { holder: Option<String> },
    #[error(
        "This disk can't lock files, so two programs could write to the same session. Fork the session or move the data folder with BLINKCODE_HOME."
    )]
    LockUnsupported,
    #[error("Another program wrote to this session while it was open here. Fork it to continue.")]
    WrittenByOther,
    #[error("This session was discarded")]
    Discarded,
    #[error("This session uses a newer format ({found}, supported: {known}). Update Blink Code to {}.", if *.readable { "add to it" } else { "read it" })]
    NewerFormat { found: u32, known: u32, readable: bool },
    #[error("not a session file: {}", .0.display())]
    NotASession(PathBuf),
    #[error("This session is full. Fork it to continue.")]
    Full,
    #[error("Event {event} doesn't exist in this session. The last event is {last}.")]
    NoSuchEvent { event: u64, last: u64 },
    #[error("Session index error: {0}")]
    Index(String),
    #[error("Session export failed: {0}")]
    Export(String),
    #[error("{0}")]
    Changes(String),
    #[error("{}: {reason}", path.display())]
    Foreign { path: PathBuf, reason: String },
    #[error("{0} is not built yet")]
    Unfinished(&'static str),
}

impl StoreError {
    pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        let path = path.into();
        move |source| Self::Io { path, source }
    }
}
