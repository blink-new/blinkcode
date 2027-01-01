//! What was said before, when an earlier session goes on.

use std::collections::{HashMap, HashSet};

use blinkcode_config::Paths;
use blinkcode_protocol::{Event, EventBody, GoalEnd, OwnEnd, Part, Role, ToolContent, event::TurnOutcome};
use blinkcode_store::{LongText, Record, RecordBody, SessionId, SessionReader, Store};
use blinkcode_tui::Unread;

use crate::plan_credits;

/// Read this many records at a time.
const PIECE: usize = 2_000;
/// So many of the newest long outputs are there in full. Of those before them the beginning has to do, or a long
/// session would open slowly.
const WHOLE: usize = 200;

/// Long texts that stay in the file: the event and the part of its message, and where they are.
type Left = HashMap<(u64, usize), LongText>;

/// The session as its file has it, for somebody who gets all of it. What can't be read is left out: the engine has
/// already taken the session, and this is only for the eyes.
pub fn events(session_id: &str) -> Vec<Event> {
    read(session_id, false).0
}

/// The same for the screen. Of long thoughts, and of what other agents wrote, it gets the beginning. The rest waits
/// in the file until somebody looks at it.
pub fn for_the_screen(session_id: &str) -> (Vec<Event>, Option<Unread>) {
    read(session_id, true)
}

fn read(session_id: &str, leaves_some: bool) -> (Vec<Event>, Option<Unread>) {
    let read = || {
        let paths = Paths::from_env().ok()?;
        let id = session_id.parse::<SessionId>().ok()?;
        let store = Store::open(&paths.data).ok()?;
        Some((store.read(&id).ok()?, store.summary(&id).ok()?.title))
    };
    let Some((reader, title)) = read() else { return Default::default() };
    let mut left = Left::new();
    let mut out = all(&reader, leaves_some.then_some(&mut left));
    leave_out_what_was_given_back(&mut out, reader.copied());
    say_where_the_copy_ends(&mut out, reader.copied(), &title);
    // The page of `/context` was asked for then. Now it would lie over the conversation.
    let is_past = |body: &EventBody| {
        matches!(body, EventBody::Context { .. }) || plan_credits::is_old_explanation(body)
    };
    out.retain(|event| !is_past(&event.body));
    leave_open_requests_out(&mut out);
    end_what_was_cut_off(&mut out, reader.copied());
    let unread = (!left.is_empty()).then(|| {
        let parts = left.keys().copied().collect();
        Unread::new(parts, move |event, part| {
            let Some(long) = left.get(&(event, part)) else { return Err(String::new()) };
            reader.long_text(long, 0..long.bytes).map_err(|_| left_out(long.bytes))
        })
    });
    (out, unread)
}

/// Every event of the file that this version knows, in their order.
fn all(reader: &SessionReader, mut left: Option<&mut Left>) -> Vec<Event> {
    let mut out = Vec::with_capacity(reader.len());
    let mut whole = WHOLE;
    // From the end, because the newest outputs are there in full. All records at once would take as much memory again
    // as what stays of them.
    for to in (1..=reader.len()).rev().step_by(PIECE) {
        let mut records = reader.records(to.saturating_sub(PIECE)..to).unwrap_or_default();
        for record in &mut records {
            bring_words_back(reader, record, left.as_deref_mut());
        }
        bring_outputs_back(reader, &mut records, &mut whole);
        out.extend(records.into_iter().rev().filter_map(to_event));
    }
    out.reverse();
    out
}

