//! What a session says to whoever came in at its door. The messages are those of `app-server`, so
//! there is one wire: what goes on in a session is a [`Command`] or an [`Event`] everywhere.

use std::{path::PathBuf, sync::Arc, time::Duration};

use blinkcode_protocol::{
    Command, Decision, Event, HOST_VERSION, HostCommand, HostEvent, Opened, PermissionMode, PlanAnswer,
    RuleScope,
};
use tokio::{
    io::BufReader,
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::mpsc,
    task::JoinHandle,
};

use crate::{
    Audience, Joined,
    door::{Door, Knock, Visitor},
    lines,
};

/// So long the last words to a guest may take.
const LAST_WORDS: std::time::Duration = std::time::Duration::from_secs(1);

/// A program that came in, as the system names it and not as it names itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    pub process: u32,
    pub program: Option<PathBuf>,
}

/// Says something to one guest, once, and after all that was said before.
pub type Answer = Box<dyn FnOnce(Result<serde_json::Value, String>) + Send>;

/// The session behind the door.
pub trait Behind: Send + Sync + 'static {
    /// What it is like now. The name in it is filled in for each guest.
    fn opened(&self) -> Opened;

    /// What it may still spend, in dollars. Whoever knocks hears that, also without joining.
    fn may_spend(&self) -> f64;

    /// What its file holds after one event and up to another, or why it can't be read. A hole would
    /// look like a session in which that never happened.
    fn recorded(&self, after: u64, upto: u64) -> Result<Vec<Event>, String>;

    fn hear(&self, command: Command, from: &Guest);

    /// The person wants it to stop.
    fn end(&self, from: &Guest);

    /// The person wants to go on with it in their window. `answer` takes what this process knows, or why it can't be.
    fn take_back(&self, from: &Guest, answer: Answer);

    /// Somebody joined, or left. Everybody who reads hears of it.
    fn came(&self, guest: &Guest);
    fn went(&self, guest: &Guest);
}

/// Lets guests in until the task is dropped. The session never waits for any of them.
pub async fn serve(door: Door, audience: Arc<Audience>, session: Arc<dyn Behind>) {
    let mut guests = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            knock = door.next() => match knock {
                Ok(Knock::Come(visitor)) => {
                    guests.spawn(host(visitor, Arc::clone(&audience), Arc::clone(&session)));
                }
                Ok(Knock::Refused(stream, why)) => {
                    guests.spawn(refuse(stream, why));
                }
                // Too many open files, for example. It passes.
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
            Some(_) = guests.join_next() => {}
        }
    }
}

async fn refuse(mut stream: UnixStream, message: String) {
    let refused = HostEvent::Refused { session: None, reason: "not_allowed".into(), message };
    lines::write(&mut stream, &refused).await.ok();
}

enum Objection {
    Gone,
    InTheBackground,
}

impl Objection {
    fn in_words(&self, id: &str) -> String {
        match self {
            Self::Gone => "The session doesn't ask that any more.".into(),
            Self::InTheBackground => format!(
                "That can't be changed while it runs in the background. /foreground brings it back into this window. Or stop \
                 it with `blinkcode agents stop {id}`."
            ),
        }
    }
}

/// Why something can't be said to a session from outside. Nothing there changes settings, saves a
/// rule or takes the limits away, and an answer counts only for the question it names.
fn objection(command: &Command, audience: &Audience) -> Option<Objection> {
    use Objection::{Gone, InTheBackground};
    match command {
        Command::Permission { request_id, decision } => match (audience.question(request_id), decision) {
            (None, _) => Some(Gone),
            // The rule it offered itself, and only for as long as it runs.
            (Some(question), Decision::AllowAlways { rule, scope }) => {
                let is_offered = question.rule.as_ref() == Some(rule) && *scope == RuleScope::Session;
                (!is_offered).then_some(InTheBackground)
            }
            (Some(_), _) => None,
        },
        Command::Answer { request_id, .. } | Command::AnswerPlan { request_id, .. }
            if audience.question(request_id).is_none() =>
        {
            Some(Gone)
        }
        // A yes to a plan carries it out in one of the two modes that a screen offers for that.
        Command::AnswerPlan { answer: PlanAnswer::Approve { mode, .. }, .. }
            if !matches!(mode, PermissionMode::Default | PermissionMode::AcceptEdits) =>
        {
            Some(InTheBackground)
        }
        Command::Answer { .. }
        | Command::AnswerPlan { .. }
        | Command::Prompt { .. }
        | Command::Interrupt
        | Command::RetryNow
        | Command::Stop { .. }
        | Command::ToBackground { .. }
        | Command::AgentStop { .. }
        | Command::AgentMessage { .. }
        | Command::Beside { .. }
        | Command::Compact { .. }
        | Command::Context
        | Command::CountRewinds { .. }
        | Command::DiffTurn { .. }
        | Command::Usage => None,
        _ => Some(InTheBackground),
    }
}

