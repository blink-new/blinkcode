//! What runs when no command is given: the screen, joined to a session.
//!
//! The screen opens at once. The session is put together meanwhile, and what the person types
//! before it is ready waits for it.

mod changes;
mod commands;
mod earlier;
mod effort;
mod folder;
pub mod look;
mod own_line;
mod paying;
mod place;
mod preview;
mod pull_request;
mod servers;
mod status;
mod takeover;
mod trust;

use std::{
    io::IsTerminal,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_config::{Config, Paths};
use blinkcode_engine::Session;
use blinkcode_models::Client;
use blinkcode_protocol::{Command, ErrorKind, Event, EventBody, Part, PermissionMode};
use blinkcode_store::SessionWriter;
use blinkcode_tools::Background;
use blinkcode_tui::{App, CustomCommand, Ended, Inbox, Look, Options, Setup, end_by, run_plain};
use clap::Args;
use effort::RealEffort;
use folder::Folder;
pub use folder::{ago, branch};
use paying::Paying;
use serde_json::Value;
use servers::Desk;
use takeover::Takeover;
use tempfile::TempDir;
use tokio::sync::{Notify, mpsc, watch};
use trust::Waiting;

use crate::{
    exit::Exit,
    first,
    headless::{args::RunArgs, stdin::read_pipe},
    out, plan_credits,
    servers::Servers,
    session::{Assembled, Failure, Held, Live, Request, assemble, payer::Payer},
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

pub fn run(mut args: RunArgs, screen: &ScreenArgs) -> Exit {
    if !std::io::stdout().is_terminal() {
        out::error("The screen needs a terminal. For a script, use `blinkcode -p \"your task\"`.");
        return Exit::Usage;
    }
    // Read before the first frame, which needs the colors. A mistake in the settings is reported
    // with the session.
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let config = look::load(&here).ok();
    if let Some(config) = &config
        && let Some(exit) = first::at_the_start(&mut args, config)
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
    let mut waits = piped.filter(|text| !text.trim().is_empty());
    let mut goes_on = false;
    loop {
        place::settle(&args);
        match one_session(&args, screen, &wanted, waits.take(), std::mem::take(&mut goes_on)) {
            Next::Leave(exit) => return exit,
            Next::Elsewhere { session, model, draft, waits_for_answer } => {
                args.model = model.or(args.model);
                (args.prompt, args.session_id, args.name) = (None, None, None);
                // A copy in which nothing was said is gone, and the one it was made of opens again.
                if session.is_some() {
                    args.resume = session;
                    (args.continue_last, args.fork_session) = (false, false);
                }
                goes_on = waits_for_answer && args.resume.is_some();
                waits = Some(draft).filter(|text| !text.is_empty());
            }
            Next::Session(session) => {
                args.resume = session;
                (args.prompt, args.session_id, args.name) = (None, None, None);
                (args.continue_last, args.fork_session) = (false, false);
            }
        }
    }
}

/// What comes after a session.
enum Next {
    Leave(Exit),
    /// That one, or a new one.
    Session(Option<String>),
    /// The same one, if anything was said in it, with another model.
    Elsewhere {
        session: Option<String>,
        model: Option<String>,
        draft: String,
        /// The last prompt got no answer, and is sent again.
        waits_for_answer: bool,
    },
}

/// What the settings say about the screen, read once.
struct Wanted {
    inline: bool,
    no_mouse: bool,
    look: Look,
    /// Modes that are not allowed here.
    forbidden: Vec<PermissionMode>,
}

fn one_session(
    args: &RunArgs,
    screen: &ScreenArgs,
    wanted: &Wanted,
    waits: Option<String>,
    goes_on: bool,
) -> Next {
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let inbox = Inbox::new();
    let (waiting, paying) = (Waiting::default(), Paying::default());
    let folder = Folder::new(here, waiting.clone(), paying.clone());
    let mut app = App::new(Options {
        folder: folder.name(),
        branch: folder.branch(),
        budget_usd: args.max_budget_usd,
        still: screen.no_motion,
        can_undo: true,
        forbidden_modes: wanted.forbidden.clone(),
        mode_comes: true,
        ..Options::default()
    });
    app.set_look(wanted.look.clone());
    if let Some(text) = waits {
        app.begin_with(&text);
    }
    let mut setup = Setup::from_environment();
    if let Ok(paths) = Paths::from_env()
        && !args.no_session_persistence
    {
        setup.history = Some(paths.data.join("history.jsonl"));
        setup.log = Some(paths.data.join("logs").join("screen.log")).filter(|log| make_folder_of(log));
    }
    setup.host = Arc::new(folder);
    (setup.inline, setup.no_mouse) = (wanted.inline, wanted.no_mouse);
    let first = args.prompt.clone().filter(|prompt| !prompt.trim().is_empty());
    // Without words, the prompt that waits in the session goes out again.
    let first = first.map(|text| vec![Part::Text { text }]).or(goes_on.then(Vec::new));
    let plain = screen.plain || setup.term == "dumb";
    let plain = plain.then(|| wanted.forbidden.clone());
    show(app, &setup, &inbox, plain, first, args.clone(), (waiting, paying))
}

/// Without its folder there is no log, and the screen works all the same.
fn make_folder_of(file: &std::path::Path) -> bool {
    file.parent().is_some_and(|folder| std::fs::create_dir_all(folder).is_ok())
}

const IN_A_COPY: &str = "This session is open in another window. What you say here goes on in a copy, and the \
                         other window doesn't see it.";

/// A session, and what the screen shows before its first event.
struct Started {
    session: Arc<Session>,
    live: Arc<Live>,
    /// How to come back to it. `None` when it leaves no file.
    id: Option<String>,
    before: Vec<Event>,
    held_by: Option<Box<dyn FnOnce() -> Held + Send + Sync>>,
    /// Who pays, when that is a Blink account.
    payer: Option<Payer>,
    /// What the project would run, and may not yet.
    held: Vec<blinkcode_config::HeldBack>,
    /// The first line of the session, with what it has at hand.
    start: Value,
    /// The moment, and what runs then.
    hooks: Vec<(String, String)>,
    is_bare: bool,
    /// The person's own commands and skills, for the list behind `/`.
    commands: Vec<CustomCommand>,
    effort: RealEffort,
    /// What the person's own status line is told.
    facts: own_line::Facts,
    config: Config,
    client: Client,
    model: String,
    servers: Option<Servers>,
    /// The commands of the session.
    background: Background,
    writer: SessionWriter,
    /// A copy that goes again when nothing was done in it.
    is_copy: bool,
    /// Temporary files of a session that leaves none behind.
    _scratch: Option<TempDir>,
}

async fn start(args: &RunArgs) -> Result<Started, Failure> {
    let Assembled { session, session_id, start, scratch, config, model, live, held, skills, hooks, handles } =
        assemble(Request { args, attended: true, has_screen: true, folder: None }).await?;
    let mut before = Vec::new();
    if args.resume.is_some() || args.continue_last {
        before = earlier::events(&session_id);
    }
    let id = (!args.no_session_persistence).then(|| session_id.clone());
    let effort = RealEffort::new(handles.client.clone(), &start, handles.effort);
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
    if handles.is_copy {
        before.push(notice(IN_A_COPY.into()));
    }
    Ok(Started {
        session: Arc::new(session),
        live,
        id,
        before,
        held_by: handles.held_by,
        payer: handles.payer,
        held,
        commands: commands::of(skills),
        effort,
        start,
        hooks,
        is_bare: args.bare,
        facts,
        config,
        client: handles.client,
        model,
        servers: handles.servers,
        background: handles.background,
        writer: handles.writer,
        is_copy: handles.is_copy,
        _scratch: scratch,
    })
}

/// Something the person should know, beside what the session says.
fn notice(text: String) -> Event {
    Event { seq: 0, at: 0, agent_id: None, body: EventBody::Notice { text } }
}

/// Nothing shows a long path where a short one does.
fn shortened(mut event: Event) -> Event {
    match &mut event.body {
        EventBody::Notice { text } => *text = out::short(text),
        EventBody::Context { report } => {
            report.parts.iter_mut().for_each(|part| part.name = out::short(&part.name));
            report.advice.iter_mut().for_each(|advice| *advice = out::short(advice));
        }
        _ => {}
    }
    event
}

/// Shows the session that `start` puts together, until the person leaves. In plain lines when
/// `plain` is there, with the modes that are not allowed.
fn show(
    app: App,
    setup: &Setup,
    inbox: &Inbox,
    plain: Option<Vec<PermissionMode>>,
    first: Option<Vec<Part>>,
    args: RunArgs,
    (waiting, paying): (Waiting, Paying),
) -> Next {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            out::error(&format!("The program could not start its threads: {error}"));
            return Next::Leave(Exit::Failed);
        }
    };
    let (commands, received) = mpsc::channel(COMMAND_QUEUE);
    let has_task = first.is_some();
    if let Some(parts) = first {
        // The channel is new, so there is room.
        let _ = commands.try_send(Command::Prompt { parts });
    }
    let background = OnScreen::default();
    let relayed =
        relay(args, (waiting, paying.clone()), has_task, inbox.clone(), received, background.clone());
    let session = runtime.spawn(relayed);

    let send = move |command: Command| {
        // Full means that nothing has been taken for a long time, and the screen shows that.
        let _ = commands.try_send(command);
    };
    // `send` goes with the screen, which is how the session learns that nobody is there.
    let ended = match plain {
        Some(forbidden) => run_plain(inbox, setup.host.as_ref(), forbidden, send),
        None => blinkcode_tui::run(app, setup, inbox, send),
    };
    let over = runtime.block_on(async { tokio::time::timeout(GOODBYE, session).await });
    if over.is_err() {
        out::note("Something was still running and has been stopped.");
    }
    if let Some(background) = background.take() {
        runtime.block_on(background.over());
    }
    runtime.shutdown_background();
    let Over { exit, again, cut_off } = over.ok().and_then(Result::ok).unwrap_or_default();
    match cut_off {
        0 => {}
        1 => out::note(
            "One agent was still at work and has been stopped. What it did stays, and it can go on later.",
        ),
        many => out::note(&format!(
            "{many} agents were still at work and have been stopped. What they did stays, and they can go on later."
        )),
    }
    if let Some(id) = again.as_ref().filter(|_| matches!(ended, Ok(Ended::Left | Ended::Signal(_)))) {
        out::note(&format!("To go on: blinkcode --resume {id}"));
    }
    Next::Leave(match ended {
        Ok(Ended::Switched(session)) => return Next::Session(session),
        Ok(Ended::Elsewhere { draft, goes_on }) => {
            let model = paying.chosen();
            return Next::Elsewhere { session: again, model, draft, waits_for_answer: goes_on };
        }
        Ok(Ended::Left) => exit,
        Ok(Ended::Gone) => Exit::Failed,
        Ok(Ended::Signal(signal)) => end_by(signal),
        Err(error) => {
            out::error(&format!("The screen can't open: {error}."));
            Exit::Failed
        }
    })
}

