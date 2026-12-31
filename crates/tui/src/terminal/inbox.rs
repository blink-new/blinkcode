//! Everything the screen reacts to arrives here: events, keys, signals.
//!
//! Text that comes faster than it can be drawn is joined, so the queue stays short however
//! fast a model writes or a command prints.

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::{Duration, Instant},
};

use blinkcode_protocol::{Event, EventBody};

use super::clipboard::Copied;
use crate::{
    app::Look,
    attach::Dropped,
    beside::Beside,
    changes::Since,
    commands::{Choice, CustomCommand, SessionReply},
    history::Earlier,
    own_theme::ThemeFile,
    servers::Server,
    trust::{HeldBack, Trusted},
};

/// Of what a running command prints, only the end is shown; its result has the whole.
const MAX_LIVE_OUTPUT: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Resized,
    Suspend,
    Continued,
    Signal(i32),
    /// The last frame has been written.
    Written,
    /// There is no terminal any more.
    Gone,
    /// Files for the list that asked. Later answers to the same question aren't the first.
    Found {
        asked: u64,
        files: Vec<String>,
        is_first: bool,
    },
    /// The name of the session in the files.
    Named(String),
    Stored(Vec<Beside>),
    Themes(Vec<ThemeFile>),
    /// For the model, from the person.
    Words(String),
    Output {
        title: String,
        output: Result<String, String>,
    },
    Sessions {
        asked: u64,
        sessions: Vec<Choice>,
    },
    /// Earlier prompts have been read.
    History(Earlier),
    Paths {
        asked: u64,
        paths: Vec<String>,
    },
    Models(Vec<Choice>),
    Look(Look),
    StatusLine(String),
    Commands(Vec<CustomCommand>),
    Servers(Vec<Server>),
    /// Text from the clipboard, as if the terminal had pasted it.
    Pasted(String),
    /// The person's own keys, and what to say about it.
    Shortcuts(String, Option<String>),
    Changes {
        since: Since,
        found: Result<String, String>,
    },
    /// The change that a question asks about.
    Preview {
        request_id: String,
        path: String,
        change: String,
    },
    Status(Vec<(String, String)>),
    /// What the project would run, and may not yet.
    Held(HeldBack),
    WithoutSandbox,
    /// What a yes to some of it did, or why it did nothing.
    Trusted(Result<Trusted, String>),
    /// What came of something about the session as a whole.
    Session(Result<SessionReply, String>),
    Copied {
        what: String,
        how: Copied,
    },
    /// For the terminal itself, such as text for its clipboard.
    Codes(Vec<u8>),
    /// Something happened that the person should know.
    Said(String),
    /// What dropped files turned out to be, or `None` when they don't exist.
    Dropped {
        text: String,
        files: Option<Vec<Dropped>>,
    },
}

#[derive(Debug, Default)]
pub struct Batch {
    pub bytes: Vec<Vec<u8>>,
    pub system: Vec<Message>,
    pub events: VecDeque<Event>,
    /// Lines from a person who doesn't use the full screen.
    pub lines: Vec<String>,
    /// The engine will send nothing more. Said once.
    pub closed: bool,
    /// Whoever waits here will look at the events at a time of their own.
    collects: bool,
}

/// What waits for each session, in the order in which they were opened.
struct Shared {
    batches: Mutex<Vec<Batch>>,
    changed: Condvar,
}

/// The way in for events of one session. Clones lead to the same one, and all sessions of a
/// window wake the same screen.
#[derive(Clone)]
pub struct Inbox {
    shared: Arc<Shared>,
    session: usize,
}

impl Default for Inbox {
    fn default() -> Self {
        let shared = Shared { batches: Mutex::new(vec![Batch::default()]), changed: Condvar::new() };
        Self { shared: Arc::new(shared), session: 0 }
    }
}

