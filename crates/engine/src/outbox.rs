//! Every event leaves the engine here: numbered, saved, then handed to the front end.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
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
    seq: u64,
    queue: VecDeque<Event>,
    /// How many events were ever taken out, so that a place in the queue has a fixed number.
    taken: u64,
    /// The unread live event of each agent that the next piece can be added to.
    open: HashMap<Option<String>, u64>,
    /// Events the log refused, oldest first.
    unsaved: VecDeque<Event>,
    storage_error: Option<String>,
    reader_gone: bool,
    finished: bool,
}

impl Outbox {
    /// `last_seq` is the number of the last event already in the session file.
    pub fn new(log: Arc<dyn SessionLog>, last_seq: u64) -> Self {
        Self {
            log,
            state: Mutex::new(State { seq: last_seq, ..State::default() }),
            arrived: Notify::new(),
            drained: Notify::new(),
        }
    }

    pub fn emit(&self, agent_id: Option<&str>, body: EventBody) {
        let mut state = lock(&self.state);
        let agent = agent_id.map(str::to_owned);
        if body.is_recorded() {
            state.seq += 1;
            state.open.remove(&agent);
        } else if state.reader_gone || state.merge(&agent, &body) {
            return;
        }
        let event = Event { seq: state.seq, at: now_ms(), agent_id: agent, body };
        if event.body.is_recorded() {
            state.save(&*self.log, &event);
        }
        if state.reader_gone {
            return;
        }
        if !event.body.is_recorded() {
            let place = state.taken + state.queue.len() as u64;
            state.open.insert(event.agent_id.clone(), place);
        }
        state.queue.push_back(event);
        drop(state);
        self.arrived.notify_one();
    }

    /// The next event, or `None` once the session has ended and everything was read.
    pub async fn next(&self) -> Option<Event> {
        loop {
            {
                let mut state = lock(&self.state);
                if let Some(event) = state.queue.pop_front() {
                    let place = state.taken;
                    state.taken += 1;
                    if state.open.get(&event.agent_id) == Some(&place) {
                        state.open.remove(&event.agent_id);
                    }
                    if state.queue.len() < HIGH_WATER {
                        self.drained.notify_waiters();
                    }
                    return Some(event);
                }
                if state.finished {
                    return None;
                }
            }
            self.arrived.notified().await;
        }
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

    /// Why the session can't be saved at the moment, after trying once more.
    pub fn storage_error(&self) -> Option<String> {
        let mut state = lock(&self.state);
        state.flush(&*self.log);
        state.storage_error.clone()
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

    fn save(&mut self, log: &dyn SessionLog, event: &Event) {
        self.unsaved.push_back(event.clone());
        self.flush(log);
    }

    fn flush(&mut self, log: &dyn SessionLog) {
        while let Some(event) = self.unsaved.front() {
            if let Err(error) = log.append(event) {
                self.storage_error = Some(error);
                return;
            }
            self.unsaved.pop_front();
        }
        self.storage_error = None;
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

pub(crate) fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Disk {
        full: Mutex<bool>,
        lines: Mutex<Vec<u64>>,
    }

    impl SessionLog for Disk {
        fn append(&self, event: &Event) -> Result<(), String> {
            if *lock(&self.full) {
                return Err("no space left on the disk".into());
            }
            lock(&self.lines).push(event.seq);
            Ok(())
        }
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
        let outbox = Outbox::new(Arc::new(Disk::default()), 0);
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
        let outbox = Outbox::new(Arc::new(Disk::default()), 0);
        outbox.emit(None, text("a"));
        assert_eq!(outbox.next().await.unwrap().body, text("a"));
        outbox.emit(None, text("b"));
        assert_eq!(outbox.next().await.unwrap().body, text("b"));
    }

    /// MODEL-325: nothing is lost while the disk is full, and the order stays.
    #[test]
    fn events_wait_for_a_full_disk() {
        let disk = Arc::new(Disk::default());
        let outbox = Outbox::new(disk.clone(), 41);
        *lock(&disk.full) = true;
        outbox.emit(None, notice("a"));
        outbox.emit(None, text("live"));
        outbox.emit(None, notice("b"));
        assert_eq!(outbox.storage_error().as_deref(), Some("no space left on the disk"));
        *lock(&disk.full) = false;
        assert_eq!(outbox.storage_error(), None);
        assert_eq!(*lock(&disk.lines), [42, 43]);
    }

    /// MODEL-304: a slow reader holds the agents back instead of losing events.
    #[tokio::test]
    async fn agents_wait_for_a_slow_reader() {
        let outbox = Arc::new(Outbox::new(Arc::new(Disk::default()), 0));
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