async fn host(visitor: Visitor, audience: Arc<Audience>, session: Arc<dyn Behind>) {
    let guest = Guest { process: visitor.process, program: visitor.program };
    let (from, to) = visitor.stream.into_split();
    // Short, because what waits for a slow reader waits in the audience, which lets it go.
    let (out, waiting) = mpsc::channel(16);
    let writing = tokio::spawn(write(to, waiting));
    let (who, whose) = (guest.clone(), Arc::clone(&session));
    let mut talk =
        Talk { guest, audience, session, out, joined: None, answers: None, knows_us: false, is_over: false };
    talk.listen(BufReader::new(from)).await;
    talk.leave();
    let is_over = talk.is_over;
    drop(talk);
    if is_over {
        // The last words have to be out before the session hears that nobody is there, and ends. Whoever hangs doesn't
        // keep it.
        tokio::time::timeout(LAST_WORDS, writing).await.ok();
        whose.went(&who);
    } else {
        writing.await.ok();
    }
}

async fn write(mut to: OwnedWriteHalf, mut waiting: mpsc::Receiver<HostEvent>) {
    while let Some(message) = waiting.recv().await {
        if lines::write(&mut to, &message).await.is_err() {
            return;
        }
    }
}

struct Talk {
    guest: Guest,
    audience: Arc<Audience>,
    session: Arc<dyn Behind>,
    out: mpsc::Sender<HostEvent>,
    joined: Option<(String, JoinHandle<()>)>,
    /// What comes later than its question, in the order of the events.
    answers: Option<mpsc::UnboundedSender<HostEvent>>,
    /// It has said which version it speaks.
    knows_us: bool,
    /// There is nothing more to read.
    is_over: bool,
}

impl Talk {
    async fn listen(&mut self, mut from: BufReader<OwnedReadHalf>) {
        loop {
            // A guest who only reads is told of the end by a connection that closes.
            let is_over = async {
                match &mut self.joined {
                    Some((_, reading)) => drop(reading.await),
                    None => std::future::pending().await,
                }
            };
            let line = tokio::select! {
                line = lines::read::<HostCommand>(&mut from) => line,
                () = is_over => {
                    (self.joined, self.is_over) = (None, true);
                    return;
                }
            };
            let answer = match line {
                Ok(Some(Ok(command))) => self.hear(command),
                Ok(Some(Err(why))) => Err((None, why)),
                Ok(None) | Err(_) => return,
            };
            let answer = match answer {
                Ok(answer) => answer,
                Err((session, message)) => {
                    Some(HostEvent::Refused { session, reason: "usage".into(), message })
                }
            };
            if let Some(answer) = answer
                && self.out.send(answer).await.is_err()
            {
                return;
            }
        }
    }

