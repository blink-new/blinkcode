//! What runs when no command is given: the screen, joined to a session.
//!
//! The screen opens at once. The session is put together meanwhile, and what the person types
//! before it is ready waits for it.

mod changes;
mod commands;
mod earlier;
mod effort;
mod first_start;
mod folder;
mod look;
mod own_line;
mod preview;
mod servers;
mod status;
mod takeover;
mod trust;

use std::{io::IsTerminal, path::PathBuf, sync::Arc, time::Duration};

use blinkcode_config::{Config, Paths};
use blinkcode_engine::Session;
use blinkcode_models::Client;
use blinkcode_protocol::{Command, ErrorKind, Event, EventBody, Part, PermissionMode};
use blinkcode_tui::{
    App, CustomCommand, Ended, Inbox, Input, Look, Opened, Opener, Options, Setup, end_by, run_plain,
};
use clap::Args;
use effort::RealEffort;
use folder::Folder;
pub use folder::{ago, branch};
use serde_json::Value;
use servers::Desk;
use takeover::Takeover;
use tempfile::TempDir;
use tokio::{
    sync::{Notify, mpsc, watch},
    task::JoinHandle,
};
use trust::Waiting;

use crate::{
    exit::Exit,
    headless::{args::RunArgs, stdin::read_pipe},
    out,
    servers::Servers,
    session::{Assembled, Failure, Held, Live, Request, assemble},
};

/// Commands a person can give before the session takes them. Nobody types faster.
const COMMAND_QUEUE: usize = 256;
/// How long the session may take to end its work after the screen has closed.
const GOODBYE: Duration = Duration::from_secs(2);

/// How to show the session. They mean nothing to a run without a screen.
#[derive(Debug, Args)]
pub struct ScreenArgs {
    /// Say everything in plain lines, for screen readers and simple terminals
    #[arg(long, conflicts_with = "print")]
    pub plain: bool,

    /// Keep to the terminal's own scrollback instead of using the whole window
    #[arg(long, conflicts_with_all = ["print", "plain"])]
    pub inline: bool,

    /// Nothing on the screen moves by itself
    #[arg(long, conflicts_with = "print")]
    pub no_motion: bool,
}

pub fn run(args: RunArgs, screen: &ScreenArgs) -> Exit {
    if !std::io::stdout().is_terminal() {
        out::error("The screen needs a terminal. For a script, use `blinkcode -p \"your task\"`.");
        return Exit::Usage;
    }
    // Read before the first frame, which needs the colors. A mistake in the settings is reported
    // with the session.
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let config = look::load(&here).ok();
    if let Some(config) = &config
        && let Some(exit) = first_start::sign_in(&args, config)
    {
        return exit;
    }
    let wanted = Wanted {
        inline: screen.inline || config.as_ref().is_some_and(look::is_inline),
        no_mouse: config.as_ref().is_some_and(look::is_without_mouse),
        look: config.as_ref().map(look::of).unwrap_or_default(),
        forbidden: config.as_ref().map(look::forbidden_modes).unwrap_or_default(),
    };
    // `git diff | blinkcode`: what comes through the pipe waits in the prompt.
    let piped = if std::io::stdin().is_terminal() { None } else { read_pipe(true).unwrap_or_default() };
    let waits = piped.filter(|text| !text.trim().is_empty());
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            out::error(&format!("The program could not start its threads: {error}"));
            return Exit::Failed;
        }
    };
    let mut setup = Setup::from_environment();
    if let Ok(paths) = Paths::from_env()
        && !args.no_session_persistence
    {
        setup.history = Some(paths.data.join("history.jsonl"));
        setup.log = Some(paths.data.join("logs").join("screen.log")).filter(|log| make_folder_of(log));
    }
    (setup.inline, setup.no_mouse) = (wanted.inline, wanted.no_mouse);
    let is_plain = screen.plain || setup.term == "dumb";
    let forbidden = wanted.forbidden.clone();
    let mut window = Window {
        runtime: runtime.handle().clone(),
        args,
        still: screen.no_motion,
        is_plain,
        wanted,
        tasks: Vec::new(),
        open: Vec::new(),
    };
    let inbox = Inbox::new();
    let mut first = window.begin(window.args.clone(), inbox.clone());
    if let Some(text) = waits {
        first.app.input(Input::Paste(text));
    }
    // What sends to a session goes with the screen, which is how it learns that nobody is there.
    let ended = if is_plain {
        run_plain(&inbox, forbidden, first.send)
    } else {
        blinkcode_tui::run(first, &setup, &inbox, &mut window)
    };
    let (exit, again) = runtime.block_on(window.end());
    runtime.shutdown_background();
    match ended {
        Ok(Ended::Left) => {
            for id in again {
                out::note(&format!("To go on: blinkcode --resume {id}"));
            }
            exit
        }
        Ok(Ended::Gone) => Exit::Failed,
        Ok(Ended::Signal(signal)) => end_by(signal),
        Err(error) => {
            out::error(&format!("The screen can't open: {error}."));
            Exit::Failed
        }
    }
}

