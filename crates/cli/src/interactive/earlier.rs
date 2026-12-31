//! What was said before, when an earlier session goes on.

use std::collections::HashSet;

use blinkcode_config::Paths;
use blinkcode_protocol::{Event, EventBody, GoalEnd, OwnEnd, event::TurnOutcome};
use blinkcode_store::{Record, RecordBody, SessionId, Store};

use crate::plan_credits;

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
    // The page of `/context` was asked for then. Now it would lie over the conversation.
    let is_past = |body: &EventBody| {
        matches!(body, EventBody::Context { .. }) || plan_credits::is_old_explanation(body)
    };
    out.retain(|event| !is_past(&event.body));
    leave_open_requests_out(&mut out);
    end_what_was_cut_off(&mut out);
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

/// A program that is killed writes no end. Without one, its last turn, its agents, its loops and the
/// person's own commands would seem to work for ever. A goal rests after any end of the program.
fn end_what_was_cut_off(events: &mut Vec<Event>) {
    let Some((seq, at)) = events.last().map(|last| (last.seq, last.at)) else { return };
    let mut agents = Vec::new();
    let mut own = Vec::new();
    let mut loops = Vec::new();
    let (mut turn, mut goal) = (None, None);
    for event in events.iter() {
        match &event.body {
            EventBody::AgentStarted { id, .. } => agents.push(id.clone()),
            EventBody::AgentFinished { id, .. } => agents.retain(|open| open != id),
            EventBody::OwnStarted { id, .. } => own.push((id.clone(), event.at)),
            EventBody::OwnFinished { id, .. } => own.retain(|(open, _)| open != id),
            EventBody::Goal { goal: open } => goal = Some(open.clone()),
            EventBody::GoalEnded { .. } => goal = None,
            EventBody::Scheduled { schedule } if schedule.when.is_loop() && !loops.contains(&schedule.id) => {
                loops.push(schedule.id.clone());
            }
            EventBody::Unscheduled { id, .. } => loops.retain(|open| open != id),
            EventBody::TurnStarted { turn: number } if event.agent_id.is_none() => {
                turn = Some((*number, event.at));
            }
            EventBody::TurnFinished { .. } if event.agent_id.is_none() => turn = None,
            _ => {}
        }
    }
    let summary = "The program ended before it was done.";
    let ended = |id| EventBody::AgentFinished {
        id,
        ok: false,
        summary: summary.into(),
        cut_off: false,
        stopped: true,
    };
    let ends = agents.into_iter().map(ended);
    let end = turn.map(|(turn, since)| EventBody::TurnFinished {
        turn,
        outcome: TurnOutcome::Interrupted,
        duration_ms: at.saturating_sub(since),
    });
    let own = own.into_iter().map(|(id, since)| EventBody::OwnFinished {
        id,
        how: OwnEnd::Stopped,
        exit_code: None,
        output: String::new(),
        duration_ms: at.saturating_sub(since),
    });
    let closed = || "the program was closed".to_owned();
    let goal = goal.map(|goal| EventBody::GoalEnded {
        goal,
        end: GoalEnd::Stopped,
        reason: closed(),
        proved: false,
    });
    let loops = loops.into_iter().map(|id| EventBody::Unscheduled { id, reason: closed(), by_person: false });
    let ends: Vec<_> = ends
        .chain(own)
        .chain(end)
        .chain(goal)
        .chain(loops)
        .map(|body| Event { seq, at, agent_id: None, body })
        .collect();
    events.extend(ends);
}

fn to_event(record: Record) -> Option<Event> {
    let Record { seq, at, agent_id, body, .. } = record;
    match body {
        RecordBody::Known(body) => Some(Event { seq, at, agent_id, body: *body }),
        // Written by a newer version.
        RecordBody::Unknown(_) => None,
    }
}