/// The file has only the beginning of a long text in its place. What somebody said or was told is there in full,
/// however old it is: it is read, searched and copied, a prompt can be sent again, and its last line tells whose
/// words it holds. What only few will ever look at is `left` where it is.
fn bring_words_back(reader: &SessionReader, record: &mut Record, mut left: Option<&mut Left>) {
    let RecordBody::Known(body) = &mut record.body else { return };
    for long in &record.long {
        let text = match &mut **body {
            EventBody::MessageAdded { message } if matches!(message.role, Role::User | Role::Assistant) => {
                let number = long.at.strip_prefix("/message/parts/").and_then(|at| at.strip_suffix("/text"));
                let Some(at) = number.and_then(|at| at.parse().ok()) else { continue };
                let is_of_an_agent = record.agent_id.is_some() && message.role == Role::Assistant;
                let (text, is_seldom_read) = match message.parts.get_mut(at) {
                    Some(Part::Text { text }) => (text, is_of_an_agent),
                    Some(Part::Reasoning { text, .. }) => (text, true),
                    _ => continue,
                };
                if let Some(left) = left.as_deref_mut().filter(|_| is_seldom_read) {
                    left.insert((record.seq, at), long.clone());
                    continue;
                }
                text
            }
            EventBody::PlanProposed { plan, .. } if long.at == "/plan" => plan,
            EventBody::PlanAnswered { plan: Some(plan), .. } if long.at == "/plan" => plan,
            _ => return,
        };
        match reader.long_text(long, 0..long.bytes) {
            Ok(whole) => *text = whole,
            Err(_) => text.push_str(&left_out(long.bytes)),
        }
    }
}

fn left_out(bytes: u64) -> String {
    let kilobytes = bytes.div_ceil(1_000);
    format!("\n[… the rest of {kilobytes} KB left out here. The session's file has it. …]")
}

/// What a command printed is read at its end. Of so many it is still brought back.
fn bring_outputs_back(reader: &SessionReader, records: &mut [Record], left: &mut usize) {
    let is_output = |record: &Record| {
        let RecordBody::Known(body) = &record.body else { return false };
        matches!(**body, EventBody::ToolFinished { .. } | EventBody::OwnFinished { .. })
    };
    let long = records.iter_mut().rev().filter(|record| !record.long.is_empty() && is_output(record));
    for record in long {
        match (*left > 0).then(|| reader.whole(record).ok()).flatten() {
            Some(whole) => *record = whole,
            None => say_what_is_missing(record),
        }
        *left = left.saturating_sub(1);
    }
}

/// So that nobody takes the beginning for the end.
fn say_what_is_missing(record: &mut Record) {
    let is_text = |at: &str| at == "/output" || at.starts_with("/result/content/");
    let bytes: u64 = record.long.iter().filter(|long| is_text(&long.at)).map(|long| long.bytes).sum();
    let RecordBody::Known(body) = &mut record.body else { return };
    let (text, display) = match &mut **body {
        EventBody::OwnFinished { output, display, .. } => (Some(output), display),
        EventBody::ToolFinished { result, display, .. } => {
            let texts = result.content.iter_mut().rev().find_map(|content| match content {
                ToolContent::Text { text } => Some(text),
                ToolContent::Image { .. } => None,
            });
            (texts, display)
        }
        _ => return,
    };
    if let (Some(text), 1..) = (text, bytes) {
        let sign = left_out(bytes);
        // A text that grows by itself takes twice its length, and here are thousands.
        text.reserve_exact(sign.len());
        text.push_str(&sign);
        // It told where in the whole text something is missing.
        if let Some(display) = display.as_mut().and_then(|display| display.as_object_mut()) {
            display.remove("left_out");
        }
    }
}

/// A prompt that came back into the line was sent again, or changed, or deleted. Only when nothing was sent
/// after it does it still wait for somebody. In a copy the line has what the person left in it.
fn leave_out_what_was_given_back(events: &mut Vec<Event>, copied: u64) {
    let is_sent = |event: &Event| {
        let is_sent = match &event.body {
            EventBody::MessageAdded { message } => message.role == Role::User,
            EventBody::OwnStarted { .. } => true,
            _ => false,
        };
        is_sent && event.agent_id.is_none()
    };
    let last = events.iter().rfind(|event| is_sent(event)).map_or(0, |event| event.seq).max(copied);
    events.retain(|event| !matches!(event.body, EventBody::PromptsReturned { .. }) || event.seq > last);
}

