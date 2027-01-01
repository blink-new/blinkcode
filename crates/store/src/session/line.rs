//! One line of a session file: an event, with its long texts taken out.

use std::{borrow::Cow, fs::File, io};

use blinkcode_protocol::{Event, EventBody, Role};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, value::RawValue};

use super::{EventKind, LongText, Record, RecordBody, SessionId, pack};

/// The format this version writes.
pub(crate) const FORMAT: u32 = 1;

/// The first line of every session file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Header {
    /// The format of the file. Named so that a person who opens it knows what it is.
    pub blinkcode_session: u32,
    /// The oldest format a program must know to read it without mistakes.
    #[serde(default = "one")]
    pub read_by: u32,
    pub id: SessionId,
    /// The name it was started with. A later one is in the file beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Lossy when the name is not Unicode. Only for showing.
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub created_at: u64,
    /// Larger than that of every session before it, also when the clock went back.
    #[serde(default)]
    pub order: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<Imported>,
}

impl Header {
    /// The last event that was copied from another session. What it cost was counted there.
    pub fn copied(&self) -> u64 {
        self.forked_from.as_ref().map_or(0, |origin| origin.seq)
    }

    /// For a file whose first line is damaged.
    pub fn unknown(id: &SessionId) -> Self {
        Self {
            blinkcode_session: FORMAT,
            read_by: 1,
            id: id.clone(),
            title: None,
            cwd: String::new(),
            created_at: 0,
            order: 0,
            forked_from: None,
            imported_from: None,
        }
    }
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Origin {
    pub id: SessionId,
    /// The last event that was copied.
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Imported {
    pub agent: String,
    pub id: String,
    pub used_at: u64,
}

/// What can be told about a line without keeping it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    pub offset: u64,
    /// Without the line break.
    pub len: u32,
    pub seq: u64,
    pub kind: EventKind,
    /// Belongs to a subagent.
    pub of_agent: bool,
}

#[derive(Deserialize)]
struct Head<'a> {
    seq: u64,
    #[allow(dead_code, reason = "a line without a time is broken")]
    at: u64,
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    #[serde(default)]
    agent_id: Option<IgnoredAny>,
    /// Only `message_added` has a message with a role here. In other events it is a text.
    #[serde(borrow, default)]
    message: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct MessageHead {
    role: Role,
}

/// Check that a line is one whole event and say where it belongs.
pub(crate) fn read_head(line: &[u8], offset: u64) -> Result<Entry, String> {
    let head: Head = serde_json::from_slice(line).map_err(|e| e.to_string())?;
    let len = u32::try_from(line.len()).map_err(|_| "the line is too long".to_owned())?;
    let of_agent = head.agent_id.is_some();
    let message = head.message.filter(|_| head.kind == "message_added");
    let message = message.map(|raw| serde_json::from_str::<MessageHead>(raw.get())).transpose();
    let role = message.map_err(|e| e.to_string())?.map(|message| message.role);
    Ok(Entry { offset, len, seq: head.seq, kind: kind_of(&head.kind, role, of_agent), of_agent })
}

fn kind_of(name: &str, role: Option<Role>, of_agent: bool) -> EventKind {
    match name {
        "message_added" if role == Some(Role::User) && !of_agent => EventKind::Prompt,
        "message_added" => EventKind::Message,
        "tool_started" => EventKind::ToolStarted,
        "tool_finished" => EventKind::ToolFinished,
        "turn_finished" => EventKind::TurnFinished,
        "compacted" => EventKind::Compacted,
        "rewound" => EventKind::Rewound,
        "usage_updated" | "carried" => EventKind::Usage,
        "session_started"
        | "turn_started"
        | "agent_started"
        | "agent_finished"
        | "model_changed"
        | "effort_changed"
        | "permission_mode_changed"
        | "todos_changed"
        | "plan_proposed"
        | "plan_answered"
        | "folder_changed"
        | "own_started"
        | "withheld"
        | "goal_ended"
        | "scheduled"
        | "unscheduled"
        | "background_started"
        | "background_finished"
        | "background_left"
        | "question_asked"
        | "question_answered"
        | "permission_requested"
        | "permission_resolved" => EventKind::State,
        "swarm" => EventKind::Swarm,
        "goal" => EventKind::Goal,
        _ => EventKind::Other,
    }
}

/// The kind of an event that is not in a file yet.
pub(crate) fn kind_of_body(body: &EventBody, of_agent: bool) -> EventKind {
    match body {
        EventBody::MessageAdded { message } => kind_of("message_added", Some(message.role), of_agent),
        EventBody::ToolStarted { .. } => EventKind::ToolStarted,
        EventBody::ToolFinished { .. } => EventKind::ToolFinished,
        EventBody::TurnFinished { .. } => EventKind::TurnFinished,
        EventBody::Compacted { .. } => EventKind::Compacted,
        EventBody::Rewound { .. } => EventKind::Rewound,
        EventBody::UsageUpdated { .. } | EventBody::Carried { .. } => EventKind::Usage,
        EventBody::SessionStarted { .. }
        | EventBody::TurnStarted { .. }
        | EventBody::AgentStarted { .. }
        | EventBody::AgentFinished { .. }
        | EventBody::ModelChanged { .. }
        | EventBody::EffortChanged { .. }
        | EventBody::PermissionModeChanged { .. }
        | EventBody::TodosChanged { .. }
        | EventBody::PlanProposed { .. }
        | EventBody::PlanAnswered { .. }
        | EventBody::FolderChanged { .. }
        | EventBody::OwnStarted { .. }
        | EventBody::Withheld { .. }
        | EventBody::GoalEnded { .. }
        | EventBody::Scheduled { .. }
        | EventBody::Unscheduled { .. }
        | EventBody::BackgroundStarted { .. }
        | EventBody::BackgroundFinished { .. }
        | EventBody::BackgroundLeft { .. }
        | EventBody::QuestionAsked { .. }
        | EventBody::QuestionAnswered { .. }
        | EventBody::PermissionRequested { .. }
        | EventBody::PermissionResolved { .. } => EventKind::State,
        EventBody::Swarm(_) => EventKind::Swarm,
        EventBody::Goal { .. } => EventKind::Goal,
        _ => EventKind::Other,
    }
}

/// Whether a line may have to give a text away. Only a guess, and never a wrong no.
pub(crate) fn may_be_long(event: &Event) -> bool {
    matches!(
        event.body,
        EventBody::MessageAdded { .. } | EventBody::ToolStarted { .. } | EventBody::ToolFinished { .. }
    )
}

/// Turn an event into its line, with the line break. Long texts are added to `pack`, which
/// goes into the file at `pack_at`.
pub(crate) fn write(
    event: &Event,
    pack: &mut Vec<u8>,
    pack_at: u64,
    seen: &mut pack::Seen,
) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(event)?;
    if line.len() > pack::LONG {
        return write_value(serde_json::to_value(event)?, pack, pack_at, seen);
    }
    line.push(b'\n');
    Ok(line)
}

