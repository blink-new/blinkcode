//! Several sessions at the same time, for a program that is no screen. It knows nothing about how
//! that program is spoken to.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_protocol::{
    Command, Event, EventBody, HostEvent, OpenFrom, OpenSession, Opened, PermissionMode,
};
use serde_json::Value;
use tokio::{sync::mpsc, task::JoinHandle};

use crate::{
    headless::args::RunArgs,
    session::{Assembled, Failure, Live, Request, assemble},
};

/// How long all sessions together may take to end. One stops its commands and hooks in 5 seconds.
const GOODBYE: Duration = Duration::from_secs(8);

pub struct Host {
    sessions: HashMap<String, Open>,
    events: mpsc::Sender<HostEvent>,
}

struct Open {
    /// Ends with the last sender, and the session with it. Without a limit, so that a client that
    /// reads slowly can still say stop.
    commands: mpsc::UnboundedSender<Command>,
    running: JoinHandle<()>,
}

impl Host {
    /// Everything the sessions say goes to `events`.
    pub fn new(events: mpsc::Sender<HostEvent>) -> Self {
        Self { sessions: HashMap::new(), events }
    }

    /// Returns at once. `Opened` or `Refused` comes as an event, and commands may be sent before.
    pub fn open(&mut self, open: OpenSession) -> Result<(), Failure> {
        self.sessions.retain(|_, session| !session.commands.is_closed());
        let name = open.session.clone();
        if self.sessions.contains_key(&name) {
            return Err(Failure::usage(format!("There is an open session {name:?} already.")));
        }
        let folder = PathBuf::from(&open.cwd);
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(Failure::usage(format!(
                "`cwd` must be the whole path of a folder, not {:?}.",
                open.cwd
            )));
        }
        if open.max_budget_usd.is_some_and(|usd| !usd.is_finite() || usd <= 0.0) {
            return Err(Failure::usage("`max_budget_usd` must be an amount above 0."));
        }
        let (commands, received) = mpsc::unbounded_channel();
        let running = tokio::spawn(run(open, folder, received, self.events.clone()));
        self.sessions.insert(name, Open { commands, running });
        Ok(())
    }

    pub fn send(&self, session: &str, command: Command) -> Result<(), Failure> {
        let open = self.sessions.get(session);
        let sent = open.is_some_and(|open| open.commands.send(command).is_ok());
        if sent { Ok(()) } else { Err(unknown(session)) }
    }

    /// `Closed` comes when it has ended.
    pub fn close(&mut self, session: &str) -> Result<(), Failure> {
        // Its task goes on until everything of the session has stopped.
        let open = self.sessions.get_mut(session).ok_or_else(|| unknown(session))?;
        open.commands.send(Command::Shutdown).map_err(|_| unknown(session))
    }

    /// Ends all sessions, with their commands, side by side. Somebody has to read the events
    /// meanwhile.
    pub async fn end(self) {
        let ends: Vec<_> = self.sessions.into_values().map(|open| open.running).collect();
        let all = async {
            for running in ends {
                running.await.ok();
            }
        };
        // What still runs then ends with the program.
        tokio::time::timeout(GOODBYE, all).await.ok();
    }
}

fn unknown(session: &str) -> Failure {
    Failure::usage(format!("There is no open session {session:?}."))
}

