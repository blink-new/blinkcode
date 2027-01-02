//! What runs when no command is given: the screen, joined to a session.
//!
//! The screen opens at once. The session is put together meanwhile, and what the person types
//! before it is ready waits for it.

mod changes;
mod chosen;
mod commands;
pub mod earlier;
mod effort;
mod favorites;
mod folder;
mod hooks;
mod ideas;
pub mod look;
mod model_list;
mod news;
mod own_line;
mod paying;
mod place;
mod preview;
mod pull_request;
mod reviews;
mod rules_page;
mod server_here;
pub mod servers;
mod settings;
mod status;
mod takeover;
mod trust;

use std::{
    collections::HashSet,
    io::IsTerminal,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_config::{Config, Paths};
use blinkcode_engine::Session;
use blinkcode_models::{Client, Providers};
use blinkcode_protocol::{Command, ErrorKind, Event, EventBody, Part, PermissionMode};
use blinkcode_store::{SessionWriter, Store};
use blinkcode_tools::Background;
use blinkcode_tui::{
    App, CustomCommand, Ended, Entrance, Help, Inbox, Look, Options, Sandbox, Setup, Unread, Words, end_by,
    mode_name, run_plain,
};
use chosen::{Chosen, Source};
use clap::Args;
use effort::RealEffort;
use folder::Folder;
pub use folder::{ago, branch};
use paying::Paying;
use serde_json::Value;
use server_here::ServerHere;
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
    first,
    headless::{
        args::{RunArgs, WHICH_SESSION},
        stdin::read_pipe,
    },
    mistakes, out, plan_credits,
    servers::Servers,
    session::{
        Assembled, Failure, GoesOn, Held, Live, Request, Switch, assemble, payer::Payer, who_pays::WhoPays,
    },
    sessions, worktree,
};

/// Commands a person can give before the session takes them. Nobody types faster.
const COMMAND_QUEUE: usize = 256;
/// How long the session may take to end its work after the screen has closed.
const GOODBYE: Duration = Duration::from_secs(2);
/// The first thing somebody does goes before what nobody waits for.
const AFTER_THE_START: Duration = Duration::from_secs(1);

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

    /// The prompt is a single word, which can be a command that somebody expects. It waits for Enter.
    #[arg(skip)]
    pub word_waits: bool,
}