pub(crate) fn write_value(
    mut value: Value,
    pack: &mut Vec<u8>,
    pack_at: u64,
    seen: &mut pack::Seen,
) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(&value)?;
    if line.len() > pack::LONG {
        let mut long = Vec::new();
        take_long(&mut value, &mut String::new(), pack, pack_at, seen, &mut long)?;
        if let (false, Value::Object(object)) = (long.is_empty(), &mut value) {
            object.insert("long".into(), serde_json::to_value(long)?);
            line = serde_json::to_vec(&value)?;
        }
    }
    line.push(b'\n');
    Ok(line)
}

fn take_long(
    value: &mut Value,
    at: &mut String,
    pack: &mut Vec<u8>,
    pack_at: u64,
    seen: &mut pack::Seen,
    long: &mut Vec<LongText>,
) -> io::Result<()> {
    let depth = at.len();
    match value {
        Value::String(text) if text.len() > pack::LONG => {
            let key = pack::key(text.as_bytes());
            let offset = match seen.find(&key, text.as_bytes()) {
                Some(offset) => offset,
                None => {
                    let offset = pack_at + pack.len() as u64;
                    pack.extend_from_slice(&pack::encode(text.as_bytes())?);
                    seen.add(key, offset);
                    offset
                }
            };
            long.push(LongText { at: at.clone(), bytes: text.len() as u64, offset });
            // The beginning of a picture shows nothing.
            let keep = if at.ends_with("/data") { 0 } else { pack::PREVIEW };
            *text = pack::beginning(text, keep).to_owned();
        }
        Value::Array(items) => {
            for (i, item) in items.iter_mut().enumerate() {
                at.push_str(&format!("/{i}"));
                take_long(item, at, pack, pack_at, seen, long)?;
                at.truncate(depth);
            }
        }
        Value::Object(fields) => {
            for (name, item) in fields {
                at.push('/');
                at.push_str(&name.replace('~', "~0").replace('/', "~1"));
                take_long(item, at, pack, pack_at, seen, long)?;
                at.truncate(depth);
            }
        }
        _ => {}
    }
    Ok(())
}

