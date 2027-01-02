//! Everything the screen reacts to arrives here: events, keys, signals.
//!
//! Text that comes faster than it can be drawn is joined, so the queue stays short however
//! fast a model writes or a command prints.

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use blinkcode_protocol::{Event, EventBody};

use super::{clipboard::Copied, modes::LAST_ANSWER};
use crate::{
    all_output::{AllOutput, End},
    app::{Look, PullRequest, Sandbox},
    attach::Dropped,
    changes::{Changed, Others, Since},
    commands::{Choice, CustomCommand, SessionReply},
    connect::Page,
    history::Earlier,
    hooks::HookRow,
    own_theme::ThemeFile,
    payer::Help,
    rules_page::{RuleOrder, RuleRow, RuleTrouble},
    servers::{MoreServers, Server},
    settings::{Configured, Kept},
    trust::{HeldBack, Trusted},
    unread::Unread,
    usage::News,
};

/// Of what a running command prints, only the end is shown; its result has the whole.
const MAX_LIVE_OUTPUT: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// The session couldn't start. True for want of a sign-in.
    NoSession(bool),
    /// Before the events of an earlier session.
    Unread(Unread),
    Resized,
    Suspend,
    Continued,
    Signal(i32),
    /// The last frame has been written.
    Written,
    /// There is no terminal any more.
    Gone,
    /// Who is paid for the model, or `None` when nobody is signed in.
    Payer(Option<String>),
    /// How many credits a dollar of a price takes, when credits pay.
    PaysIn(Option<f64>),
    /// The name somebody gave the session.
    Named(String),
    /// What the empty prompt can suggest.
    Idea(String),
    News(String),
    /// A page over the conversation: its title, and its words in Markdown.
    Show(String, String),
    /// The next one before the first session, with its number.
    Page(u64, Box<Page>),
    /// Files for the list that asked. Later answers to the same question aren't the first.
    Found {
        asked: u64,
        files: Vec<String>,
        is_first: bool,
    },
    Themes(Vec<ThemeFile>),
    /// For the model, from the person.
    Words(String),
    Sessions {
        asked: u64,
        sessions: Vec<Choice>,
        /// How many fit in other folders, when none does in this one.
        elsewhere: usize,
        /// All could be read.
        is_whole: bool,
        /// Nothing came for this question before.
        is_first: bool,
        /// Nobody looks again.
        is_last: bool,
    },
    /// Earlier prompts have been read.
    History(Earlier),
    Paths {
        asked: u64,
        paths: Vec<String>,
    },
    /// With true when better ones are on their way.
    Models(Vec<Choice>, bool),
    Look(Look),
    StatusLine(String),
    Commands(Vec<CustomCommand>),
    /// The same for the list behind `@`.
    Agents([Vec<(String, String)>; 2]),
    Servers(Vec<Server>),
    MoreServers(MoreServers),
    /// What came of an order about servers.
    ServersSaid(Result<String, String>),
    /// Text from the clipboard, as if the terminal had pasted it.
    /// Text from the clipboard, and for whose conversation.
    Pasted {
        whose: Option<String>,
        text: String,
    },
    /// The person's own keys, and what to say about it.
    Shortcuts(String, Option<String>),
    Changes {
        since: Since,
        found: Result<Option<String>, String>,
    },
    /// The change that a question asks about.
    Preview {
        request_id: String,
        path: String,
        change: String,
        is_new: bool,
    },
    Status(Vec<(String, String)>),
    /// For the page of a call.
    Output {
        call: String,
        read: Result<AllOutput, String>,
    },
    /// What the commands in the background printed last, each with its id.
    Ends(Vec<(String, Result<End, String>)>),
    /// For the page of `/usage`.
    Usage(News),
    Hooks(Vec<HookRow>),
    Rules(Vec<RuleRow>),
    /// An order about them was carried out or not, and these count now.
    RulesChanged(RuleOrder, Vec<RuleRow>, Result<(), RuleTrouble>),
    Settings(Kept),
    Configured(Result<Configured, String>),
    /// The kinds of agents, those of the person and ours.
    Kinds([Vec<(String, String)>; 2]),
    /// What the project would run, and may not yet.
    Held(HeldBack),
    /// Do walls hold the commands of the agent?
    Sandbox(Sandbox),
    /// So many notes about the set-up of the person wait in `/doctor`.
    SetUp(usize),
    /// What other programs have for the person, and the command that shows it.
    Elsewhere(String, &'static str),
    /// The server on this computer that has the model isn't running, and this is what to do.
    ServerDown(Option<String>),
    /// The same, because the person asked.
    HeldNow(Option<HeldBack>),
    PullRequest(Option<PullRequest>),
    Branch(Option<String>),
    Work(Vec<Changed>, u64),
    WorkMayBeNew,
    Others(Others),
    /// What helps after a turn that nobody pays for.
    Help(Option<Help>),
    /// The same, found before anybody asked.
    Trouble(Help),
    LookedAgain(Option<Help>),
    /// There is money, or the reason why nobody looks for it any more.
    Money(Result<(), String>),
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
    /// The same, and it stays until the next key.
    SaidOnce(String),
    /// Something was kept that somebody wanted when so many notices had been there.
    Saved {
        said: String,
        wish: u64,
    },
    /// What dropped files turned out to be, or `None` when they don't exist.
    Dropped {
        whose: Option<String>,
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
    pub lines: Vec<Vec<String>>,
    /// The engine will send nothing more.
    pub closed: bool,
    /// Whoever waits here will look at the events at a time of their own.
    collects: bool,
}

#[derive(Default)]
struct Shared {
    batch: Mutex<Batch>,
    changed: Condvar,
}

/// The way in for events. Clones lead to the same screen.
#[derive(Clone, Default)]
pub struct Inbox(Arc<Shared>);

impl Inbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Hand an event to the screen. Never waits.
    pub fn send(&self, event: Event) {
        let mut batch = self.lock();
        if let Some(last) = batch.events.back_mut()
            && last.agent_id == event.agent_id
            && join(&mut last.body, &event.body)
        {
            (last.seq, last.at) = (event.seq, event.at);
        } else {
            batch.events.push_back(event);
        }
        // While text streams in, being woken for each word would cost more than drawing them.
        if !batch.collects {
            self.0.changed.notify_one();
        }
    }

    /// The events of an earlier session, behind what has come already. The list itself is handed over: a long session
    /// has a hundred thousand, and one by one they would stand in two lists for a while.
    pub fn earlier(&self, events: Vec<Event>) {
        let mut batch = self.lock();
        let first = std::mem::replace(&mut batch.events, events.into());
        for event in first.into_iter().rev() {
            batch.events.push_front(event);
        }
        self.0.changed.notify_one();
    }

    /// The session couldn't start, and nobody hears what is asked of it. `needs_sign_in`: that is the reason.
    pub fn no_session(&self, needs_sign_in: bool) {
        self.system(Message::NoSession(needs_sign_in));
    }

    /// What the events of an earlier session have only the beginning of. It goes before them.
    pub fn unread(&self, unread: Unread) {
        self.system(Message::Unread(unread));
    }

    /// Nothing more will come: the screen may close.
    pub fn close(&self) {
        self.lock().closed = true;
        self.0.changed.notify_one();
    }

    /// Who is paid for the model, such as `Blink Max` or `OpenRouter`. `None` when nobody is signed in.
    pub fn payer(&self, payer: Option<String>) {
        self.system(Message::Payer(payer));
    }

    /// How many credits a dollar of a model's price takes. `None` when Blink is paid in dollars.
    pub fn pays_in(&self, credits_for_a_dollar: Option<f64>) {
        self.system(Message::PaysIn(credits_for_a_dollar));
    }

    /// The name somebody gave this session.
    pub fn named(&self, name: String) {
        self.system(Message::Named(name));
    }

    /// What came with the version that runs for the first time, in a few words.
    pub fn news(&self, news: String) {
        self.system(Message::News(news));
    }

    /// Open a page over the conversation, with words in Markdown.
    pub fn show(&self, title: &str, markdown: String) {
        self.system(Message::Show(title.to_owned(), markdown));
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

    /// The same for what is said once and never again, so it stays until somebody is at the keys.
    pub fn say_once(&self, text: String) {
        self.system(Message::SaidOnce(text));
    }

    /// The change that the question `request_id` asks about, as a unified diff. Best sent before
    /// the question itself.
    pub fn preview(&self, request_id: String, path: String, change: String, is_new: bool) {
        self.system(Message::Preview { request_id, path, change, is_new });
    }

    /// The person's own commands and skills, for the list after `/`.
    pub fn commands(&self, commands: Vec<CustomCommand>) {
        self.system(Message::Commands(commands));
    }

    /// The kinds of agents, those of the person and ours, for the list after `@`.
    pub fn agents(&self, kinds: [Vec<(String, String)>; 2]) {
        self.system(Message::Agents(kinds));
    }

    /// What the person's own status command printed, colors and links included.
    pub fn status_line(&self, text: String) {
        self.system(Message::StatusLine(text));
    }

    /// The project would run these. They stay off until the person says yes.
    pub fn hold(&self, held: HeldBack) {
        self.system(Message::Held(held));
    }

    /// The pull request of the branch, or that there is none any more.
    pub fn pull_request(&self, pull: Option<PullRequest>) {
        self.system(Message::PullRequest(pull));
    }

    /// The branch of the folder, which the agent or the person may have left for another one.
    pub fn branch(&self, branch: Option<String>) {
        self.system(Message::Branch(branch));
    }

    /// Something may have changed files, and it is being looked at. The answer is [`Self::work`].
    pub fn work_may_be_new(&self) {
        self.system(Message::WorkMayBeNew);
    }

    /// What this session changed and nobody has committed yet, and how many files more there are.
    pub fn work(&self, files: Vec<Changed>, more: u64) {
        self.system(Message::Work(files, more));
    }

    /// What holds the commands of the agent in this session.
    pub fn sandbox(&self, sandbox: Sandbox) {
        self.system(Message::Sandbox(sandbox));
    }

    /// How many notes about the set-up of the person `/doctor` has, for the start page.
    pub fn set_up(&self, notes: usize) {
        self.system(Message::SetUp(notes));
    }

    /// The very first start says this in the place of that number.
    pub fn others_have(&self, what: String, place: &'static str) {
        self.system(Message::Elsewhere(what, place));
    }

    /// The server on this computer that has the model isn't running. `None` when it runs again.
    pub fn server_down(&self, words: Option<String>) {
        self.system(Message::ServerDown(words));
    }

    /// Nothing will answer in this session, and this is why and what helps.
    pub fn trouble(&self, help: Help) {
        self.system(Message::Trouble(help));
    }

    pub fn lines(&self, together: Vec<String>) {
        self.lock().lines.push(together);
        self.0.changed.notify_one();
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
        self.lock().bytes.push(bytes.to_vec());
        self.0.changed.notify_one();
    }

    pub(super) fn has_bytes(&self) -> bool {
        !self.lock().bytes.is_empty()
    }

    pub(super) fn system(&self, message: Message) {
        self.lock().system.push(message);
        self.0.changed.notify_one();
    }

    /// Everything that has arrived, at the latest after `wait`. With `collects`, events alone
    /// are no reason to come back earlier; keys and signals always are.
    pub(super) fn take(&self, wait: Option<Duration>, collects: bool) -> Batch {
        let deadline = wait.map(|wait| Instant::now() + wait);
        let take = |batch: &mut Batch| {
            let closed = batch.closed;
            std::mem::replace(batch, Batch { closed, ..Batch::default() })
        };
        let mut batch = self.lock();
        loop {
            if !batch.is_empty(collects) || (batch.closed && deadline.is_some()) {
                return take(&mut batch);
            }
            batch.collects = collects;
            batch = match deadline.map(|deadline| deadline.saturating_duration_since(Instant::now())) {
                None => self.0.changed.wait(batch).unwrap_or_else(PoisonError::into_inner),
                Some(Duration::ZERO) => return take(&mut batch),
                Some(left) => {
                    self.0.changed.wait_timeout(batch, left).unwrap_or_else(PoisonError::into_inner).0
                }
            };
        }
    }

    /// Put events back that there was no time for.
    pub(super) fn give_back(&self, mut events: VecDeque<Event>) {
        let mut batch = self.lock();
        events.append(&mut batch.events);
        batch.events = events;
    }

    /// Wait until the terminal has answered its last question. Gives what came before that. Events and
    /// signals stay for whoever comes back.
    pub(super) fn wait_for_last_answer(&self, most: Duration) -> Vec<u8> {
        let deadline = Instant::now() + most;
        let mut seen = Vec::new();
        let mut batch = self.lock();
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            if batch.bytes.is_empty() {
                batch = self.0.changed.wait_timeout(batch, left).unwrap_or_else(PoisonError::into_inner).0;
            }
            seen.extend(std::mem::take(&mut batch.bytes).concat());
            if let Some(at) = seen.windows(LAST_ANSWER.len()).position(|part| part == LAST_ANSWER) {
                seen.drain(at..at + LAST_ANSWER.len());
                break;
            }
        }
        seen
    }

    /// What was typed and nobody has read.
    pub(super) fn take_bytes(&self) -> Vec<u8> {
        std::mem::take(&mut self.lock().bytes).concat()
    }

    fn lock(&self) -> MutexGuard<'_, Batch> {
        self.0.batch.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Batch {
    fn is_empty(&self, collects: bool) -> bool {
        let no_events = collects || self.events.is_empty();
        self.bytes.is_empty() && self.system.is_empty() && no_events && self.lines.is_empty()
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

    /// The list of an earlier session is taken as it is, and not copied. What came before it stays before it.
    #[test]
    fn earlier_events_come_in_their_own_list() {
        let inbox = Inbox::new();
        inbox.send(delta(1, None, "news"));
        let mut events = Vec::with_capacity(1_002);
        events.extend((2..1_002).map(|seq| delta(seq, None, "a")));
        let place = events.as_ptr();
        inbox.earlier(events);
        inbox.send(delta(1_002, Some("x"), "b"));
        let taken = inbox.take(None, false).events;
        assert_eq!(taken.iter().map(|event| event.seq).collect::<Vec<_>>(), (1..=1_002).collect::<Vec<_>>());
        assert!(taken.iter().any(|event| std::ptr::eq(event, place)), "the same list");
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