pub fn run(mut args: RunArgs, screen: &ScreenArgs) -> Exit {
    let chooses = args.wants_the_list();
    if chooses && (args.fork_session || !std::io::stdout().is_terminal()) {
        out::error(WHICH_SESSION);
        return Exit::Usage;
    }
    if !std::io::stdout().is_terminal() {
        out::error("The screen needs a terminal. For a script, use `blinkcode -p \"your task\"`.");
        return Exit::Usage;
    }
    // Read before the first frame, which needs the colors. A mistake in the settings is reported
    // with the session.
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    // A screen without a session is of no use to anybody.
    let none = || (Exit::Usage, "No session to resume in this folder".to_owned());
    let missing = match &args.resume {
        _ if chooses => {
            args.resume = None;
            sessions::has_none(&here).then(none)
        }
        Some(text) => match sessions::look_for(text, &here) {
            Ok(()) => None,
            Err(why) => {
                out::error(&why);
                return Exit::Usage;
            }
        },
        None if args.continue_last => match sessions::has_last(&here) {
            Ok(true) => None,
            Ok(false) => Some(none()),
            Err(why) => Some((Exit::Failed, why)),
        },
        None => None,
    };
    if let Some((exit, why)) = missing {
        out::error(&format!("{why}. Run `blinkcode` to start a new session."));
        return exit;
    }
    let config = look::load(&here).ok();
    let mut setup = Setup::from_environment();
    setup.inline = screen.inline || config.as_ref().is_some_and(look::is_inline);
    setup.no_mouse = config.as_ref().is_some_and(look::is_without_mouse);
    let mut wanted = Wanted {
        entrance: Entrance {
            folder: folder::name(&here),
            branch: folder::branch(&here),
            look: config.as_ref().map(look::of).unwrap_or_default(),
            setup,
            // Who asks for the scrollback by hand looks at a screen this time.
            plain: screen.plain || !screen.inline && config.as_ref().is_some_and(look::is_plain),
        },
        forbidden: config.as_ref().map(look::forbidden_modes).unwrap_or_default(),
    };
    // Lines without a screen are typed, and have no prompt in which something else could wait.
    let has_prompt = !wanted.entrance.plain && wanted.entrance.setup.term != "dumb";
    if !has_prompt && !std::io::stdin().is_terminal() {
        out::error(
            "Plain lines come from your keyboard. For text from a pipe, use `blinkcode -p \"your task\"`.",
        );
        return Exit::Usage;
    }
    if let Some(config) = &config
        && let Some(exit) = first::at_the_start(&mut args, config, &wanted.entrance)
    {
        return exit;
    }
    // `git diff | blinkcode`: what comes through the pipe waits in the prompt.
    let piped = if std::io::stdin().is_terminal() { None } else { read_pipe(true).unwrap_or_default() };
    let mut waits = piped.filter(|text| !text.trim().is_empty()).map(|text| Words::brought(&text));
    if screen.word_waits && has_prompt && waits.is_none() {
        waits = args.prompt.take().map(|word| Words::with(word, Vec::new()));
    }
    let mut goes_on = false;
    if chooses && wanted.entrance.plain {
        // Plain lines have no list to choose from.
        out::error(WHICH_SESSION);
        return Exit::Usage;
    }
    let mut chooses = chooses;
    let begins_with_earlier = args.resume.is_some() || args.continue_last;
    let mut chosen = if begins_with_earlier { Source::File(None) } else { Source::Start };
    // `--worktree` has settled where the first one works.
    let mut is_settled = args.in_worktree;
    let (mut works_in, mut held) = (here, Vec::new());
    loop {
        if !std::mem::take(&mut is_settled) {
            place::settle(&args);
        }
        // It can go on in another folder than it was started in.
        if let Ok(here) = std::env::current_dir() {
            (wanted.entrance.folder, wanted.entrance.branch) = (folder::name(&here), folder::branch(&here));
            if here != works_in {
                let worktree = worktree::hold_here();
                args.in_worktree = worktree.is_some();
                held.push(worktree);
                works_in = here;
            }
        }
        let begins = Begins {
            waits: waits.take(),
            goes_on: std::mem::take(&mut goes_on),
            chooses: std::mem::take(&mut chooses),
            chosen: std::mem::take(&mut chosen),
        };
        match one_session(&args, screen, &wanted, begins) {
            Next::Leave(exit) => return exit,
            Next::Elsewhere { session, model, draft, waits_for_answer, look, chosen: before } => {
                wanted.entrance.look = look;
                chosen = Source::Before(before);
                args.model = model.or(args.model);
                (args.prompt, args.session_id, args.name) = (None, None, None);
                // A copy in which nothing was said is gone, and the one it was made of opens again.
                if session.is_some() {
                    args.resume = session;
                    (args.continue_last, args.fork_session) = (false, false);
                }
                goes_on = waits_for_answer && args.resume.is_some();
                waits = Some(draft);
            }
            Next::Session { session, draft, look, mode, chosen: before } => {
                waits = Some(draft);
                // The screen stays the same one.
                wanted.entrance.look = look;
                chosen = if session.is_some() { Source::File(Some(mode)) } else { Source::Before(before) };
                args.resume = session;
                (args.prompt, args.session_id, args.name) = (None, None, None);
                args.began.clear();
                (args.continue_last, args.fork_session) = (false, false);
            }
        }
    }
}