/// The screen counts what a session used. In a copy that begins after the last event of the other one.
fn say_where_the_copy_ends(events: &mut Vec<Event>, last: u64, title: &str) {
    let end = events.partition_point(|event| event.seq <= last);
    let start = events[..end].iter().find(|event| matches!(event.body, EventBody::SessionStarted { .. }));
    let Some(mut start) = start.cloned() else { return };
    if let EventBody::SessionStarted { session_id, forked_from, .. } = &mut start.body {
        *forked_from = Some(session_id.clone());
    }
    (start.seq, start.at) = (last, events[end - 1].at);
    let text = format!("This is a copy, called “{title}”. The original session stays as it is");
    let note = Event { body: EventBody::Notice { text }, ..start.clone() };
    events.splice(end..end, [start, note]);
}

/// The program ended while something waited for the person. Nobody listens to an answer now. A plan can still be
/// read, so it stays, as one that nobody approved.
fn leave_open_requests_out(events: &mut Vec<Event>) {
    let mut answered = HashSet::new();
    let mut kept = Vec::with_capacity(events.len());
    // From the end, because each start of the program counts its requests from the beginning.
    for event in std::mem::take(events).into_iter().rev() {
        match &event.body {
            EventBody::PermissionResolved { request_id, .. }
            | EventBody::QuestionAnswered { request_id, .. }
            | EventBody::PlanAnswered { request_id, .. }
            | EventBody::SecretAnswered { request_id, .. } => drop(answered.insert(request_id.clone())),
            EventBody::PermissionRequested { request_id, .. }
            | EventBody::QuestionAsked { request_id, .. }
            | EventBody::SecretRequested { request_id, .. }
                if !answered.remove(request_id) =>
            {
                continue;
            }
            EventBody::PlanProposed { request_id, .. } if !answered.remove(request_id) => {
                let (request_id, agent_id) = (request_id.clone(), event.agent_id.clone());
                let body = EventBody::PlanAnswered { request_id, approved: false, plan: None };
                kept.push(Event { seq: event.seq, at: event.at, agent_id, body });
            }
            _ => {}
        }
        kept.push(event);
    }
    kept.reverse();
    *events = kept;
}