/// What the settings say about the screen, read once.
struct Wanted {
    inline: bool,
    no_mouse: bool,
    look: Look,
    /// Modes that are not allowed here.
    forbidden: Vec<PermissionMode>,
}

/// The sessions of this window.
struct Window {
    runtime: tokio::runtime::Handle,
    /// As the program was started.
    args: RunArgs,
    still: bool,
    /// In plain lines nobody can type unseen.
    is_plain: bool,
    wanted: Wanted,
    /// Every session that was opened, in this order.
    tasks: Vec<JoinHandle<Over>>,
    /// The ids of those that were open when the person left, the one on the screen first.
    open: Vec<String>,
}

impl Opener for Window {
    fn open(&mut self, id: Option<String>, inbox: Inbox) -> Option<Opened> {
        let mut args = self.args.clone();
        args.resume = id;
        (args.prompt, args.session_id, args.name) = (None, None, None);
        (args.continue_last, args.fork_session) = (false, false);
        Some(self.begin(args, inbox))
    }

    fn leaves(&mut self, open: Vec<String>) {
        self.open = open;
    }
}

impl Window {
    /// Shows an empty session at once, and puts the real one together behind it.
    fn begin(&mut self, args: RunArgs, inbox: Inbox) -> Opened {
        let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let waiting = Waiting::default();
        let folder = Folder::new(here, waiting.clone());
        let mut app = App::new(Options {
            folder: folder.name(),
            branch: folder.branch(),
            budget_usd: args.max_budget_usd,
            still: self.still,
            can_undo: true,
            forbidden_modes: self.wanted.forbidden.clone(),
            mode_comes: true,
            ..Options::default()
        });
        app.set_look(self.wanted.look.clone());
        let (commands, received) = mpsc::channel(COMMAND_QUEUE);
        if let Some(text) = args.prompt.clone().filter(|prompt| !prompt.trim().is_empty()) {
            // The channel is new, so there is room.
            let _ = commands.try_send(Command::Prompt { parts: vec![Part::Text { text }] });
        }
        // What another agent left behind is offered once, when the program starts with nothing to do.
        let has_task = !self.tasks.is_empty() || args.prompt.is_some();
        self.tasks.push(self.runtime.spawn(relay(args, waiting, has_task, !self.is_plain, inbox, received)));
        let send = move |command: Command| {
            // Full means that nothing has been taken for a long time, and the screen shows that.
            let _ = commands.try_send(command);
        };
        Opened { app, host: Arc::new(folder), send: Box::new(send) }
    }