    fn hear(&mut self, command: HostCommand) -> Result<Option<HostEvent>, (Option<String>, String)> {
        match command {
            HostCommand::Hello { version, .. } if version == HOST_VERSION => {
                self.knows_us = true;
                let program = env!("CARGO_PKG_VERSION").into();
                let can = vec!["attach".into(), "close".into(), "take_back".into()];
                let may_spend_usd = Some(self.session.may_spend());
                Ok(Some(HostEvent::Hello { version, program, can, may_spend_usd }))
            }
            HostCommand::Hello { version, .. } => Err((
                None,
                format!("This session speaks version {HOST_VERSION} of these messages, and not {version}."),
            )),
            _ if !self.knows_us => Err((None, "Say `hello` first.".into())),
            HostCommand::Attach { session, id, after } => {
                let opened = self.session.opened();
                if self.joined.is_some() {
                    return Err((Some(session), "You joined this session already.".into()));
                }
                if opened.id != id {
                    return Err((Some(session), format!("This is session {}, and not {id}.", opened.id)));
                }
                let opened = Opened { session: session.clone(), ..opened };
                // It joins first, so that it also hears that it came.
                let joined = self.audience.join();
                self.session.came(&self.guest);
                let (answers, later) = mpsc::unbounded_channel();
                self.answers = Some(answers);
                let out = self.out.clone();
                let reading =
                    read((joined, later), after, opened, session.clone(), Arc::clone(&self.session), out);
                self.joined = Some((session, tokio::spawn(reading)));
                Ok(None)
            }
            HostCommand::Send { session, command } if self.is_joined(&session) => {
                if let Some(why) = objection(&command, &self.audience) {
                    return Err((Some(session), why.in_words(&self.session.opened().id)));
                }
                self.session.hear(command, &self.guest);
                Ok(None)
            }
            HostCommand::Leave { session } if self.is_joined(&session) => {
                self.leave();
                Ok(Some(HostEvent::Closed { session }))
            }
            // `closed` comes when it is over.
            HostCommand::Close { session } if self.is_joined(&session) => {
                self.session.end(&self.guest);
                Ok(None)
            }
            HostCommand::TakeBack { session } if self.is_joined(&session) => {
                let answers = self.answers.clone();
                let answer = move |answer| {
                    let message = match answer {
                        Ok(what) => HostEvent::HandedOver { session, what },
                        Err(message) => {
                            HostEvent::Refused { session: Some(session), reason: "usage".into(), message }
                        }
                    };
                    if let Some(answers) = answers {
                        answers.send(message).ok();
                    }
                };
                self.session.take_back(&self.guest, Box::new(answer));
                Ok(None)
            }
            HostCommand::Send { session, .. }
            | HostCommand::TakeBack { session }
            | HostCommand::Leave { session }
            | HostCommand::Close { session } => {
                Err((Some(session), "You haven't joined that session.".into()))
            }
            HostCommand::Open(open) => {
                Err((Some(open.session), "No session is opened over this connection.".into()))
            }
        }
    }

    fn is_joined(&self, name: &str) -> bool {
        self.joined.as_ref().is_some_and(|(joined, _)| joined == name)
    }

    fn leave(&mut self) {
        if let Some((_, reading)) = self.joined.take() {
            reading.abort();
            self.session.went(&self.guest);
        }
    }
}

/// Everything from the event after `after` on, each once and in order. An answer comes behind what was told before it,
/// and never behind the end.
async fn read(
    (mut joined, mut answers): (Joined, mpsc::UnboundedReceiver<HostEvent>),
    after: u64,
    opened: Opened,
    name: String,
    session: Arc<dyn Behind>,
    out: mpsc::Sender<HostEvent>,
) {
    let upto = joined.upto;
    let earlier = tokio::task::spawn_blocking(move || session.recorded(after, upto));
    let earlier = match earlier.await.unwrap_or_else(|error| Err(error.to_string())) {
        Ok(earlier) => earlier,
        Err(why) => {
            let message = format!("What was said before can't be read: {why}");
            let refused = HostEvent::Refused { session: Some(name), reason: "failed".into(), message };
            out.send(refused).await.ok();
            return;
        }
    };
    let event = |event| HostEvent::Event { session: name.clone(), event };
    let known = earlier.into_iter().chain(std::mem::take(&mut joined.pieces)).map(event);
    for message in std::iter::once(HostEvent::Opened(opened)).chain(known) {
        if out.send(message).await.is_err() {
            return;
        }
    }
    loop {
        let message = tokio::select! {
            biased;
            next = joined.events.recv() => match next {
                // Recorded before anybody could tell it, so it stood in the file already.
                Some(next) if next.body.is_recorded() && next.seq <= upto => continue,
                Some(next) => event(next),
                None => break,
            },
            Some(answer) = answers.recv() => answer,
        };
        if out.send(message).await.is_err() {
            return;
        }
    }
    while let Ok(answer) = answers.try_recv() {
        out.send(answer).await.ok();
    }
    if joined.was_last() {
        out.send(HostEvent::Closed { session: name }).await.ok();
    }
}