/// A program that is killed writes no end. Without one, its last turn, its agents, its loops and the
/// person's own commands would seem to work for ever. A goal rests after any end of the program. Up to `copied` it is
/// the work of another session, which may go on with it in another window, so nobody stopped it.
fn end_what_was_cut_off(events: &mut Vec<Event>, copied: u64) {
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
            EventBody::Goal { goal: open, .. } => goal = Some(open.clone()),
            EventBody::GoalEnded { .. } => goal = None,
            EventBody::Scheduled { schedule } if schedule.when.is_loop() && !loops.contains(&schedule.id) => {
                loops.push(schedule.id.clone());
            }
            EventBody::Unscheduled { id, .. } => loops.retain(|open| open != id),
            EventBody::TurnStarted { turn: number } if event.agent_id.is_none() => {
                turn = Some((*number, event.at, event.seq));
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
    let end = turn.map(|(turn, since, began)| EventBody::TurnFinished {
        turn,
        outcome: if began <= copied { TurnOutcome::Done } else { TurnOutcome::Interrupted },
        duration_ms: at.saturating_sub(since),
    });
    let own = own.into_iter().map(|(id, since)| EventBody::OwnFinished {
        id,
        how: OwnEnd::Stopped,
        exit_code: None,
        output: String::new(),
        duration_ms: at.saturating_sub(since),
        display: None,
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

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use blinkcode_store::LongText;
    use serde_json::json;

    use super::*;

    /// Killed twice while something waited, with the same numbers of requests: what has no answer of its own is open.
    #[test]
    fn what_waited_in_an_earlier_run_is_not_open_for_ever() {
        let bodies = [
            json!({"type": "plan_proposed", "request_id": "1", "plan": "first"}),
            json!({"type": "plan_proposed", "request_id": "1", "plan": "second"}),
            json!({"type": "plan_answered", "request_id": "1", "approved": true}),
            json!({"type": "question_asked", "request_id": "2", "questions": []}),
            json!({"type": "question_asked", "request_id": "2", "questions": []}),
            json!({"type": "question_answered", "request_id": "2", "answers": []}),
            json!({"type": "secret_requested", "request_id": "3", "name": "A", "label": "", "why": "", "keep": []}),
            json!({"type": "secret_requested", "request_id": "3", "name": "B", "label": "", "why": "", "keep": []}),
            json!({"type": "secret_answered", "request_id": "3", "name": "B", "given": true}),
        ];
        let mut events: Vec<Event> = bodies
            .into_iter()
            .map(|body| Event { seq: 1, at: 1, agent_id: None, body: serde_json::from_value(body).unwrap() })
            .collect();
        leave_open_requests_out(&mut events);
        let left: Vec<String> = events
            .iter()
            .map(|event| match &event.body {
                EventBody::PlanProposed { plan, .. } => plan.clone(),
                EventBody::PlanAnswered { approved, .. } => format!("approved: {approved}"),
                EventBody::QuestionAsked { .. } => "asked".into(),
                EventBody::QuestionAnswered { .. } => "answered".into(),
                EventBody::SecretRequested { name, .. } => format!("needs {name}"),
                EventBody::SecretAnswered { name, .. } => format!("has {name}"),
                other => panic!("{other:?}"),
            })
            .collect();
        let plans = ["first", "approved: false", "second", "approved: true"];
        assert_eq!(left, [&plans[..], &["asked", "answered", "needs B", "has B"]].concat());
    }

    /// It is read from the end and a piece at a time, which nobody may see: every event is there, in its order, and the
    /// newest outputs are whole, wherever a piece ends.
    #[test]
    fn a_long_session_is_read_in_pieces() {
        let home = tempfile::tempdir().unwrap();
        let store = Store::open(home.path().join("data")).unwrap();
        let new = blinkcode_store::NewSession { cwd: home.path().to_owned(), id: None, title: None };
        let session = store.create(new).unwrap();
        let outputs = WHOLE + 5;
        for number in 0..2 * PIECE + 100 {
            let body = match number % 20 {
                0 if number / 20 < outputs => json!({"type": "own_finished", "id": "own", "how": "ended",
                    "output": format!("{}the end", "a line\n".repeat(2_000)), "duration_ms": 1}),
                _ => json!({"type": "notice", "text": number.to_string()}),
            };
            let saved = session.append(None, serde_json::from_value(body).unwrap()).unwrap();
            assert_eq!(saved.unsaved, None);
        }
        let reader = store.read(session.id()).unwrap();
        let events = all(&reader, None);
        assert_eq!(events.len(), reader.len());
        assert!(events.is_sorted_by(|one, next| one.seq < next.seq));
        let is_whole = events.iter().filter_map(|event| match &event.body {
            EventBody::OwnFinished { output, .. } => Some(output.ends_with("the end")),
            _ => None,
        });
        let is_whole: Vec<bool> = is_whole.collect();
        assert_eq!(is_whole.len(), outputs);
        assert!(is_whole.iter().enumerate().all(|(at, is_whole)| *is_whole == (at >= 5)), "{is_whole:?}");
    }

    #[test]
    fn the_beginning_of_an_old_output_says_that_it_is_one() {
        let body: EventBody = serde_json::from_value(json!({
            "type": "own_finished", "id": "own1", "how": "ended", "output": "1\n2\n3", "duration_ms": 1,
            "display": {"left_out": {"lines": 9, "after": 4}, "file": "/out/a.txt"},
        }))
        .unwrap();
        let long = vec![LongText { at: "/output".into(), bytes: 29_100, offset: 0 }];
        let mut record =
            Record { seq: 1, at: 1, agent_id: None, body: RecordBody::Known(Box::new(body)), long };
        say_what_is_missing(&mut record);
        let RecordBody::Known(body) = record.body else { panic!() };
        let EventBody::OwnFinished { output, display, .. } = *body else { panic!() };
        assert!(output.starts_with("1\n2\n3\n[… the rest of 30 KB left out here."), "{output}");
        assert_eq!(display.unwrap(), json!({"file": "/out/a.txt"}));
    }
}