    /// Waits a moment for all of them. Gives what went wrong, and the ids to come back to.
    async fn end(self) -> (Exit, Vec<String>) {
        let tasks = self.tasks;
        let all = async {
            let mut over = Vec::new();
            for task in tasks {
                over.extend(task.await.ok());
            }
            over
        };
        let Ok(over) = tokio::time::timeout(GOODBYE, all).await else {
            out::note("Something was still running and has been stopped.");
            return (Exit::Done, Vec::new());
        };
        let exit = over.iter().map(|over| over.exit).find(|exit| *exit != Exit::Done).unwrap_or(Exit::Done);
        let mut again: Vec<String> = over.into_iter().filter_map(|over| over.again).collect();
        // Those that were closed on the way are finished, and nobody asked about them.
        if !self.open.is_empty() {
            again.retain(|id| self.open.contains(id));
            again.sort_by_key(|id| self.open.iter().position(|open| open == id));
        }
        (exit, again)
    }
}

/// Without its folder there is no log, and the screen works all the same.
fn make_folder_of(file: &std::path::Path) -> bool {
    file.parent().is_some_and(|folder| std::fs::create_dir_all(folder).is_ok())
}

/// A session, and what the screen shows before its first event.
struct Started {
    session: Arc<Session>,
    live: Arc<Live>,
    session_id: String,
    /// How to come back to it. `None` when it leaves no file.
    id: Option<String>,
    before: Vec<Event>,
    /// What the project would run, and may not yet.
    held: Vec<blinkcode_config::HeldBack>,
    commands: Vec<CustomCommand>,
    servers: Option<Servers>,
    /// What keeps the commands of the model apart. Finding out takes a moment.
    held_by: Option<Box<dyn FnOnce() -> Held + Send>>,
    /// The first line of the session, with what it has at hand.
    start: Value,
    effort: RealEffort,
    /// What the person's own status line is told, and the settings that name its command.
    facts: own_line::Facts,
    config: Config,
    client: Client,
    model: String,
    /// Temporary files of a session that leaves none behind.
    _scratch: Option<TempDir>,
}

async fn start(args: &RunArgs, can_hide: bool) -> Result<Started, Failure> {
    let Assembled {
        session,
        session_id,
        start,
        notes,
        scratch,
        config,
        live,
        client,
        model,
        held,
        skills,
        handles,
        ..
    } = assemble(Request { args, attended: true, has_screen: true, can_hide }).await?;
    let mut before = Vec::new();
    if args.resume.is_some() || args.continue_last {
        before = earlier::events(&session_id);
    }
    let id = (!args.no_session_persistence).then(|| session_id.clone());
    let effort = RealEffort::new(handles.client, &model, handles.effort);
    // A session that goes on doesn't say again what it runs on.
    let facts =
        [("model_changed", "model"), ("permission_mode_changed", "mode"), ("effort_changed", "effort")];
    for (kind, field) in facts {
        let value = &start[if field == "mode" { "permission_mode" } else { field }];
        let event = serde_json::json!({"seq": 0, "at": 0, "type": kind, field: value});
        // A fact that isn't there, such as no effort, is no event.
        before.extend(serde_json::from_value::<Event>(event).ok());
    }
    let mut facts = own_line::Facts::new(&start, &config);
    for event in &before {
        facts.event(event);
    }
    before.extend(notes.into_iter().map(notice));
    Ok(Started {
        session: Arc::new(session),
        live,
        session_id,
        id,
        before,
        held,
        commands: commands::of(skills),
        servers: handles.servers,
        held_by: handles.held_by,
        start,
        effort,
        facts,
        config,
        client,
        model,
        _scratch: scratch,
    })
}

/// Something the person should know, beside what the session says.
fn notice(text: String) -> Event {
    Event { seq: 0, at: 0, agent_id: None, body: EventBody::Notice { text } }
}

/// How a session ended.
struct Over {
    exit: Exit,
    /// The session to come back to, when anything was said in it.
    again: Option<String>,
}

impl Default for Over {
    fn default() -> Self {
        Self { exit: Exit::Done, again: None }
    }
}

