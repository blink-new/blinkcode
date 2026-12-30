//! What runs when no command is given: the screen, joined to a session.
//!
//! The screen opens at once. The session is put together meanwhile, and what the person types
//! before it is ready waits for it.

mod blink_page;
mod changes;
mod commands;
mod connecting;
mod earlier;
mod effort;
mod first_start;
mod folder;
mod look;
mod own_line;
mod paying;
mod preview;
mod status;
mod trust;

use std::{future::Future, io::IsTerminal, path::PathBuf, sync::Arc, time::Duration};

use blinkcode_config::{Config, Paths};
use blinkcode_engine::Session;
use blinkcode_protocol::{Command, ErrorKind, Event, EventBody, Part, PermissionMode};
use blinkcode_tui::{
    App, CustomCommand, Ended, HeldBack, Inbox, Input, Look, Options, Setup, end_by, run_plain,
};
use clap::Args;
use effort::RealEffort;
use folder::Folder;
use paying::Paying;
use tempfile::TempDir;
use tokio::sync::{mpsc, watch};
use trust::Waiting;

use crate::{
    exit::Exit,
    headless::{args::RunArgs, stdin::read_pipe},
    out,
    session::{Assembled, Failure, Request, assemble},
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
    let mut waits = piped.filter(|text| !text.trim().is_empty());
    loop {
        match one_session(&args, screen, &wanted, waits.take()) {
            Next::Leave(exit) => return exit,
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
}

/// What the settings say about the screen, read once.
struct Wanted {
    inline: bool,
    no_mouse: bool,
    look: Look,
    /// Modes that are not allowed here.
    forbidden: Vec<PermissionMode>,
}

fn one_session(args: &RunArgs, screen: &ScreenArgs, wanted: &Wanted, waits: Option<String>) -> Next {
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
        ..Options::default()
    });
    app.set_look(wanted.look.clone());
    if let Some(text) = waits {
        app.input(Input::Paste(text));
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
    let plain = screen.plain || setup.term == "dumb";
    let plain = plain.then(|| wanted.forbidden.clone());
    show(app, &setup, &inbox, plain, first, start(args.clone(), waiting, paying))
}

/// Without its folder there is no log, and the screen works all the same.
fn make_folder_of(file: &std::path::Path) -> bool {
    file.parent().is_some_and(|folder| std::fs::create_dir_all(folder).is_ok())
}

/// A session, and what the screen shows before its first event.
struct Started {
    session: Session,
    /// How to come back to it. `None` when it leaves no file.
    id: Option<String>,
    before: Vec<Event>,
    /// What the project would run, and may not yet.
    held: HeldBack,
    effort: RealEffort,
    commands: Vec<CustomCommand>,
    /// What the person's own status line is told, and the settings that name its command.
    facts: own_line::Facts,
    config: Config,
    paying: Paying,
    /// Temporary files of a session that leaves none behind.
    _scratch: Option<TempDir>,
}

async fn start(args: RunArgs, waiting: Waiting, paying: Paying) -> Result<Started, Failure> {
    let Assembled { session, session_id, start, notes, scratch, client, effort, config, held, skills, payer } =
        assemble(Request { args: &args, attended: true }).await.inspect_err(|_| paying.hold(None))?;
    let mut before = Vec::new();
    if args.resume.is_some() || args.continue_last {
        before = earlier::events(&session_id);
    }
    let id = (!args.no_session_persistence).then_some(session_id);
    let effort = RealEffort::new(client, start["model"].as_str().unwrap_or_default(), effort);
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
    let notes = notes.into_iter().map(|text| EventBody::Notice { text });
    before.extend(notes.map(|body| Event { seq: 0, at: 0, agent_id: None, body }));
    let held = waiting.hold(config.clone(), held, start);
    paying.hold(payer);
    let commands = commands::of(skills);
    Ok(Started { session, id, before, held, effort, commands, facts, config, paying, _scratch: scratch })
}

/// Shows the session that `start` puts together, until the person leaves. In plain lines when
/// `plain` is there, with the modes that are not allowed.
fn show(
    app: App,
    setup: &Setup,
    inbox: &Inbox,
    plain: Option<Vec<PermissionMode>>,
    first: Option<String>,
    start: impl Future<Output = Result<Started, Failure>> + Send + 'static,
) -> Next {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            out::error(&format!("The program could not start its threads: {error}"));
            return Next::Leave(Exit::Failed);
        }
    };
    let (commands, received) = mpsc::channel(COMMAND_QUEUE);
    if let Some(text) = first {
        // The channel is new, so there is room.
        let _ = commands.try_send(Command::Prompt { parts: vec![Part::Text { text }] });
    }
    let session = runtime.spawn(relay(start, inbox.clone(), received));

    let send = move |command: Command| {
        // Full means that nothing has been taken for a long time, and the screen shows that.
        let _ = commands.try_send(command);
    };
    // `send` goes with the screen, which is how the session learns that nobody is there.
    let ended = match plain {
        Some(forbidden) => run_plain(inbox, forbidden, send),
        None => blinkcode_tui::run(app, setup, inbox, send),
    };
    let over = runtime.block_on(async { tokio::time::timeout(GOODBYE, session).await });
    if over.is_err() {
        out::note("Something was still running and has been stopped.");
    }
    runtime.shutdown_background();
    let Over { exit, again } = over.ok().and_then(Result::ok).unwrap_or_default();
    if let Some(id) = again.filter(|_| matches!(ended, Ok(Ended::Left))) {
        out::note(&format!("To go on: blinkcode --resume {id}"));
    }
    Next::Leave(match ended {
        Ok(Ended::Switched(session)) => return Next::Session(session),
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
}

impl Default for Over {
    fn default() -> Self {
        Self { exit: Exit::Done, again: None }
    }
}

/// Carries commands to the session and events back.
async fn relay(
    start: impl Future<Output = Result<Started, Failure>>,
    inbox: Inbox,
    mut commands: mpsc::Receiver<Command>,
) -> Over {
    let Started { session, id, before, held, mut effort, commands: own, mut facts, config, paying, _scratch } =
        match start.await {
            Ok(started) => started,
            Err(Failure { exit, message }) => {
                let body = EventBody::Error { kind: ErrorKind::Internal, message, url: None };
                inbox.send(Event { seq: 0, at: 0, agent_id: None, body });
                // The person reads it, and leaves when they want to.
                while commands.recv().await.is_some_and(|command| command != Command::Shutdown) {}
                return Over { exit, again: None };
            }
        };
    let mut was_used = before.iter().any(|event| matches!(event.body, EventBody::MessageAdded { .. }));
    before.into_iter().for_each(|event| inbox.send(event));
    inbox.hold(held);
    inbox.commands(own);
    let (tell, told) = watch::channel(facts.clone());
    tokio::spawn(own_line::keep(config, told, inbox.clone()));
    let (called, calls) = watch::channel(0);
    let warned = inbox.clone();
    tokio::spawn(async move {
        let say =
            |text| warned.send(Event { seq: 0, at: 0, agent_id: None, body: EventBody::Notice { text } });
        paying.warn_once(calls, say).await;
    });
    let mut is_leaving = false;
    loop {
        tokio::select! {
            event = session.next_event() => match event {
                Some(event) => {
                    for event in effort.of(event).into_iter().flatten() {
                        if facts.event(&event) {
                            tell.send_replace(facts.clone());
                        }
                        if let Some((request_id, path, change)) = preview::of(&event.body).await {
                            inbox.preview(request_id, path, change);
                        }
                        if matches!(event.body, EventBody::UsageUpdated { .. }) {
                            called.send_modify(|count| *count += 1);
                        }
                        inbox.send(event);
                    }
                }
                None => break,
            },
            command = commands.recv(), if !is_leaving => {
                // The screen is gone when no command can come any more.
                let command = command.unwrap_or(Command::Shutdown);
                is_leaving = command == Command::Shutdown;
                was_used |= matches!(command, Command::Prompt { .. });
                session.send(command).await;
            }
        }
    }
    inbox.close();
    Over { exit: Exit::Done, again: id.filter(|_| was_used) }
}