/// How a session ended.
struct Over {
    exit: Exit,
    /// The session to come back to, when anything was said in it.
    again: Option<String>,
    /// Agents that were at work and end with the session.
    cut_off: usize,
}

impl Default for Over {
    fn default() -> Self {
        Self { exit: Exit::Done, again: None, cut_off: 0 }
    }
}

/// The commands of the session on the screen, which end with the program.
#[derive(Clone, Default)]
struct OnScreen(Arc<Mutex<Option<Background>>>);

impl OnScreen {
    fn is_now(&self, started: &Started) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(started.background.clone());
    }

    fn take(&self) -> Option<Background> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Carries commands to the session and events back.
async fn relay(
    args: RunArgs,
    (waiting, paying): (Waiting, Paying),
    has_task: bool,
    inbox: Inbox,
    mut commands: mpsc::Receiver<Command>,
    background: OnScreen,
) -> Over {
    let mut now = match start(&args).await {
        Ok(mut started) => {
            paying.hold(started.payer.take());
            Current::show(started, &inbox, &waiting)
        }
        Err(Failure { exit, message }) => {
            let body = EventBody::Error { kind: ErrorKind::Internal, message: message.clone(), url: None };
            paying.hold(None);
            if exit == Exit::SignIn {
                inbox.trouble(Paying::no_start(&message));
            }
            inbox.send(Event { seq: 0, at: 0, agent_id: None, body });
            // The person reads it, and leaves when they want to.
            while commands.recv().await.is_some_and(|command| command != Command::Shutdown) {}
            return Over { exit, again: None, cut_off: 0 };
        }
    };
    background.is_now(&now.started);
    // Beside the first frames: nobody should find out by typing in vain.
    let (asked, answered) = (paying.clone(), inbox.clone());
    tokio::spawn(async move { asked.trouble().await.into_iter().for_each(|help| answered.trouble(help)) });
    let (called, calls) = watch::channel(0);
    let (warner, warned) = (paying.clone(), inbox.clone());
    tokio::spawn(async move { warner.warn_once(calls, |text| warned.send(notice(text))).await });
    let mut takeover = Takeover::look_for(&args, has_task || now.was_used, &now.started);
    let (mut is_leaving, mut cut_off) = (false, 0);
    let mut look_again = tokio::time::interval(effort::LOOK_AGAIN);
    loop {
        tokio::select! {
            () = crate::presence::TERMINAL.came() => now.started.effort.open_early(),
            _ = look_again.tick(), if now.started.effort.may_change() => {
                if let Some(event) = now.started.effort.look_again() {
                    if now.started.facts.event(&event) {
                        now.tell.send_replace(now.started.facts.clone());
                    }
                    inbox.send(event);
                }
            }
            event = now.started.session.next_event() => match event {
                Some(event) => {
                    cut_off += usize::from(matches!(event.body, EventBody::AgentFinished { cut_off: true, .. }));
                    for mut event in now.started.effort.of(event).into_iter().flatten() {
                        if let EventBody::Notice { text } = &mut event.body {
                            let Some(shown) = plan_credits::once(text, "/usage") else { continue };
                            *text = shown;
                        }
                        if matches!(event.body, EventBody::UsageUpdated { .. }) {
                            called.send_modify(|count| *count += 1);
                        }
                        if now.started.facts.event(&event) {
                            now.tell.send_replace(now.started.facts.clone());
                        }
                        if let Some((request_id, path, change)) = preview::of(&event.body).await {
                            inbox.preview(request_id, path, change);
                        }
                        inbox.send(shortened(event));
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
                now.started.is_copy &= changes_nothing(&command);
                match command {
                    Command::TakeOver { id } => {
                        if let Some((mut next, prompt)) = takeover.go_on(&id, &inbox).await {
                            // The same settings, so it was all said before.
                            next.live.news();
                            paying.hold(next.payer.take());
                            let next = Current::show(next, &inbox, &waiting);
                            let old = std::mem::replace(&mut now, next).started;
                            background.is_now(&now.started);
                            // Nothing was said in it, so it leaves no trace.
                            tokio::spawn(takeover::end(old, true));
                            now.was_used = true;
                            now.started.session.send(prompt).await;
                        }
                    }
                    Command::ShowTakeover { id } => takeover.show(&id, &inbox).await,
                    Command::DeclineTakeover { id } => takeover.decline(&id, &inbox),
                    command => {
                        // Work in this session, also a command of the person's own, isn't left behind.
                        if matches!(command, Command::Prompt { .. } | Command::RunOwn(_)) {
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
    let Started { id, is_copy, writer, .. } = now.started;
    if is_copy {
        tokio::task::spawn_blocking(move || writer.discard()).await.ok();
    }
    Over { exit: Exit::Done, again: id.filter(|_| now.was_used && !is_copy), cut_off }
}

/// After these alone nobody misses the session. A new one is on the other side: it counts as work.
fn changes_nothing(command: &Command) -> bool {
    matches!(
        command,
        Command::Shutdown
            | Command::Interrupt
            | Command::Usage
            | Command::Context
            | Command::SetModel { .. }
            | Command::SetEffort { .. }
            | Command::SetPermissionMode { .. }
            | Command::PlanRewind { .. }
            | Command::ShowTakeover { .. }
            | Command::DeclineTakeover { .. }
    )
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
        before.into_iter().for_each(|event| inbox.send(event));
        started.live.news().into_iter().for_each(|text| inbox.send(notice(text)));
        let held = std::mem::take(&mut started.held);
        let root = started.config.project().root.clone();
        let desk = started.servers.take().map(|servers| Desk::open(servers, root, inbox.clone()));
        // Rings when the settings were written from the screen.
        let saved = Arc::new(Notify::new());
        let about = status::About {
            start: started.start.clone(),
            live: Arc::clone(&started.live),
            hooks: std::mem::take(&mut started.hooks),
            is_bare: started.is_bare,
        };
        inbox.hold(waiting.hold(started.config.clone(), held, about, desk, Arc::clone(&saved)));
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
        let (tell, told) = watch::channel(started.facts.clone());
        let folder = started.facts.folder().to_owned();
        tokio::spawn(pull_request::keep(folder, told.clone(), inbox.clone()));
        tokio::spawn(own_line::keep(Arc::clone(&started.live), saved, told, inbox.clone()));
        Self { started, was_used, tell }
    }
}