/// Read a line that [`read_head`] accepted. What this version doesn't know stays as it is.
pub(crate) fn read(line: &[u8]) -> Result<Record, String> {
    #[derive(Deserialize)]
    struct Extra {
        #[serde(default)]
        long: Vec<LongText>,
    }
    #[derive(Deserialize)]
    struct Envelope {
        seq: u64,
        at: u64,
        #[serde(default)]
        agent_id: Option<String>,
    }
    let long = serde_json::from_slice::<Extra>(line).map(|e| e.long).unwrap_or_default();
    if let Ok(event) = serde_json::from_slice::<Event>(line) {
        return Ok(Record { long, ..Record::from(event) });
    }
    let envelope: Envelope = serde_json::from_slice(line).map_err(|e| e.to_string())?;
    let body = RecordBody::Unknown(serde_json::from_slice(line).map_err(|e| e.to_string())?);
    Ok(Record { seq: envelope.seq, at: envelope.at, agent_id: envelope.agent_id, body, long })
}

/// Put the long texts back.
pub(crate) fn make_whole(record: &Record, pack: Option<&File>) -> io::Result<Record> {
    if record.long.is_empty() {
        return Ok(record.clone());
    }
    let missing = || io::Error::new(io::ErrorKind::NotFound, "the file with the long texts is missing");
    let pack = pack.ok_or_else(missing)?;
    let mut value = match &record.body {
        RecordBody::Known(body) => serde_json::to_value(Event {
            seq: record.seq,
            at: record.at,
            agent_id: record.agent_id.clone(),
            body: (**body).clone(),
        })?,
        RecordBody::Unknown(value) => value.clone(),
    };
    for long in &record.long {
        let text = pack::read(pack, long.offset, long.bytes, 0..long.bytes)?;
        let text = String::from_utf8(text).map_err(io::Error::other)?;
        if let Some(place) = value.pointer_mut(&long.at) {
            *place = Value::String(text);
        }
    }
    if let RecordBody::Unknown(_) = record.body {
        return Ok(Record { body: RecordBody::Unknown(value), long: Vec::new(), ..record.clone() });
    }
    Ok(serde_json::from_value::<Event>(value)?.into())
}

impl From<Event> for Record {
    fn from(event: Event) -> Self {
        Self {
            seq: event.seq,
            at: event.at,
            agent_id: event.agent_id,
            body: RecordBody::Known(Box::new(event.body)),
            long: Vec::new(),
        }
    }
}
