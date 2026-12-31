use std::{io, path::PathBuf};

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Each message says what happened and, where there is a way on, what to do next.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("no session {0}")]
    NoSuchSession(String),
    #[error("session {0} was deleted; it can still be brought back")]
    Deleted(String),
    #[error("no project {0}")]
    NoSuchProject(String),
    #[error("more than one session is called \"{0}\"; use its id")]
    AmbiguousName(String),
    #[error("\"{0}\" can't be a session id: use 1 to 64 letters, digits, - and _")]
    BadSessionId(String),
    #[error("session {0} exists already")]
    SessionExists(String),
    /// Reading and forking still work.
    #[error("this session is open in another program{}; read it here, or fork it", holder.as_deref().map(|h| format!(" ({h})")).unwrap_or_default())]
    InUse { holder: Option<String> },
    #[error(
        "this disk can't lock files, so two programs could write one session; fork it, or move the data folder with BLINKCODE_HOME"
    )]
    LockUnsupported,
    #[error("another program wrote to this session while it was open here; fork it to go on")]
    WrittenByOther,
    #[error("this session was made by a newer version of Blink Code (format {found}, this version knows {known}); update to {}", if *.readable { "add to it" } else { "read it" })]
    NewerFormat { found: u32, known: u32, readable: bool },
    #[error("not a session file: {}", .0.display())]
    NotASession(PathBuf),
    #[error("session {0} isn't open in any window")]
    NotOpen(String),
    #[error("this session can't hold more events; fork it to go on")]
    Full,
    #[error("there is no event {event} in this session; it has {last}")]
    NoSuchEvent { event: u64, last: u64 },
    #[error("the index: {0}")]
    Index(String),
    #[error("the export: {0}")]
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