impl Inbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// For one more session in the same window.
    pub(super) fn beside(&self) -> Self {
        let mut batches = self.shared.batches.lock().unwrap_or_else(PoisonError::into_inner);
        let collects = batches[0].collects;
        batches.push(Batch { collects, ..Batch::default() });
        Self { shared: Arc::clone(&self.shared), session: batches.len() - 1 }
    }

    /// Its place among the sessions of the window.
    pub(super) fn number(&self) -> usize {
        self.session
    }

    /// Hand an event to the screen. Never waits.
    pub fn send(&self, event: Event) {
        let collects = self.with(|batch| {
            if let Some(last) = batch.events.back_mut()
                && last.agent_id == event.agent_id
                && join(&mut last.body, &event.body)
            {
                (last.seq, last.at) = (event.seq, event.at);
            } else {
                batch.events.push_back(event);
            }
            batch.collects
        });
        // While text streams in, being woken for each word would cost more than drawing them.
        if !collects {
            self.shared.changed.notify_one();
        }
    }

    /// Nothing more will come: the screen may close.
    pub fn close(&self) {
        self.with(|batch| batch.closed = true);
        self.shared.changed.notify_one();
    }

    /// The session has this name in the files.
    pub fn named(&self, id: String) {
        self.system(Message::Named(id));
    }

    /// The settings have been read.
    pub fn look(&self, look: Look) {
        self.system(Message::Look(look));
    }

    /// All servers of the session. Send them again whenever one of them has changed.
    pub fn servers(&self, servers: Vec<Server>) {
        self.system(Message::Servers(servers));
    }

    /// Something the person should know, shown for a moment.
    pub fn say(&self, text: String) {
        self.system(Message::Said(text));
    }

    /// The change that the question `request_id` asks about, as a unified diff. Best sent before
    /// the question itself.
    pub fn preview(&self, request_id: String, path: String, change: String) {
        self.system(Message::Preview { request_id, path, change });
    }

    /// The person's own commands and skills, for the list after `/`.
    pub fn commands(&self, commands: Vec<CustomCommand>) {
        self.system(Message::Commands(commands));
    }

    /// What the person's own status command printed, colors and links included.
    pub fn status_line(&self, text: String) {
        self.system(Message::StatusLine(text));
    }

    /// The project would run these. They stay off until the person says yes.
    pub fn hold(&self, held: HeldBack) {
        self.system(Message::Held(held));
    }

    /// Commands run without walls in this session.
    pub fn without_sandbox(&self) {
        self.system(Message::WithoutSandbox);
    }

    pub fn line(&self, line: String) {
        self.with(|batch| batch.lines.push(line));
        self.shared.changed.notify_one();
    }

    /// The input has ended, and with it the program.
    pub fn no_more_lines(&self) {
        self.close();
    }

    /// Events and lines, at the latest after `wait`.
    pub fn take_plain(&self, wait: Duration) -> Batch {
        self.take(Some(wait), false)
    }

    pub(super) fn bytes(&self, bytes: &[u8]) {
        self.with(|batch| batch.bytes.push(bytes.to_vec()));
        self.shared.changed.notify_one();
    }

    pub(super) fn system(&self, message: Message) {
        self.with(|batch| batch.system.push(message));
        self.shared.changed.notify_one();
    }

    /// The same as [`Self::take_all`] for a window with one session.
    pub(super) fn take(&self, wait: Option<Duration>, collects: bool) -> Batch {
        self.take_all(wait, collects).swap_remove(self.session)
    }

    /// Everything that has arrived for each session, at the latest after `wait`. With `collects`,
    /// events alone are no reason to come back earlier; keys and signals always are.
    pub(super) fn take_all(&self, wait: Option<Duration>, collects: bool) -> Vec<Batch> {
        let deadline = wait.map(|wait| Instant::now() + wait);
        let mut batches = self.shared.batches.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let left = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            if left == Some(Duration::ZERO) || batches.iter().any(|batch| !batch.is_empty(collects)) {
                return batches.iter_mut().map(std::mem::take).collect();
            }
            batches.iter_mut().for_each(|batch| batch.collects = collects);
            let changed = &self.shared.changed;
            batches = match left {
                None => changed.wait(batches).unwrap_or_else(PoisonError::into_inner),
                Some(left) => changed.wait_timeout(batches, left).unwrap_or_else(PoisonError::into_inner).0,
            };
        }
    }

    /// Put events back that there was no time for.
    pub(super) fn give_back(&self, mut events: VecDeque<Event>) {
        self.with(|batch| {
            events.append(&mut batch.events);
            batch.events = events;
        });
    }

    /// Wait until the terminal has answered its last question, throwing away what comes before.
    pub(super) fn wait_for_last_answer(&self, most: Duration) {
        let deadline = Instant::now() + most;
        let mut seen = Vec::new();
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let batch = self.take(Some(left), false);
            seen.extend(batch.bytes.concat());
            let is_answer = |part: &[u8]| {
                part.starts_with(b"\x1b[?")
                    && part[3..].iter().find(|byte| byte.is_ascii_alphabetic()) == Some(&b'c')
            };
            if (0..seen.len()).any(|at| is_answer(&seen[at..])) {
                return;
            }
        }
    }

    fn with<T>(&self, change: impl FnOnce(&mut Batch) -> T) -> T {
        let mut batches = self.shared.batches.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut batches[self.session])
    }
}

