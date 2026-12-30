//! Every event leaves the engine here: numbered, saved, then handed to the front end.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use blinkcode_protocol::{Event, EventBody};
use tokio::sync::Notify;

use crate::{SessionLog, lock};

/// With this many events unread, agents wait before they ask a model for more.
const HIGH_WATER: usize = 1024;

pub(crate) struct Outbox {
    log: Arc<dyn SessionLog>,
    state: Mutex<State>,
    arrived: Notify,
    drained: Notify,
}

#[derive(Default)]
struct State {
    /// The last recorded event: its number and its time.
    last: (u64, u64),
    queue: VecDeque<Event>,
    /// How many events were ever taken out, so that a place in the queue has a fixed number.
    taken: u64,
    /// The unread live event of each agent that the next piece can be added to.
    open: HashMap<Option<String>, u64>,
    reader_gone: bool,
    finished: bool,
}

impl Outbox {
    pub fn new(log: Arc<dyn SessionLog>) -> Self {
        Self { log, state: Mutex::default(), arrived: Notify::new(), drained: Notify::new() }
    }

    /// Returns the number of the event.
    pub fn emit(&self, agent_id: Option<&str>, body: EventBody) -> u64 {
        // Held over the call to the log, so that the file and the front end see one order.
        let mut state = lock(&self.state);
        let agent = agent_id.map(str::to_owned);
        let event = if body.is_recorded() {
            let event = self.log.append(agent_id, body);
            state.last = (event.seq, event.at);
            state.open.remove(&agent);
            event
        } else {
            if state.reader_gone || state.merge(&agent, &body) {
                return state.last.0;
            }
            let place = state.taken + state.queue.len() as u64;
            state.open.insert(agent.clone(), place);
            Event { seq: state.last.0, at: state.last.1, agent_id: agent, body }
        };
        let number = event.seq;
        if !state.reader_gone {
            state.queue.push_back(event);
            drop(state);
            self.arrived.notify_one();
        }
        number
    }

    /// An event the session file has already.
    pub fn pass_on(&self, event: Event) {
        let mut state = lock(&self.state);
        state.last = (event.seq, event.at);
        if !state.reader_gone {
            state.queue.push_back(event);
            drop(state);
            self.arrived.notify_one();
        }
    }

    /// The next event, or `None` once the session has ended and everything was read.
    pub async fn next(&self) -> Option<Event> {
        loop {
            if let Some(event) = self.take() {
                return Some(event);
            }
            if lock(&self.state).finished {
                // An event may have come between the two looks.
                return self.take();
            }
            self.arrived.notified().await;
        }
    }

    pub fn take(&self) -> Option<Event> {
        let mut state = lock(&self.state);
        let event = state.queue.pop_front()?;
        let place = state.taken;
        state.taken += 1;
        if state.open.get(&event.agent_id) == Some(&place) {
            state.open.remove(&event.agent_id);
        }
        if state.queue.len() < HIGH_WATER {
            self.drained.notify_waiters();
        }
        Some(event)
    }

    /// Waits while the reader is far behind. This keeps the queue bounded without losing
    /// anything.
    pub async fn ready(&self) {
        loop {
            let drained = self.drained.notified();
            tokio::pin!(drained);
            drained.as_mut().enable();
            {
                let state = lock(&self.state);
                if state.queue.len() < HIGH_WATER || state.reader_gone {
                    return;
                }
            }
            drained.await;
        }
    }

    /// The number of the last recorded event.
    pub fn last_number(&self) -> u64 {
        lock(&self.state).last.0
    }

    /// Why the session can't be saved at the moment.
    pub fn storage_error(&self) -> Option<String> {
        self.log.unsaved()
    }

    pub fn finish(&self) {
        lock(&self.state).finished = true;
        self.arrived.notify_one();
    }

    pub fn reader_gone(&self) {
        let mut state = lock(&self.state);
        state.reader_gone = true;
        state.queue.clear();
        state.open.clear();
        drop(state);
        self.drained.notify_waiters();
    }
}

impl State {
    fn merge(&mut self, agent: &Option<String>, body: &EventBody) -> bool {
        let Some(place) = self.open.get(agent) else { return false };
        let index = (place - self.taken) as usize;
        self.queue.get_mut(index).is_some_and(|event| append(&mut event.body, body))
    }
}

/// Adds a live piece to one of the same kind. False when they don't belong together.
fn append(last: &mut EventBody, next: &EventBody) -> bool {
    match (last, next) {
        (EventBody::TextDelta { text }, EventBody::TextDelta { text: more })
        | (EventBody::ReasoningDelta { text }, EventBody::ReasoningDelta { text: more }) => {
            text.push_str(more);
            true
        }
        (
            EventBody::ToolCallDelta { call_id, arguments, .. },
            EventBody::ToolCallDelta { call_id: other, arguments: more, .. },
        ) if call_id == other => {
            arguments.push_str(more);
            true
        }
        (
            EventBody::ToolOutputDelta { call_id, text },
            EventBody::ToolOutputDelta { call_id: other, text: more },
        ) if call_id == other => {
            text.push_str(more);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Unrecorded;

    fn outbox() -> Outbox {
        Outbox::new(Arc::new(Unrecorded::default()))
    }

    fn text(text: &str) -> EventBody {
        EventBody::TextDelta { text: text.into() }
    }

    fn notice(text: &str) -> EventBody {
        EventBody::Notice { text: text.into() }
    }

    /// MODEL-019, MODEL-317: pieces of many agents merge, and never into another agent's.
    #[tokio::test]
    async fn unread_pieces_of_one_agent_become_one_event() {
        let outbox = outbox();
        for _ in 0..10_000 {
            outbox.emit(None, text("a"));
            outbox.emit(Some("x"), text("b"));
        }
        outbox.emit(None, notice("n"));
        outbox.emit(None, text("c"));
        outbox.finish();
        let mut seen = Vec::new();
        while let Some(event) = outbox.next().await {
            seen.push((event.seq, event.agent_id, event.body));
        }
        assert_eq!(
            seen,
            [
                (0, None, text(&"a".repeat(10_000))),
                (0, Some("x".into()), text(&"b".repeat(10_000))),
                (1, None, notice("n")),
                (1, None, text("c")),
            ]
        );
    }

    #[tokio::test]
    async fn a_piece_that_was_read_is_never_added_to() {
        let outbox = outbox();
        outbox.emit(None, text("a"));
        assert_eq!(outbox.next().await.unwrap().body, text("a"));
        outbox.emit(None, text("b"));
        assert_eq!(outbox.next().await.unwrap().body, text("b"));
    }

    /// MODEL-304: a slow reader holds the agents back instead of losing events.
    #[tokio::test]
    async fn agents_wait_for_a_slow_reader() {
        let outbox = Arc::new(outbox());
        for _ in 0..HIGH_WATER {
            outbox.emit(None, notice("n"));
        }
        let waiting = tokio::spawn({
            let outbox = Arc::clone(&outbox);
            async move { outbox.ready().await }
        });
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        outbox.next().await.unwrap();
        waiting.await.unwrap();
    }
}
