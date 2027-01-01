//! Several readers of one session.
//!
//! Recorded events stand in the session file, so whoever joins reads them there. Pieces of an answer
//! or of a command's output are never recorded. They are kept here, joined, until the whole is.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use blinkcode_protocol::{Event, EventBody};
use tokio::sync::mpsc;

/// With so many events unread, a reader is let go. It reads on from the file and joins again, so it
/// holds up neither the session nor the other readers.
const UNREAD: usize = 4_096;
/// Bytes of one command's output kept for whoever joins. The end is what they want to see.
const OUTPUT: usize = 64 * 1024;

#[derive(Default)]
pub struct Audience {
    state: Mutex<State>,
    is_over: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    /// The number of the last recorded event that was told.
    last: u64,
    pieces: Pieces,
    /// What waits for an answer, by its `request_id`.
    questions: BTreeMap<String, Question>,
    readers: Vec<mpsc::Sender<Event>>,
}

/// Something that waits for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub agent: Option<String>,
    /// The rule that "always allow" would add, for a permission.
    pub rule: Option<String>,
}

/// Which pieces belong together: the agent, the kind, and the call or its place in the answer.
type Of = (Option<String>, Kind, String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Reasoning,
    Text,
    Call,
    Output,
}

/// What a reader begins with. Recorded events up to `upto` are in the session file, those after it
/// come over `events`, and none is in both or in neither.
pub struct Joined {
    pub upto: u64,
    /// The answers and outputs that are on their way, as far as they have come.
    pub pieces: Vec<Event>,
    /// Ends when the session does, or when this reader was too slow: then join again.
    pub events: mpsc::Receiver<Event>,
    is_over: Arc<AtomicBool>,
}

impl Joined {
    /// Whether the session is over, once `events` has ended. Otherwise this reader was too slow.
    pub fn was_last(&self) -> bool {
        self.is_over.load(Ordering::Acquire)
    }
}

impl Audience {
    /// For a session whose file goes up to the event `last` already.
    pub fn after(last: u64) -> Self {
        let audience = Self::default();
        audience.state().last = last;
        audience
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Passes an event of the session on to all who read. Never waits for any of them.
    pub fn tell(&self, event: &Event) {
        let mut state = self.state();
        if event.body.is_recorded() {
            state.last = state.last.max(event.seq);
            state.pieces.forget(event);
            state.follow_questions(event);
        } else {
            state.pieces.keep(event);
        }
        // One that is gone or too slow is let go.
        state.readers.retain(|reader| reader.try_send(event.clone()).is_ok());
    }

    pub fn join(&self) -> Joined {
        let (reader, events) = mpsc::channel(UNREAD);
        let mut state = self.state();
        if !self.is_over.load(Ordering::Acquire) {
            state.readers.push(reader);
        }
        let pieces = state.pieces.0.values().cloned().collect();
        Joined { upto: state.last, pieces, events, is_over: Arc::clone(&self.is_over) }
    }

    /// What waits for an answer under this name, if it still does.
    pub fn question(&self, request_id: &str) -> Option<Question> {
        self.state().questions.get(request_id).cloned()
    }

    /// Whether the session waits for the person.
    pub fn is_asked(&self) -> bool {
        !self.state().questions.is_empty()
    }

    /// How many read right now, as far as the last event showed.
    pub fn readers(&self) -> usize {
        self.state().readers.iter().filter(|reader| !reader.is_closed()).count()
    }

    /// The session is over. What was told already still arrives.
    pub fn end(&self) {
        let mut state = self.state();
        self.is_over.store(true, Ordering::Release);
        state.readers.clear();
    }
}

impl State {
    fn follow_questions(&mut self, event: &Event) {
        let mut ask = |request_id: &String, rule: &Option<String>| {
            let question = Question { agent: event.agent_id.clone(), rule: rule.clone() };
            self.questions.insert(request_id.clone(), question);
        };
        match &event.body {
            EventBody::PermissionRequested { request_id, suggested_rule, .. } => {
                ask(request_id, suggested_rule);
            }
            EventBody::QuestionAsked { request_id, .. } | EventBody::PlanProposed { request_id, .. } => {
                ask(request_id, &None);
            }
            EventBody::PermissionResolved { request_id, .. }
            | EventBody::QuestionAnswered { request_id, .. }
            | EventBody::PlanAnswered { request_id, .. } => {
                self.questions.remove(request_id);
            }
            // An interrupt takes them back without an answer.
            EventBody::TurnFinished { .. } => {
                self.questions.retain(|_, question| question.agent != event.agent_id);
            }
            _ => {}
        }
    }
}

/// The unrecorded beginnings of what is on its way, each joined to one.
#[derive(Debug, Default, Clone)]
pub(crate) struct Pieces(BTreeMap<Of, Event>);

impl Pieces {
    pub fn keep(&mut self, event: &Event) {
        let Some((kind, part)) = part(&event.body) else { return };
        let of = (event.agent_id.clone(), kind, part);
        match self.0.get_mut(&of) {
            None => drop(self.0.insert(of, event.clone())),
            Some(known) => {
                known.at = event.at;
                add(&mut known.body, &event.body);
            }
        }
    }