impl Batch {
    fn is_empty(&self, collects: bool) -> bool {
        let no_events = collects || self.events.is_empty();
        self.bytes.is_empty() && self.system.is_empty() && no_events && self.lines.is_empty() && !self.closed
    }
}

/// Add text to text of the same kind.
fn join(last: &mut EventBody, next: &EventBody) -> bool {
    match (last, next) {
        (EventBody::TextDelta { text }, EventBody::TextDelta { text: more })
        | (EventBody::ReasoningDelta { text }, EventBody::ReasoningDelta { text: more }) => {
            text.push_str(more);
            true
        }
        (
            EventBody::ToolOutputDelta { call_id, text },
            EventBody::ToolOutputDelta { call_id: same, text: more },
        ) if call_id == same => {
            text.push_str(more);
            keep_end(text, MAX_LIVE_OUTPUT);
            true
        }
        _ => false,
    }
}

/// Cut the start off a text that got longer than twice `most`.
pub fn keep_end(text: &mut String, most: usize) {
    if text.len() > most * 2 {
        let mut cut = text.len() - most;
        while !text.is_char_boundary(cut) {
            cut += 1;
        }
        text.drain(..cut);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta(seq: u64, agent: Option<&str>, text: &str) -> Event {
        Event {
            seq,
            at: seq,
            agent_id: agent.map(Into::into),
            body: EventBody::TextDelta { text: text.into() },
        }
    }

    /// TUI-092, TUI-097
    #[test]
    fn text_is_joined_and_never_mixed_or_lost() {
        let inbox = Inbox::new();
        for seq in 0..1_000 {
            inbox.send(delta(seq, None, "a"));
        }
        inbox.send(delta(1_000, Some("x"), "b"));
        inbox.send(delta(1_001, None, "c"));
        let texts: Vec<_> = inbox
            .take(None, false)
            .events
            .into_iter()
            .map(|event| match event.body {
                EventBody::TextDelta { text } => text,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(texts, ["a".repeat(1_000), "b".into(), "c".into()]);
    }

    /// Sessions of one window wake the same screen, and nothing of one gets to another.
    #[test]
    fn each_session_has_its_own_events() {
        let first = Inbox::new();
        let second = first.beside();
        let late = second.clone();
        let sends = std::thread::spawn(move || late.send(delta(1, None, "b")));
        let batches = first.take_all(Some(Duration::from_secs(60)), false);
        sends.join().unwrap();
        let counts: Vec<_> = batches.iter().map(|batch| batch.events.len()).collect();
        assert_eq!((counts, second.number()), (vec![0, 1], 1));
        second.close();
        assert!(first.take_all(None, true)[1].closed, "an end is a reason to come back");
        assert!(!first.take_all(Some(Duration::ZERO), false)[1].closed, "and is said once");
    }

    /// TUI-072
    #[test]
    fn a_command_that_never_stops_printing_costs_bounded_memory() {
        let inbox = Inbox::new();
        let text = "y\n".repeat(4_096);
        for seq in 0..5_000 {
            let body = EventBody::ToolOutputDelta { call_id: "c".into(), text: text.clone() };
            inbox.send(Event { seq, at: 0, agent_id: None, body });
        }
        let batch = inbox.take(None, false);
        assert_eq!(batch.events.len(), 1);
        let EventBody::ToolOutputDelta { text, .. } = &batch.events[0].body else { panic!() };
        assert!(text.len() <= MAX_LIVE_OUTPUT * 2 && text.ends_with("y\n"));
    }
}
