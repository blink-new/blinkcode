//! What was said before, when an earlier session goes on.

use std::collections::HashSet;

use blinkcode_config::Paths;
use blinkcode_protocol::{Event, EventBody};
use blinkcode_store::{Record, RecordBody, SessionId, Store};

/// Read this many records at a time.
const PIECE: usize = 2_000;

/// The session as its file has it. What can't be read is left out: the engine has already
/// taken the session, and this is only for the eyes.
pub fn events(session_id: &str) -> Vec<Event> {
    let read = || {
        let paths = Paths::from_env().ok()?;
        let id = session_id.parse::<SessionId>().ok()?;
        Store::open(&paths.data).ok()?.read(&id).ok()
    };
    let Some(reader) = read() else { return Vec::new() };
    let mut out = Vec::new();
    for from in (0..reader.len()).step_by(PIECE) {
        let records = reader.records(from..(from + PIECE).min(reader.len())).unwrap_or_default();
        out.extend(records.into_iter().filter_map(to_event));
    }
    leave_open_requests_out(&mut out);
    out
}

/// The program ended while something waited for the person. Nobody listens to an answer now.
fn leave_open_requests_out(events: &mut Vec<Event>) {
    let answered: HashSet<String> = events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::PermissionResolved { request_id, .. }
            | EventBody::QuestionAnswered { request_id, .. }
            | EventBody::PlanAnswered { request_id, .. } => Some(request_id.clone()),
            _ => None,
        })
        .collect();
    events.retain(|event| match &event.body {
        EventBody::PermissionRequested { request_id, .. }
        | EventBody::QuestionAsked { request_id, .. }
        | EventBody::PlanProposed { request_id, .. } => answered.contains(request_id),
        _ => true,
    });
}

fn to_event(record: Record) -> Option<Event> {
    let Record { seq, at, agent_id, body, .. } = record;
    match body {
        RecordBody::Known(body) => Some(Event { seq, at, agent_id, body: *body }),
        // Written by a newer version.
        RecordBody::Unknown(_) => None,
    }
}