/// Carries commands to the session and events back.
async fn relay(
    args: RunArgs,
    waiting: Waiting,
    has_task: bool,
    can_hide: bool,
    inbox: Inbox,
    mut commands: mpsc::Receiver<Command>,
) -> Over {
    let mut now = match start(&args, can_hide).await {
        Ok(started) => Current::show(started, &inbox, &waiting),
        Err(Failure { exit, message }) => {
            let body = EventBody::Error { kind: ErrorKind::Internal, message, url: None };
            inbox.send(Event { seq: 0, at: 0, agent_id: None, body });
            // The person reads it, and leaves when they want to.
            while commands.recv().await.is_some_and(|command| command != Command::Shutdown) {}
            return Over { exit, again: None };
        }
    };
    let mut takeover = Takeover::look_for(&args, has_task || now.was_used, can_hide, &now.started);
    let mut is_leaving = false;
    loop {
        tokio::select! {
            event = now.started.session.next_event() => match event {
                Some(event) => {
                    for event in now.started.effort.of(event).into_iter().flatten() {
                        if now.started.facts.event(&event) {
                            now.tell.send_replace(now.started.facts.clone());
                        }
                        if let Some((request_id, path, change)) = preview::of(&event.body).await {
                            inbox.preview(request_id, path, change);
                        }
                        inbox.send(event);
                    }
                    now.started.live.news().into_iter().for_each(|text| inbox.send(notice(text)));
                }
                None => break,
            },
            card = takeover.found() => inbox.send(card),
            command = commands.recv(), if !is_leaving => {
                // The screen is gone when no command can come any more.
                let command = command.unwrap_or(Command::Shutdown);
                is_leaving = command == Command::Shutdown;
                now.was_used |= matches!(command, Command::Prompt { .. });
                match command {
                    Command::TakeOver { id } => {
                        if let Some((next, prompt)) = takeover.go_on(&id, &inbox).await {
                            let next = Current::show(next, &inbox, &waiting);
                            let old = std::mem::replace(&mut now, next).started;
                            // Nothing was said in it, so it leaves no trace.
                            tokio::spawn(takeover::end(old, takeover.store.clone()));
                            now.was_used = true;
                            now.started.session.send(prompt).await;
                        }
                    }
                    Command::ShowTakeover { id } => takeover.show(&id, &inbox).await,
                    Command::DeclineTakeover { id } => takeover.decline(&id, &inbox),
                    command => {
                        if matches!(command, Command::Prompt { .. }) {
                            takeover.too_late();
                        }
                        now.started.session.send(command).await;
                    }
                }
            }
        }
    }
    inbox.close();
    // The program would end before this does, and leave a session nobody asked for.
    takeover.withdraw().await;
    Over { exit: Exit::Done, again: now.started.id.filter(|_| now.was_used) }
}

/// The session on the screen.
struct Current {
    started: Started,
    /// Something was said in it.
    was_used: bool,
    /// The facts for the person's own status line.
    tell: watch::Sender<own_line::Facts>,
}

impl Current {
    fn show(mut started: Started, inbox: &Inbox, waiting: &Waiting) -> Self {
        let before = std::mem::take(&mut started.before);
        let was_used = before.iter().any(|event| matches!(event.body, EventBody::MessageAdded { .. }));
        if let Some(id) = &started.id {
            inbox.named(id.clone());
        }
        before.into_iter().for_each(|event| inbox.send(event));
        inbox.commands(std::mem::take(&mut started.commands));
        if let Some(held_by) = started.held_by.take() {
            let unheld = inbox.clone();
            tokio::task::spawn_blocking(move || {
                // Whatever the mode is now: another one is one key away.
                if held_by() != Held::Sandbox {
                    unheld.without_sandbox();
                }
            });
        }
        let held = std::mem::take(&mut started.held);
        let root = started.config.project().root.clone();
        let desk = started.servers.take().map(|servers| Desk::open(servers, root, inbox.clone()));
        let saved = Arc::new(Notify::new());
        let (tell, told) = watch::channel(started.facts.clone());
        tokio::spawn(own_line::keep(Arc::clone(&started.live), Arc::clone(&saved), told, inbox.clone()));
        inbox.hold(waiting.hold(
            started.config.clone(),
            held,
            started.start.clone(),
            desk,
            saved,
            Arc::clone(&started.session),
        ));
        Self { started, was_used, tell }
    }
}
