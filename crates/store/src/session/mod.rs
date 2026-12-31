//! One session: its writer, its reader, and what they hand out.

mod build;
mod id;
mod line;
mod lock;
mod log;
mod pack;
mod reader;
mod replay;
mod writer;

use std::{ops::Range, path::PathBuf};

use blinkcode_protocol::{EventBody, Message, Part, message::as_brought};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) use build::Builder;
pub use id::SessionId;
pub(crate) use line::{Header, Imported, Origin};
pub(crate) use lock::Lock;
pub(crate) use reader::Paths;
pub use reader::SessionReader;
pub(crate) use replay::visible;
pub use replay::{Replay, Spent};
pub(crate) use writer::remove;
pub use writer::{Appended, OutputFile, SaveProblem, SessionWriter};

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

/// One event as it is in the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub seq: u64,
    pub at: u64,
    pub agent_id: Option<String>,
    pub body: RecordBody,
    /// Texts too long to be kept in the line. In `body` each is cut to its beginning, and
    /// pictures are empty. [`SessionReader::whole`] puts them back.
    pub long: Vec<LongText>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecordBody {
    Known(Box<EventBody>),
    /// Written by a newer version. Shown as "something this version can't show".
    Unknown(Value),
}

impl Record {
    pub fn known(&self) -> Option<&EventBody> {
        match &self.body {
            RecordBody::Known(body) => Some(body),
            RecordBody::Unknown(_) => None,
        }
    }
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
#[repr(u8)]
pub enum EventKind {
    Other,
    /// A message of the person to the main agent.
    Prompt,
    Message,
    ToolStarted,
    ToolFinished,
    TurnFinished,
    Compacted,
    Rewound,
    Usage,
    /// The start of a session or turn, a permission, the to-do list, the model, effort or mode.
    State,
    /// A step of a swarm.
    Swarm,
    /// What the person said beside a no or as an answer.
    Heard,
    /// The end of what comes from another agent or another computer.
    BroughtIn,
}

impl EventKind {
    fn from_byte(byte: u8) -> Option<Self> {
        use EventKind::*;
        let all = [
            Other,
            Prompt,
            Message,
            ToolStarted,
            ToolFinished,
            TurnFinished,
            Compacted,
            Rewound,
            Usage,
            State,
            Swarm,
            Heard,
            BroughtIn,
        ];
        all.get(usize::from(byte)).copied()
    }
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
    /// The program was stopped while it wrote this line, so nothing that was ever reported
    /// as done is missing.
    pub half_written: bool,
}

/// What the person said in a message, or `[picture]`. `None` when the program wrote all of it.
pub(crate) fn said_by_person(message: &Message) -> Option<String> {
    let words = message.words_of_person().map(|words| as_brought(words).unwrap_or(words));
    let words = words.collect::<Vec<_>>().join("\n");
    if !words.trim().is_empty() {
        return Some(words);
    }
    match message.parts.iter().filter(|part| matches!(part, Part::Image { .. })).count() {
        0 => None,
        1 => Some("[picture]".into()),
        pictures => Some(format!("[{pictures} pictures]")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub seq: u64,
    pub at: u64,
    /// The beginning of what the person wrote.
    pub text: String,
}