/// From the first look at the settings until the last event.
async fn run(
    open: OpenSession,
    folder: PathBuf,
    mut commands: mpsc::UnboundedReceiver<Command>,
    events: mpsc::Sender<HostEvent>,
) {
    let name = open.session.clone();
    let attended = !open.unattended;
    // Whoever answers questions gets the notes too.
    let request = Request {
        args: &arguments(&open),
        attended,
        has_screen: attended,
        reads_first: false,
        folder: Some(folder),
        priced: &[],
        goes_on: None,
    };
    let assembled = match assemble(request).await {
        Ok(assembled) => assembled,
        Err(failure) => {
            // First, so that the name is free when the client reads this.
            drop(commands);
            events.send(refused(Some(name), &failure)).await.ok();
            return;
        }
    };
    // `scratch` holds temporary files and must live as long as the session.
    let Assembled { session, session_id, start, scratch: _scratch, held, live, handles, .. } = assembled;
    let waiting = held.iter().map(|held| format!("{} {}", held.kind, held.name)).collect();
    let mut opened = opened(&name, session_id, &start, live.news(), waiting);
    opened.modes = MODES.into_iter().filter(|mode| may_change_to(*mode, handles.begins_in, &live)).collect();
    let mut next = Some(HostEvent::Opened(opened));
    let mut is_ending = false;
    // While another provider is made ready, events go on and later commands wait.
    let mut switching: Option<JoinHandle<Command>> = None;
    let mut rest = None;
    // Mistakes in the settings that came in while the session runs.
    let mut news = VecDeque::new();
    loop {
        if next.is_none() {
            next = news.pop_front();
        }
        tokio::select! {
            biased;
            ready = async { switching.as_mut()?.await.ok() }, if switching.is_some() => {
                switching = None;
                if let Some(command) = ready {
                    session.send(command).await;
                }
            }
            command = commands.recv(), if !is_ending && switching.is_none() => {
                // Nobody holds the other end any more: the client is gone.
                let command = command.unwrap_or(Command::Shutdown);
                is_ending = command == Command::Shutdown;
                let has_no_turn = matches!(command, Command::Compact { .. });
                if matches!(command, Command::SetModel { .. }) {
                    let switch = handles.switch.clone();
                    switching = Some(tokio::spawn(async move { switch.ready(command).await }));
                } else {
                    session.send(command).await;
                }
                if has_no_turn {
                    rest = Some(Box::pin(session.idle()));
                }
            }
            // Room first and then the event, so that a slow reader holds back nothing else.
            room = events.reserve(), if next.is_some() => {
                // Without a reader the session goes on until it is told to end.
                if let (Ok(room), Some(event)) = (room, next.take()) {
                    room.send(event);
                }
            }
            event = session.next_event(), if next.is_none() => match event {
                Some(event) => {
                    news.extend(live.news().into_iter().map(|text| {
                        let body = EventBody::Notice { text };
                        let event = Event { seq: event.seq, at: event.at, agent_id: None, body };
                        HostEvent::Event { session: name.clone(), event }
                    }));
                    next = Some(HostEvent::Event { session: name.clone(), event });
                }
                None => break,
            },
            // Last, so that everything said before is heard before.
            () = async { if let Some(rest) = &mut rest { rest.await } }, if rest.is_some() && next.is_none() => {
                rest = None;
                next = Some(HostEvent::Idle { session: name.clone() });
            }
        }
    }
    drop(rest);
    drop(commands);
    events.send(HostEvent::Closed { session: name }).await.ok();
}

const MODES: [PermissionMode; 6] = [
    PermissionMode::Default,
    PermissionMode::AcceptEdits,
    PermissionMode::Plan,
    PermissionMode::Auto,
    PermissionMode::DontAsk,
    PermissionMode::Bypass,
];

/// What the engine will say to such a change, so that a client offers nothing that is refused.
fn may_change_to(mode: PermissionMode, begins_in: PermissionMode, live: &Live) -> bool {
    (mode != PermissionMode::Bypass || begins_in == PermissionMode::Bypass) && live.may_use_mode(mode).is_ok()
}

/// What whoever opened a session is told of it.
pub fn opened(session: &str, id: String, start: &Value, notes: Vec<String>, waiting: Vec<String>) -> Opened {
    let word = |key: &str| start[key].as_str().unwrap_or_default().to_owned();
    let known = |key: &str| serde_json::from_value(start[key].clone()).ok();
    Opened {
        session: session.into(),
        id,
        model: word("model"),
        effort: serde_json::from_value(start["effort"].clone()).ok(),
        permission_mode: serde_json::from_value(start["permission_mode"].clone()).unwrap_or_default(),
        modes: Vec::new(),
        tools: known("tools").unwrap_or_default(),
        notes,
        waiting,
    }
}

pub fn refused(session: Option<String>, failure: &Failure) -> HostEvent {
    HostEvent::Refused { session, reason: failure.exit.reason().into(), message: failure.message.clone() }
}

/// What the same wishes are on the command line.
fn arguments(open: &OpenSession) -> RunArgs {
    let mut args = RunArgs {
        model: open.model.clone(),
        effort: open.effort,
        permission_mode: open.permission_mode,
        max_budget_usd: open.max_budget_usd,
        allowed_tools: open.allowed_tools.clone(),
        disallowed_tools: open.disallowed_tools.clone(),
        add_dir: open.add_dir.iter().map(|folder| Path::new(&open.cwd).join(folder)).collect(),
        ..RunArgs::default()
    };
    match &open.from {
        OpenFrom::New => {}
        OpenFrom::Last => args.continue_last = true,
        OpenFrom::Session(id) => args.resume = Some(id.clone()),
        OpenFrom::Fork(id) => (args.resume, args.fork_session) = (Some(id.clone()), true),
    }
    args
}