    /// The whole is recorded now, or will never be.
    pub fn forget(&mut self, event: &Event) {
        let is_over = |kind: Kind, part: &str| match &event.body {
            EventBody::MessageAdded { .. } | EventBody::Retrying { .. } => kind != Kind::Output,
            EventBody::ToolFinished { call_id, .. } => kind == Kind::Output && part == call_id,
            EventBody::TurnFinished { .. } => true,
            _ => false,
        };
        self.0.retain(|(agent, kind, part), _| *agent != event.agent_id || !is_over(*kind, part));
    }

    /// What of this piece is new to somebody who has these. A piece that joins all there is so far comes first after
    /// each joining. `None` when nothing is.
    pub fn rest_of(&mut self, event: Event) -> Option<Event> {
        let known =
            part(&event.body).and_then(|(kind, part)| self.0.remove(&(event.agent_id.clone(), kind, part)));
        let Some(mut known) = known else { return Some(event) };
        let mut event = event;
        let (Some(has), Some(all)) = (text_of(&mut known.body), text_of(&mut event.body)) else {
            return Some(event);
        };
        // Of a long output only the end is there.
        let mut from = has.len().saturating_sub(256);
        while !has.is_char_boundary(from) {
            from += 1;
        }
        let rest = match all.strip_prefix(has.as_str()) {
            Some(rest) => rest.to_owned(),
            None => all
                .rfind(&has[from..])
                .map_or_else(|| all.clone(), |at| all[at + has.len() - from..].to_owned()),
        };
        *all = rest;
        (!all.is_empty()).then_some(event)
    }
}

fn part(body: &EventBody) -> Option<(Kind, String)> {
    match body {
        EventBody::TextDelta { .. } => Some((Kind::Text, String::new())),
        EventBody::ReasoningDelta { .. } => Some((Kind::Reasoning, String::new())),
        EventBody::ToolCallDelta { call_id, .. } => Some((Kind::Call, call_id.clone())),
        EventBody::ToolOutputDelta { call_id, .. } => Some((Kind::Output, call_id.clone())),
        _ => None,
    }
}

fn text_of(body: &mut EventBody) -> Option<&mut String> {
    match body {
        EventBody::TextDelta { text }
        | EventBody::ReasoningDelta { text }
        | EventBody::ToolOutputDelta { text, .. }
        | EventBody::ToolCallDelta { arguments: text, .. } => Some(text),
        _ => None,
    }
}

fn add(known: &mut EventBody, more: &EventBody) {
    match (known, more) {
        (EventBody::TextDelta { text }, EventBody::TextDelta { text: more })
        | (EventBody::ReasoningDelta { text }, EventBody::ReasoningDelta { text: more }) => {
            text.push_str(more)
        }
        (EventBody::ToolOutputDelta { text, .. }, EventBody::ToolOutputDelta { text: more, .. }) => {
            text.push_str(more);
            if text.len() > 2 * OUTPUT {
                let mut cut = text.len() - OUTPUT;
                while !text.is_char_boundary(cut) {
                    cut += 1;
                }
                text.drain(..cut);
            }
        }
        (EventBody::ToolCallDelta { arguments, .. }, EventBody::ToolCallDelta { arguments: more, .. }) => {
            arguments.push_str(more);
        }
        // Pieces of one kind stand under one key.
        _ => {}
    }
}