/// What comes after a session.
enum Next {
    Leave(Exit),
    /// That one, or a new one.
    Session {
        session: Option<String>,
        draft: Words,
        look: Look,
        /// What stood on the screen.
        mode: PermissionMode,
        /// What the person had set in the one before.
        chosen: Chosen,
    },
    /// The same one, if anything was said in it, with another model.
    Elsewhere {
        session: Option<String>,
        model: Option<String>,
        draft: Words,
        /// The last prompt got no answer, and is sent again.
        waits_for_answer: bool,
        look: Look,
        /// What else the person had set.
        chosen: Chosen,
    },
}

/// What the settings say about the screen, read once.
struct Wanted {
    entrance: Entrance,
    /// Modes that are not allowed here.
    forbidden: Vec<PermissionMode>,
}

/// How the screen of a session begins.
struct Begins {
    /// What waits in the prompt.
    waits: Option<Words>,
    goes_on: bool,
    /// With the list of earlier sessions open.
    chooses: bool,
    /// Where the person's choices come from.
    chosen: Source,
}

fn one_session(
    args: &RunArgs,
    screen: &ScreenArgs,
    wanted: &Wanted,
    Begins { waits, goes_on, chooses, chosen }: Begins,
) -> Next {
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let inbox = Inbox::new();
    let (waiting, paying) = (Waiting::default(), Paying::new(wanted.entrance.clone()));
    let mut app = App::new(Options {
        folder: folder::name(&here),
        branch: folder::branch(&here),
        budget_usd: args.max_budget_usd,
        still: screen.no_motion,
        can_undo: true,
        forbidden_modes: wanted.forbidden.clone(),
        mode_comes: true,
        ..Options::default()
    });
    app.set_look(wanted.entrance.look.clone());
    if let Some(words) = waits {
        app.begin_with(&words);
    }
    if chooses {
        app.choose_session();
    }
    let mut setup = wanted.entrance.setup.clone();
    if let Ok(paths) = Paths::from_env()
        && !args.no_session_persistence
    {
        setup.history = Some(paths.data.join("history.jsonl"));
        setup.log = Some(paths.data.join("logs").join("screen.log")).filter(|log| make_folder_of(log));
        news::once(&paths.data).into_iter().for_each(|news| inbox.news(news));
    }
    setup.host = Arc::new(Folder::new(here, waiting.clone(), paying.clone(), args.clone()));
    let first = args.prompt.clone().filter(|prompt| !prompt.trim().is_empty());
    // Without words, the prompt that waits in the session goes out again.
    let first = first.map(|text| vec![Part::Text { text }]).or(goes_on.then(Vec::new));
    let plain = wanted.entrance.plain || setup.term == "dumb";
    let plain = plain.then(|| wanted.forbidden.clone());
    show(app, &setup, &inbox, plain, first, (args.clone(), chosen), (waiting, paying))
}

/// Without its folder there is no log, and the screen works all the same.
fn make_folder_of(file: &std::path::Path) -> bool {
    file.parent().is_some_and(|folder| std::fs::create_dir_all(folder).is_ok())
}

/// Below the line that says how the copy is called.
const IN_A_COPY: &str = "The original is open in another window, which doesn't see what you say here";

