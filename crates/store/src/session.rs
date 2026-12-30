//! One session: its writer, its reader, and what they hand out.

use std::{collections::BTreeMap, fmt, ops::Range, path::PathBuf, str::FromStr, sync::Arc};

use blinkcode_protocol::{
    Cost, Event, EventBody, Message, PermissionMode, ToolCall, Usage, event::Todo, model::Effort,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, StoreError};

/// Lower-case letters, digits, `-` and `_`, so it is the same file name on every system.
/// New ones sort by the time they were made.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionId(String);

impl SessionId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for SessionId {
    type Err = StoreError;

    fn from_str(text: &str) -> Result<Self> {
        let id = text.to_ascii_lowercase();
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        if id.is_empty() || id.len() > 64 || !id.bytes().all(allowed) {
            return Err(StoreError::BadSessionId(text.chars().take(80).collect()));
        }
        Ok(Self(id))
    }
}

impl TryFrom<String> for SessionId {
    type Error = StoreError;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<SessionId> for String {
    fn from(id: SessionId) -> Self {
        id.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a new session starts from. The caller appends `SessionStarted` itself.
#[derive(Debug, Clone, Default)]
pub struct NewSession {
    pub cwd: PathBuf,
    /// Chosen by the person (`--session-id`). Refused when it exists.
    pub id: Option<SessionId>,
    pub title: Option<String>,
}

/// Where a fork leaves its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForkPoint {
    End,
    /// Keep what came before this event.
    Before(u64),
}

/// Adds events to one session. Cheap to clone; every clone writes the same session.
///
/// When `append` returns, the event is with the operating system: killing this program
/// loses nothing. It is forced to the disk itself at once for a prompt, a permission, the
/// start and end of a tool and the end of a turn, and within a second for the rest, so
/// that a power cut loses no more than that.
///
/// The session belongs to this program until the last clone is dropped.
#[derive(Clone)]
pub struct SessionWriter {
    pub(crate) inner: Arc<WriterInner>,
}

pub(crate) struct WriterInner {
    pub(crate) id: SessionId,
}

/// The event as it was recorded, with its number and time.
#[derive(Debug, Clone, PartialEq)]
#[must_use = "`unsaved` has to reach the person"]
pub struct Appended {
    pub event: Event,
    /// Set while the disk refuses. Nothing is lost while the program runs: unsaved events
    /// are kept in memory and written first as soon as the disk takes them.
    pub unsaved: Option<SaveProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveProblem {
    /// Events that are only in memory.
    pub events: usize,
    /// For the person, such as `the disk is full`.
    pub reason: String,
}

impl SessionWriter {
    pub fn id(&self) -> &SessionId {
        &self.inner.id
    }

    /// Give the event its number and time, and write it. Live pieces (see
    /// [`EventBody::is_recorded`]) get a number of 0 and are not written.
    ///
    /// Fails only when this session can never take the event: it is full, or another
    /// program wrote to it. A disk that is full or gone is reported in [`Appended`].
    pub fn append(&self, _agent_id: Option<&str>, _body: EventBody) -> Result<Appended> {
        Err(StoreError::Unfinished("writing sessions"))
    }

    /// The number of the last event, or 0. The first event is 1.
    pub fn last_seq(&self) -> u64 {
        0
    }

    /// Wait until everything so far is on the disk itself.
    pub fn sync(&self) -> Result<()> {
        Err(StoreError::Unfinished("writing sessions"))
    }

    /// What is not saved right now. Also tries again, at most once a second.
    pub fn unsaved(&self) -> Option<SaveProblem> {
        None
    }

    /// A file for the complete output of a tool. Its path can be given to the model.
    pub fn output_file(&self, _call_id: &str) -> Result<OutputFile> {
        Err(StoreError::Unfinished("tool output files"))
    }

    /// Read this session, unsaved events included.
    pub fn reader(&self) -> Result<SessionReader> {
        Err(StoreError::Unfinished("reading sessions"))
    }
}

/// The complete output of one tool call, beside the session. Deleted with it.
#[derive(Debug)]
pub struct OutputFile {
    pub(crate) path: PathBuf,
    pub(crate) file: std::fs::File,
}

impl OutputFile {
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl std::io::Write for OutputFile {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.file.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Reads one session. Opening it reads no events; each call reads what it returns.
///
/// Works while another program writes the session: [`refresh`](Self::refresh) picks up
/// what was added.
pub struct SessionReader {
    pub(crate) id: SessionId,
}

impl SessionReader {
    pub fn id(&self) -> &SessionId {
        &self.id
    }

    /// How many events can be read. Positions run from 0 to this.
    pub fn len(&self) -> usize {
        0
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// What was damaged, for a line to the person. Empty in a healthy session.
    pub fn recovery(&self) -> &Recovery {
        const { &Recovery { broken: Vec::new(), missing: Vec::new() } }
    }

    /// What kind of event is at this position. Reads nothing from the disk.
    pub fn kind(&self, _position: usize) -> Option<EventKind> {
        None
    }

    /// The position of an event, by its number. Reads nothing from the disk.
    pub fn position(&self, _seq: u64) -> Option<usize> {
        None
    }

    /// Read events by position. A range past the end is cut short.
    pub fn records(&self, _range: Range<usize>) -> Result<Vec<Record>> {
        Err(StoreError::Unfinished("reading sessions"))
    }

    /// The event with all its long texts, for sending it to a model or copying it.
    pub fn whole(&self, _record: &Record) -> Result<Record> {
        Err(StoreError::Unfinished("reading sessions"))
    }

    /// A piece of one long text, by bytes. Cut to whole characters; reads only that piece.
    pub fn long_text(&self, _text: &LongText, _bytes: Range<u64>) -> Result<String> {
        Err(StoreError::Unfinished("reading sessions"))
    }

    /// Pick up what was added since. Returns how many events came.
    pub fn refresh(&mut self) -> Result<usize> {
        Err(StoreError::Unfinished("reading sessions"))
    }

    /// The prompts that are part of the conversation now, oldest first: the points to
    /// rewind to.
    pub fn prompts(&self) -> Result<Vec<Prompt>> {
        Err(StoreError::Unfinished("reading sessions"))
    }

    /// Everything needed to go on with this session.
    pub fn replay(&self) -> Result<Replay> {
        Err(StoreError::Unfinished("reading sessions"))
    }

    /// The same, as it was just before an event.
    pub fn replay_before(&self, _event: u64) -> Result<Replay> {
        Err(StoreError::Unfinished("reading sessions"))
    }
}

/// One event as it is in the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub seq: u64,
    pub at: u64,
    pub agent_id: Option<String>,
    pub body: RecordBody,
    /// Texts too long to be kept in the line. In `body` each is cut to its beginning.
    pub long: Vec<LongText>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecordBody {
    Known(Box<EventBody>),
    /// Written by a newer version. Shown as "something this version can't show".
    Unknown(Value),
}

/// A text or picture that is kept beside the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LongText {
    /// Where it belongs in the event, as a JSON pointer: `/result/content/0/text`.
    pub at: String,
    /// Its length.
    pub bytes: u64,
    /// Where it starts in the file beside the session.
    pub offset: u64,
}

/// Enough to choose which events to read, without reading any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    Prompt,
    Message,
    ToolStarted,
    ToolFinished,
    TurnFinished,
    Compacted,
    Rewound,
    Other,
}

/// What was wrong with a session file and what that means.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recovery {
    /// Lines that can't be read. They stay in the file.
    pub broken: Vec<BrokenLine>,
    /// Numbers of events that are gone. A half-written last line leaves none.
    pub missing: Vec<Range<u64>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokenLine {
    pub offset: u64,
    pub bytes: u64,
    pub reason: String,
    /// The program was stopped while it wrote this line.
    pub half_written: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub seq: u64,
    pub at: u64,
    /// The beginning of what the person wrote.
    pub text: String,
}

/// The state of a session, worked out from its events.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Replay {
    /// What the next request to the model holds: the conversation since the last
    /// compaction, with every rewound part left out. Every tool call has a result; one that
    /// was cut off says so.
    pub messages: Vec<Message>,
    /// The summary `messages` starts after, when there was a compaction.
    pub summary: Option<String>,
    /// Calls that had started when the program stopped, and may have partly run.
    pub interrupted: Vec<ToolCall>,
    /// Permission questions without an answer.
    pub open_permissions: Vec<EventBody>,
    pub todos: Vec<Todo>,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    pub permission_mode: Option<PermissionMode>,
    pub cwd: Option<PathBuf>,
    /// The highest turn number so far.
    pub turn: u64,
    /// Everything that was spent, rewound turns and subagents included, by model. A budget
    /// goes on counting from here.
    pub spent: BTreeMap<String, (Usage, Cost)>,
}