/// A session, and what the screen shows before its first event.
struct Started {
    session: Arc<Session>,
    live: Arc<Live>,
    /// How to come back to it. `None` when it leaves no file.
    id: Option<String>,
    before: Vec<Event>,
    /// The name somebody gave it.
    name: Option<String>,
    /// Words that those events have only the beginning of.
    unread: Option<Unread>,
    held_by: Option<Box<dyn FnOnce() -> Held + Send + Sync>>,
    rules: Option<crate::session::Ledger>,
    /// Who pays, when that is a Blink account.
    payer: Option<Payer>,
    /// What the project would run, and may not yet.
    held: Vec<blinkcode_config::HeldBack>,
    /// The first line of the session, with what it has at hand.
    start: Value,
    /// The mode of the command line or the settings, to which the person can go.
    begins_in: PermissionMode,
    /// The mode it has from its first moment, when that isn't the same one.
    goes_on_in: Option<PermissionMode>,
    /// The kinds of agents, those of the person and ours.
    kinds: [Vec<(String, String)>; 2],
    is_bare: bool,
    /// The person's own commands and skills, for the list behind `/`.
    commands: Vec<CustomCommand>,
    effort: RealEffort,
    providers: Providers,
    has_stand_in: bool,
    who_pays: Arc<WhoPays>,
    switch: Switch,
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

/// With a task, that goes out before the person has read anything.
async fn start(args: &RunArgs, has_task: bool, goes_on: GoesOn) -> Result<Started, Failure> {
    let Assembled {
        session,
        session_id,
        start,
        scratch,
        config,
        model,
        live,
        held,
        skills,
        kinds,
        handles,
        ..
    } = assemble(Request {
        args,
        attended: true,
        has_screen: true,
        reads_first: !has_task,
        folder: None,
        priced: &[],
        goes_on: Some(goes_on),
    })
    .await?;
    let (mut before, mut unread) = (Vec::new(), None);
    let mut name = args.name.clone();
    if args.resume.is_some() || args.continue_last {
        (before, unread) = earlier::for_the_screen(&session_id);
        // What an earlier program still had in the background isn't ours to show or to stop.
        let ends = |event: &Event| match &event.body {
            EventBody::BackgroundFinished { id, note, .. } if !note.is_empty() => Some(id.clone()),
            _ => None,
        };
        let ended: HashSet<String> = before.iter().filter_map(ends).collect();
        before.retain(|event| match &event.body {
            EventBody::BackgroundStarted { id, .. } => ended.contains(id),
            // What it was summarising when it was closed is summarised by nobody.
            EventBody::CompactionStarted => false,
            _ => true,
        });
        name = folder::given_name(&session_id);
    }
    let id = (!args.no_session_persistence).then(|| session_id.clone());
    // The one it begins with. Another one can come later, and what is asked here is before that.
    let (_, client, _) = handles.providers.of(&model);
    let effort = RealEffort::new(handles.providers.clone(), &start, handles.effort);
    // A session that goes on doesn't say again what it runs on.
    let facts =
        [("model_changed", "model"), ("permission_mode_changed", "mode"), ("effort_changed", "effort")];
    // Of two modes this is the one that tells how far the person may go. The session says the other one itself.
    let begins_in = serde_json::json!(handles.begins_in);
    for (kind, field) in facts {
        let value = if field == "mode" { &begins_in } else { &start[field] };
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
        name,
        unread,
        held_by: handles.held_by,
        rules: handles.rules,
        payer: handles.payer,
        held,
        commands: commands::of(skills),
        effort,
        providers: handles.providers,
        has_stand_in: handles.has_stand_in,
        who_pays: handles.who_pays,
        switch: handles.switch,
        start,
        begins_in: handles.begins_in,
        goes_on_in: handles.goes_on_in,
        kinds,
        is_bare: args.bare,
        facts,
        config,
        client,
        model,
        servers: handles.servers,
        background: handles.background,
        writer: handles.writer,
        is_copy: handles.is_copy,
        _scratch: scratch,
    })
}

/// What this command would send to a model, as it was typed.
fn goes_out(command: &Command) -> Option<Vec<Part>> {
    let (name, words) = match command {
        Command::Prompt { parts } => return Some(parts.clone()),
        Command::Goal { words } => ("goal", words),
        Command::Loop { words } => ("loop", words),
        Command::Schedule { words } => ("schedule", words),
        Command::Compact { instructions } => {
            ("compact", instructions.as_ref().unwrap_or(const { &String::new() }))
        }
        _ => return None,
    };
    Some(vec![Part::Text { text: format!("/{name} {words}").trim_end().to_owned() }])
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
    start: (RunArgs, Source),
    (waiting, paying): (Waiting, Paying),
) -> Next {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            out::error(&format!("Blink Code couldn't start its worker threads: {error}"));
            return Next::Leave(Exit::Failed);
        }
    };
    let (commands, received) = mpsc::channel(COMMAND_QUEUE);
    let (has_task, args) = (first.is_some(), start.0.clone());
    if let Some(parts) = first {
        // The channel is new, so there is room.
        let _ = commands.try_send(Command::Prompt { parts });
    }
    let background = OnScreen::default();
    let relayed =
        relay(start, (waiting, paying.clone()), has_task, inbox.clone(), received, background.clone());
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
        out::note(&format!("To go on: {}", args.to_come_back(id)));
    }
    Next::Leave(match ended {
        Ok(Ended::Switched { session, draft, look, mode }) => {
            // Also of a session that takes longer to end than anybody waits.
            return Next::Session { session, draft, look, mode, chosen: background.chosen().clone() };
        }
        Ok(Ended::Elsewhere { draft, goes_on, look }) => {
            let (model, chosen) = (paying.chosen(), background.chosen().clone().with_another_model());
            let waits_for_answer = goes_on;
            return Next::Elsewhere { session: again, model, draft, waits_for_answer, look, chosen };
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

/// The session on the screen: its commands, which end with the program, and what the person has set for it.
#[derive(Clone, Default)]
struct OnScreen {
    background: Arc<Mutex<Option<Background>>>,
    chosen: Arc<Mutex<Chosen>>,
}

impl OnScreen {
    fn is_now(&self, started: &Started) {
        *self.background.lock().unwrap_or_else(PoisonError::into_inner) = Some(started.background.clone());
    }

    fn take(&self) -> Option<Background> {
        self.background.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn chosen(&self) -> MutexGuard<'_, Chosen> {
        self.chosen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Who is paid for the model of now: the plan, or the provider while nobody has said which plan it is.
fn name_payer(paying: &Paying, switch: &Switch, inbox: &Inbox) {
    inbox.payer(Some(paying.plan().unwrap_or_else(|| switch.title())));
}

/// Asks the account who it is and what it has left, and tells the screen. Gives what is wrong with it.
fn look_at_account(
    paying: &Paying,
    inbox: &Inbox,
    who_pays: &Arc<WhoPays>,
) -> impl Future<Output = Option<Help>> + Send + 'static {
    let (paying, inbox, who_pays) = (paying.clone(), inbox.clone(), Arc::clone(who_pays));
    let of_plan = paying.clone();
    tokio::spawn(async move { of_plan.look_at_plan().await });
    async move {
        let help = paying.trouble().await;
        // The answer names the plan as well.
        paying.plan().into_iter().for_each(|plan| inbox.payer(Some(plan)));
        who_pays.began_with(paying.left());
        inbox.pays_in(who_pays.credits_for_a_dollar());
        help
    }
}

/// Carries commands to the session and events back.
async fn relay(
    (args, source): (RunArgs, Source),
    (waiting, paying): (Waiting, Paying),
    has_task: bool,
    inbox: Inbox,
    mut commands: mpsc::Receiver<Command>,
    background: OnScreen,
) -> Over {
    // From the shell there is a command line for it, and nothing stood on the screen before.
    let (is_its_own, shown) = match source {
        Source::Start => (false, None),
        Source::Before(before) => {
            *background.chosen() = before;
            (false, None)
        }
        Source::File(shown) => (true, shown),
    };
    // The command line goes before the session it opens, and not before those that come later.
    let as_left = !(is_its_own && shown.is_none() && args.mode().is_some());
    let goes_on = GoesOn { as_left, chosen: background.chosen().mode(), shown };
    let mut now = match start(&args, has_task, goes_on).await {
        Ok(mut started) => {
            if is_its_own {
                let chosen = Chosen::of(&started.before, &started.switch);
                *background.chosen() = if shown.is_none() { chosen.without(&args) } else { chosen };
            }
            paying.hold(started.payer.take(), started.switch.is_on_blink());
            Current::show(started, &inbox, &waiting)
        }
        Err(Failure { exit, message }) => {
            let body = EventBody::Error { kind: ErrorKind::Internal, message: message.clone(), url: None };
            paying.hold(None, false);
            inbox.no_session(exit == Exit::SignIn);
            if exit == Exit::SignIn {
                inbox.payer(None);
                inbox.trouble(Paying::no_start(&message));
            }
            inbox.send(Event { seq: 0, at: 0, agent_id: None, body });
            // The person reads it, and leaves when they want to.
            while commands.recv().await.is_some_and(|command| command != Command::Shutdown) {}
            return Over { exit, ..Over::default() };
        }
    };
    now.say_how_to_come_back(&args);
    background.is_now(&now.started);
    let mut chosen = background.chosen().clone();
    if is_its_own && now.started.has_stand_in {
        // The start has said so already.
        chosen = chosen.with_another_model();
    }
    let refused = chosen.take_refused(&now.started.live, &now.started.switch).await;
    refused.into_iter().for_each(|why| inbox.send(notice(why)));
    paying.goes_on(now.started.switch.new_payer(), now.started.switch.is_on_blink());
    name_payer(&paying, &now.started.switch, &inbox);
    chosen.goes_on_in(now.started.goes_on_in, is_its_own);
    *background.chosen() = chosen.clone();
    if is_its_own {
        // Nobody should find out by a file that was changed.
        let begins = now.started.begins_in;
        let (before, after) = (shown.unwrap_or(begins), chosen.mode().unwrap_or(begins));
        if after != before {
            let whose = if chosen.mode().is_some() { ", as in that session" } else { " in this session" };
            inbox.send(notice(format!("{}{whose}", mode_name(after))));
        }
    }
    for command in chosen.commands() {
        now.started.session.send(command).await;
    }
    // Beside the first frames: nobody should find out by typing in vain.
    let asked = look_at_account(&paying, &inbox, &now.started.who_pays);
    let answered = inbox.clone();
    tokio::spawn(async move { asked.await.into_iter().for_each(|help| answered.trouble(help)) });
    // Lists of all folders and their search have the sessions of programs that were killed, too. Nobody waits for it, and
    // neither does the end of the program. What was spent in the last days is for `/usage`, and comes after a moment of
    // rest: on a computer with two cores both together would hold up whoever opens a list at once.
    let refresh = || Store::open(Paths::from_env().ok()?.data).ok()?.refresh_index().ok();
    let of_week = paying.clone();
    let _ = std::thread::Builder::new().name("session-index".into()).spawn(move || {
        refresh();
        std::thread::sleep(AFTER_THE_START);
        of_week.week();
    });
    // While a new provider is made ready, events go on and later commands wait: the next prompt is
    // for the new model.
    let mut switching: Option<JoinHandle<Command>> = None;
    let (called, calls) = watch::channel(0);
    let (warner, warned) = (paying.clone(), inbox.clone());
    tokio::spawn(async move { warner.watch(calls, |text| warned.send(notice(text))).await });
    let mut server_here = ServerHere::default();
    server_here.look(now.started.effort.who_answers(), inbox.clone());
    let mut takeover = Takeover::look_for(&args, has_task || now.was_used, &now.started);
    let (mut is_leaving, mut cut_off) = (false, 0);
    let mut look_again = tokio::time::interval(effort::LOOK_AGAIN);
    // Given while the session started, so before the person could read that another model answers.
    let mut unread = if now.started.has_stand_in { commands.len() } else { 0 };
    loop {
        tokio::select! {
            () = crate::presence::TERMINAL.came() => now.started.effort.open_early(),
            // Whatever is wrong with the new one is said after the next prompt.
            () = now.started.who_pays.changed() => {
                let asked = look_at_account(&paying, &inbox, &now.started.who_pays);
                tokio::spawn(async move { asked.await; });
            }
            ready = async { switching.as_mut()?.await.ok() }, if switching.is_some() => {
                switching = None;
                if let Some(command) = ready {
                    let switch = &now.started.switch;
                    let payer = switch.new_payer();
                    let is_new = payer.is_some();
                    paying.goes_on(payer, switch.is_on_blink());
                    name_payer(&paying, switch, &inbox);
                    if is_new {
                        let asked = look_at_account(&paying, &inbox, &now.started.who_pays);
                        tokio::spawn(async move { asked.await; });
                    }
                    now.started.session.send(command).await;
                }
            }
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
                    waiting.event(&event);
                    cut_off += usize::from(matches!(event.body, EventBody::AgentFinished { cut_off: true, .. }));
                    background.chosen().event(&event);
                    if event.agent_id.is_none() && matches!(event.body, EventBody::ModelChanged { .. }) {
                        server_here.look(now.started.effort.who_answers(), inbox.clone());
                    }
                    for event in now.started.effort.of(event).into_iter().flatten() {
                        let paid = plan_credits::first_time(&event.body, "/usage");
                        if matches!(event.body, EventBody::UsageUpdated { .. }) {
                            called.send_modify(|count| *count += 1);
                            inbox.pays_in(now.started.who_pays.credits_for_a_dollar());
                        }
                        if now.started.facts.event(&event) {
                            now.tell.send_replace(now.started.facts.clone());
                        }
                        let may_have_changed = now.changing.event(&event.body);
                        if may_have_changed {
                            inbox.work_may_be_new();
                            now.changed.send_replace(());
                            inbox.branch(folder::branch(Path::new(now.started.facts.folder())));
                        }
                        if let Some((request_id, path, change)) = preview::of(&event.body).await {
                            inbox.preview(request_id, path, change.text, change.is_new);
                        }
                        inbox.send(shortened(event));
                        // Nothing of the conversation, so it goes with the next key.
                        paid.into_iter().for_each(|text| inbox.say_once(text));
                    }
                    now.started.live.news().into_iter().for_each(|text| inbox.send(notice(text)));
                    now.count_notes(&inbox);
                }
                None => break,
            },
            card = takeover.found() => inbox.send(card),
            command = commands.recv(), if !is_leaving && switching.is_none() => {
                // The screen is gone when no command can come any more.
                let command = command.unwrap_or(Command::Shutdown);
                is_leaving = command == Command::Shutdown;
                // Whoever chooses a model knows which one it is.
                unread = if matches!(command, Command::SetModel { .. }) { 0 } else { unread };
                if unread > 0 {
                    unread -= 1;
                    if let Some(parts) = goes_out(&command) {
                        let body = EventBody::PromptsReturned { prompts: vec![parts], reason: None };
                        inbox.send(Event { seq: 0, at: 0, agent_id: None, body });
                        continue;
                    }
                }
                let begins_work = matches!(
                    command,
                    Command::Prompt { .. }
                        | Command::RunOwn(_)
                        | Command::Goal { .. }
                        | Command::Loop { .. }
                        | Command::Schedule { .. }
                );
                now.was_used |= begins_work;
                now.started.is_copy &= changes_nothing(&command);
                now.say_how_to_come_back(&args);
                match command {
                    Command::TakeOver { id } => {
                        if let Some((mut next, prompt)) = takeover.go_on(&id, &inbox).await {
                            // The same settings, so it was all said before.
                            next.live.news();
                            paying.hold(next.payer.take(), next.switch.is_on_blink());
                            let next = Current::show(next, &inbox, &waiting);
                            let old = std::mem::replace(&mut now, next).started;
                            background.is_now(&now.started);
                            // Nothing was said in it, so it leaves no trace.
                            tokio::spawn(takeover::end(old, true));
                            now.was_used = true;
                            // What the person has chosen until now comes along, before anything runs.
                            let chosen = background.chosen().clone();
                            for command in chosen.commands() {
                                let command = now.started.switch.ready(command).await;
                                now.started.session.send(command).await;
                            }
                            now.say_how_to_come_back(&args);
                            now.started.session.send(prompt).await;
                        }
                    }
                    Command::ShowTakeover { id } => takeover.show(&id, &inbox).await,
                    Command::DeclineTakeover { id } => takeover.decline(&id, &inbox),
                    Command::SetModel { .. } => {
                        let switch = now.started.switch.clone();
                        switching = Some(tokio::spawn(async move { switch.ready(command).await }));
                    }
                    command => {
                        // Work in this session, also a command of the person's own, isn't left behind.
                        if begins_work || matches!(command, Command::RunOwn(_)) {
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
    /// So many notes about the set-up the start page names.
    notes: usize,
    /// The facts for the person's own status line.
    tell: watch::Sender<own_line::Facts>,
    /// Rings when files may have changed.
    changed: watch::Sender<()>,
    changing: changes::Changing,
}

impl Current {
    fn show(mut started: Started, inbox: &Inbox, waiting: &Waiting) -> Self {
        let before = std::mem::take(&mut started.before);
        started.name.take().into_iter().for_each(|name| inbox.named(name));
        let is_use = |body: &EventBody| {
            matches!(
                body,
                EventBody::MessageAdded { .. }
                    | EventBody::OwnStarted { .. }
                    | EventBody::Goal { .. }
                    | EventBody::Scheduled { .. }
            )
        };
        let was_used = before.iter().any(|event| is_use(&event.body));
        // An earlier conversation ends with what was said last, and not with what the start has to say.
        started.live.news().into_iter().for_each(|text| inbox.send(notice(text)));
        started.unread.take().into_iter().for_each(|unread| inbox.unread(unread));
        inbox.earlier(before);
        let held = std::mem::take(&mut started.held);
        let root = started.config.project().root.clone();
        let desk = started.servers.take().map(|servers| Desk::open(servers, root, inbox.clone()));
        // Rings when the settings were written from the screen.
        let saved = Arc::new(Notify::new());
        let about = status::About {
            start: started.start.clone(),
            live: Arc::clone(&started.live),
            kinds: started.kinds.clone(),
            is_bare: started.is_bare,
            masker: started.session.masker(),
            rules: started.rules.clone(),
            providers: started.providers.clone(),
            model: None,
        };
        inbox.hold(waiting.hold(started.config.clone(), held, about, desk, Arc::clone(&saved)));
        inbox.commands(std::mem::take(&mut started.commands));
        inbox.agents(std::mem::take(&mut started.kinds));
        if let Some(held_by) = started.held_by.take() {
            let inbox = inbox.clone();
            // Whatever the mode is now: another one is one key away.
            tokio::task::spawn_blocking(move || {
                inbox.sandbox(match held_by() {
                    Held::Sandbox { may_leave } => Sandbox::Holds { may_leave },
                    Held::Outside(_) => Sandbox::Missing,
                    Held::NoneRuns(why) => Sandbox::NothingRuns(why),
                });
            });
        }
        let (tell, told) = watch::channel(started.facts.clone());
        let folder = started.facts.folder().to_owned();
        tokio::spawn(pull_request::keep(folder, told.clone(), inbox.clone()));
        let (changed, rings) = watch::channel(());
        let (root, session) = (started.config.project().root.clone(), Arc::downgrade(&started.session));
        tokio::spawn(changes::keep(root, session, rings, inbox.clone(), waiting.clone()));
        tokio::spawn(own_line::keep(Arc::clone(&started.live), saved, told, inbox.clone()));
        let mut current =
            Self { started, was_used, notes: 0, tell, changed, changing: changes::Changing::default() };
        if let Some(line) = current.started.live.take_headline().filter(|_| !was_used) {
            inbox.others_have(line.what, line.place);
        }
        current.count_notes(inbox);
        current
    }

    /// For the line with which the program ends when something of ours breaks.
    fn say_how_to_come_back(&self, args: &RunArgs) {
        let id = self.started.id.as_ref().filter(|_| self.was_used);
        mistakes::goes_on_with(id.map(|id| args.to_come_back(id)));
    }

    /// The start page says how many notes about the set-up there are. A conversation that goes on doesn't.
    fn count_notes(&mut self, inbox: &Inbox) {
        let count = self.started.live.count_of_notes();
        if !self.was_used && count != self.notes {
            self.notes = count;
            inbox.set_up(count);
        }
    }
}
