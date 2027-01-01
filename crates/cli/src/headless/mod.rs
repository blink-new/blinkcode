//! A run without the screen: events in, text or JSON out, and an exit code that says how it
//! ended.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use blinkcode_engine::Session;
use blinkcode_protocol::{
    Command, Cost, ErrorKind, Event, EventBody, GoalEnd, Message, Part, PermissionMode, Receipt, Role,
    Schedule, ToolCall, TurnOutcome, Usage, When,
};
use blinkcode_tools::{Background, LeftRunning};
use blinkcode_tui::{count, effort_name};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    exit::Exit,
    interactive::{self, status},
    mistakes,
    out::{self, error, note},
    plan_credits,
    servers::Servers,
    session::{self, Assembled, Failure, Held, Live, Request, Switch, payer::Payer},
    streams::{Printer, Signals},
};

pub mod args;
mod commands;
mod context;
mod lines;
mod receipt;
mod schema;
pub mod stdin;

use args::{InputFormat, OutputFormat, RunArgs, WHICH_SESSION};
use commands::{Does, Here};
use lines::{Heard, Lines, Order};
use schema::{CORRECTIONS, Schema};

/// A prompt that came once, as planned, is no news.
const ON_TIME: &str = "its time has come";
/// How long a run waits for background commands that say nothing.
const BACKGROUND: Duration = Duration::from_secs(10 * 60);

/// Runs the task of the command line on a runtime of its own and says how it ended.
pub fn main(args: RunArgs) -> Exit {
    start(args, false)
}

/// The same for a review, which has an exit code of its own when it finds something.
pub fn review(args: RunArgs) -> Exit {
    start(args, true)
}

fn start(args: RunArgs, is_review: bool) -> Exit {
    let format = args.output_format;
    if args.wants_the_list() {
        return fail(format, Exit::Usage, WHICH_SESSION);
    }
    if args.input_format == InputFormat::StreamJson && args.prompt.is_some() {
        return fail(format, Exit::Usage, "With --input-format stream-json the task comes through stdin.");
    }
    if let Some(option) = needs_events(&args).filter(|_| format != OutputFormat::StreamJson) {
        return fail(format, Exit::Usage, &format!("{option} needs --output-format stream-json."));
    }
    if args.attended && args.input_format != InputFormat::StreamJson {
        return fail(format, Exit::Usage, "--attended needs --input-format stream-json for the answers.");
    }
    let workers = thread::available_parallelism().map_or(2, |cores| cores.get().clamp(2, 8));
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(workers).enable_all().build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => return fail(format, Exit::Failed, &format!("Could not start: {error}")),
    };
    let exit = runtime.block_on(async {
        match prepare(args, is_review).await {
            Ok((session, input, options)) => run(session, input, options).await,
            Err(Failure { exit, message }) => fail(format, exit, &message),
        }
    });
    // A thread that still waits for a silent stdin must not hold the program.
    runtime.shutdown_background();
    exit
}

/// An option that only makes sense for somebody who reads events.
fn needs_events(args: &RunArgs) -> Option<&'static str> {
    [
        (args.include_partial_messages, "--include-partial-messages"),
        (args.include_hook_events, "--include-hook-events"),
        (args.replay_user_messages, "--replay-user-messages"),
        (args.attended, "--attended"),
    ]
    .into_iter()
    .find_map(|(is_given, option)| is_given.then_some(option))
}

/// What is wrong with the request itself comes first, before anything is read or paid.
async fn prepare(args: RunArgs, is_review: bool) -> Result<(Session, Input, Run), Failure> {
    let schema = args.output_schema.as_deref().map(Schema::read).transpose().map_err(Failure::usage)?;
    let input = match args.input_format {
        InputFormat::Text => {
            let attached = attached(&args)?;
            let task = stdin::read_task(args.prompt.as_deref()).map_err(Failure::usage)?;
            if let Some(why) = commands::refused_at_once(&task) {
                return Err(Failure::usage(why));
            }
            Input::Task(task, attached)
        }
        InputFormat::StreamJson => Input::Lines,
    };
    let Assembled {
        session,
        session_id,
        mut start,
        scratch,
        config,
        handles,
        live,
        skills,
        found,
        kinds,
        ..
    } = session::assemble(Request {
        args: &args,
        attended: args.attended,
        has_screen: false,
        reads_first: false,
        folder: None,
        priced: &[],
        goes_on: None,
    })
    .await?;
    // Only who reads the first line waits for this answer.
    if args.output_format == OutputFormat::StreamJson
        && let Some(held_by) = handles.held_by
        && let Ok(held) = tokio::task::spawn_blocking(held_by).await
    {
        let (name, why) = match held {
            Held::Sandbox { .. } => ("sandbox", None),
            Held::Outside(why) => ("outside", Some(why)),
            Held::NoneRuns(why) => ("none", Some(why)),
        };
        start["commands"] = json!(name);
        if let Some(why) = why {
            start["commands_because"] = json!(why);
        }
    }
    let come_back = args.to_come_back(&session_id);
    let input = match input {
        Input::Task(task, attached) => {
            let skills = interactive::commands::of(&skills);
            let about = status::About {
                start: start.clone(),
                live: Arc::clone(&live),
                kinds,
                is_bare: args.bare,
                masker: session.masker(),
                rules: handles.rules,
                providers: handles.providers,
                model: None,
            };
            let servers = handles.servers.as_ref();
            let here = Here { about, config: &config, skills: &skills, found: &found, servers };
            match what_it_does(task, attached, &args, &here).await {
                Ok(input) => input,
                Err(why) => {
                    session.send(Command::Shutdown).await;
                    while session.next_event().await.is_some() {}
                    return Err(Failure::usage(why));
                }
            }
        }
        other => other,
    };
    let run = Run {
        _scratch: scratch,
        format: args.output_format,
        is_review,
        partial_messages: args.include_partial_messages,
        hook_events: args.include_hook_events,
        takes_lines: args.input_format == InputFormat::StreamJson,
        echo: args.replay_user_messages,
        schema,
        output_file: args.output_last_message,
        verbose: args.verbose,
        max_time: args.max_time,
        keep_running: false,
        background: handles.background,
        payer: handles.payer,
        servers: handles.servers,
        session_id,
        come_back,
        start,
        switch: handles.switch,
        live,
    };
    Ok((session, input, run))
}

/// A task is for the model, unless it is a command.
async fn what_it_does(
    task: String,
    attached: Option<String>,
    args: &RunArgs,
    here: &Here<'_>,
) -> Result<Input, String> {
    Ok(match commands::read(&task, here, args) {
        Does::Prompt => Input::Task(task, attached),
        Does::Plan(what) => Input::Plan(what, attached),
        Does::Engine(command) => Input::Command(command),
        Does::Says(page) => Input::Said(commands::words(page, here).await?),
        Does::Not(why) => return Err(why),
    })
}

struct Run {
    /// Temporary files, deleted when the run is over.
    _scratch: Option<TempDir>,
    format: OutputFormat,
    is_review: bool,
    partial_messages: bool,
    hook_events: bool,
    /// The prompts come as lines, as many as somebody wants to send.
    takes_lines: bool,
    /// Print each prompt of stdin back when it is sent.
    echo: bool,
    schema: Option<Schema>,
    output_file: Option<PathBuf>,
    verbose: bool,
    max_time: Option<Duration>,
    /// Background commands live on by themselves, so nothing waits for them.
    keep_running: bool,
    background: Background,
    /// Who pays, when that is a Blink account.
    payer: Option<Payer>,
    servers: Option<Servers>,
    session_id: String,
    /// The command that opens it again.
    come_back: String,
    /// The first line of stream-json: what this run has at hand.
    start: Value,
    switch: Switch,
    live: Arc<Live>,
}

impl Run {
    /// Whether each prompt gets a result of its own.
    fn has_many_prompts(&self) -> bool {
        self.takes_lines && self.format == OutputFormat::StreamJson
    }
}

enum Input {
    /// The words of the person, and the files that go with them.
    Task(String, Option<String>),
    /// The same, and it plans first.
    Plan(String, Option<String>),
    Command(Command),
    /// The answer is there already.
    Said(String),
    /// Commands, one JSON object a line, until stdin ends.
    Lines,
}

/// Does the work and prints it. The session is over when this returns.
async fn run(session: Session, input: Input, run: Run) -> Exit {
    let mut signals = Signals::listen();
    let mut again = signals.clone();
    let background = run.background.clone();
    let exit = tokio::select! {
        biased;
        // Asked a second time, it says nothing more.
        exit = again.after(1) => exit,
        exit = work(session, input, run, &mut signals) => exit,
    };
    background.over().await;
    exit
}

async fn work(session: Session, input: Input, run: Run, signals: &mut Signals) -> Exit {
    let mut printer = Printer::start();
    let mut report = Report::default();
    let began = Instant::now();
    if run.format == OutputFormat::StreamJson {
        printer.line(run.start.to_string()).await;
    }
    let forced = drive(&session, input, &run, &mut report, &mut printer, (signals, began)).await;
    leave(&session, &run, &mut report, forced.is_none()).await;
    session.send(Command::Shutdown).await;
    while let Some(event) = session.next_event().await {
        show(&event, &run, &mut report, &mut printer).await;
    }
    let mut exit = forced.unwrap_or_else(|| report.exit());
    if run.is_review && exit == Exit::Done && report.has_findings() {
        exit = Exit::Findings;
    }
    finish(&session, &run, &report, exit, began.elapsed(), &mut printer).await;
    if printer.close().await { exit } else { Exit::ReaderGone }
}

/// What a shell would leave running, we leave running, and say so. The rest ends with this run.
async fn leave(session: &Session, run: &Run, report: &mut Report, is_done: bool) {
    // A session that is not kept takes its files with it.
    report.left = run.background.leave(is_done, run._scratch.is_some()).await;
    for left in &report.left {
        report.late.remove(&left.id);
        session.tell(EventBody::BackgroundLeft { id: left.id.clone() });
        let command = left.command.lines().next().unwrap_or_default();
        let end = end_of(left).map(|end| format!(" End it with `{end}`.")).unwrap_or_default();
        let file = left.file.as_ref().map_or_else(
            || " Its output is lost from here on.".to_owned(),
            |file| format!(" It prints to {}.", file.display()),
        );
        out::literal_note(&format!("{} goes on after this run: {command}.{end}{file}", left.id));
    }
    for (id, title) in &report.late {
        out::literal_note(&format!("{id} still ran and ends with this run: {title}"));
    }
}

fn end_of(left: &LeftRunning) -> Option<String> {
    left.group.map(|group| format!("kill -- -{group}"))
}

/// Reads events until the work is done. Returns the exit code when something other than the
/// last turn decides it.
async fn drive(
    session: &Session,
    input: Input,
    run: &Run,
    report: &mut Report,
    printer: &mut Printer,
    (signals, began): (&mut Signals, Instant),
) -> Option<Exit> {
    let mut lines = Lines::default();
    match input {
        Input::Task(task, attached) => {
            session.send(with_all(task, attached, run)).await;
        }
        Input::Plan(task, attached) => {
            session.send(Command::SetPermissionMode { mode: PermissionMode::Plan }).await;
            session.send(with_all(task, attached, run)).await;
        }
        Input::Command(command) => {
            if let (Command::Context, Some(servers)) = (&command, &run.servers) {
                // They have only begun to start, and what they add is asked for. A screen shows them later.
                servers.mcp.settled(session::PATIENCE).await;
            }
            // What was said until now is no answer to it.
            while let Some(event) = session.try_next_event() {
                show(&event, run, report, printer).await;
            }
            report.shows = Shows::of(&command);
            session.send(run.switch.ready(command).await).await;
        }
        Input::Said(words) => {
            report.answer = words;
            return None;
        }
        Input::Lines => lines = Lines::read(),
    }
    let mut forced: Option<Exit> = None;
    let out_of_time = tokio::time::sleep(run.max_time.unwrap_or(Duration::from_secs(u32::MAX.into())));
    tokio::pin!(out_of_time);
    let quiet = tokio::time::sleep(BACKGROUND);
    tokio::pin!(quiet);
    loop {
        if forced.is_none() && report.questions > 0 && !lines.is_open() {
            report.error = Some((ErrorKind::BadRequest, "Nobody is left on stdin to answer.".into(), None));
            forced = Some(Exit::Failed);
            session.send(Command::Interrupt).await;
        }
        let waits_for_background = report.agents > 0
            || !report.schedules.is_empty()
            || !report.background.is_empty() && !run.keep_running;
        let event = tokio::select! {
            biased;
            exit = signals.after(0), if forced.is_none() => {
                forced = Some(exit);
                session.send(Command::Interrupt).await;
                None
            }
            () = printer.reader_gone() => return Some(Exit::ReaderGone),
            () = &mut out_of_time, if forced.is_none() => {
                forced = Some(Exit::OutOfTime);
                session.send(Command::Interrupt).await;
                None
            }
            event = session.next_event() => match event {
                Some(event) => Some(event),
                None => return forced,
            },
            heard = lines.next(), if lines.is_open() && forced.is_none() => {
                match heard {
                    Heard::Order(order) => send(session, *order, run, printer).await,
                    Heard::Kept | Heard::End => {}
                    Heard::Wrong(problem) => {
                        report.error = Some((ErrorKind::BadRequest, problem, None));
                        return Some(Exit::Usage);
                    }
                }
                None
            }
            () = session.idle(),
                if forced.is_some() || lines.has_waiting() || (!lines.is_open() && !waits_for_background) =>
            {
                // The last events may have come while we asked.
                match (session.try_next_event(), lines.next_waiting().filter(|_| forced.is_none())) {
                    (Some(event), waiting) => {
                        lines.wait_again(waiting);
                        Some(event)
                    }
                    (None, Some(order)) => {
                        send(session, order, run, printer).await;
                        None
                    }
                    (None, None) => return forced,
                }
            }
            () = &mut quiet, if !lines.is_open() && !report.background.is_empty() && report.agents == 0 && !report.in_turn => {
                let count = report.background.len();
                note(&format!("{count} background commands said nothing for 10 minutes. This run doesn't wait longer."));
                return None;
            }
        };
        let Some(event) = event else { continue };
        quiet.as_mut().reset(tokio::time::Instant::now() + BACKGROUND);
        run.live.news().iter().for_each(|text| note(text));
        show(&event, run, report, printer).await;
        let ended = event.agent_id.is_none() && matches!(event.body, EventBody::TurnFinished { .. });
        if !ended || forced.is_some() {
            continue;
        }
        match run.schema.as_ref().map_or(Fit::Settled, |schema| report.hold_to(schema)) {
            Fit::Settled if run.has_many_prompts() => {
                let answer = report.words();
                let line = result(session, run, report, report.exit(), began.elapsed(), &answer);
                printer.line(line.to_string()).await;
                report.is_told = true;
            }
            Fit::Settled => {}
            Fit::Correct(problem) => {
                session.send(prompt(problem)).await;
            }
            Fit::GivenUp => return Some(Exit::Schema),
        }
    }
}

/// The words with everything that goes with them.
fn with_all(task: String, attached: Option<String>, run: &Run) -> Command {
    let schema = run.schema.as_ref().map(|schema| format!("\n\n{}", schema.instruction()));
    let texts = std::iter::once(task + &schema.unwrap_or_default()).chain(attached);
    Command::Prompt { parts: texts.map(|text| Part::Text { text }).collect() }
}

async fn send(session: &Session, order: Order, run: &Run, printer: &mut Printer) {
    if run.echo && order.line["type"] == "user" {
        let mut line = order.line;
        line["session_id"] = json!(run.session_id);
        line["isReplay"] = json!(true);
        printer.line(line.to_string()).await;
    }
    session.send(run.switch.ready(order.command).await).await;
}

/// `-f` and `-i` name files as `@` does in a prompt, and one that isn't there ends the run.
fn attached(args: &RunArgs) -> Result<Option<String>, Failure> {
    let files: Vec<&PathBuf> = args.file.iter().chain(&args.image).collect();
    if let Some(missing) = files.iter().find(|file| !file.exists()) {
        return Err(Failure::usage(format!("There is no file {} to attach.", missing.display())));
    }
    for file in &files {
        let is_picture = args.image.contains(file);
        check(file, is_picture).map_err(|why| Failure::usage(format!("{} {why}", file.display())))?;
    }
    let names: Vec<String> = files.iter().map(|file| format!("@\"{}\"", file.display())).collect();
    Ok((!names.is_empty()).then(|| format!("Attached: {}", names.join(" "))))
}

/// Whether a model can read this file. Asked before anything is paid.
fn check(file: &Path, as_picture: bool) -> Result<(), String> {
    if file.is_dir() && !as_picture {
        return Ok(());
    }
    let mut start = Vec::new();
    let read = std::fs::File::open(file).and_then(|file| file.take(8_192).read_to_end(&mut start));
    read.map_err(|error| format!("can't be read: {error}"))?;
    let is = |magic: &[u8]| start.starts_with(magic);
    let is_picture = is(b"\x89PNG") || is(b"\xff\xd8\xff") || is(b"GIF8") || is(b"BM") || is(b"RIFF");
    let is_text = !start.contains(&0) || is(b"\xff\xfe") || is(b"\xfe\xff");
    match as_picture {
        true if !is_picture => Err("is no picture. Attach it with -f.".into()),
        false if !is_picture && !is_text && !is(b"%PDF-") => {
            Err("is neither text nor a picture, so a model can't read it.".into())
        }
        _ => Ok(()),
    }
}

/// A time by the clock of this computer.
fn clock(millis: u64) -> String {
    let stamp = i64::try_from(millis).ok().and_then(|millis| jiff::Timestamp::from_millisecond(millis).ok());
    let time = stamp.unwrap_or_default().to_zoned_datetime(jiff::tz::TimeZone::system());
    time.strftime("%Y-%m-%d %H:%M").to_string()
}

/// What the person has to know before the first round: how often, until when, and for how much.
fn planned(schedule: &Schedule) -> String {
    let when = match &schedule.when {
        When::Every { seconds } => format!("comes every {seconds} s"),
        When::OwnPace => "comes when the agent says".into(),
        When::Once => format!("comes at {}", schedule.next.map(clock).unwrap_or_default()),
        When::Daily { hour, minute, zone } => format!("comes every day at {hour}:{minute:02} ({zone})"),
    };
    let until = schedule.until.map(|until| format!(", until {} at most", clock(until))).unwrap_or_default();
    format!("{} {when}{until}, for ${:.2} at most.", schedule.id, schedule.budget_usd)
}

/// Commands that are no prompt.
fn own_command(task: &str) -> Option<Command> {
    let task = task.trim();
    let (name, rest) = task.split_once(char::is_whitespace).unwrap_or((task, ""));
    match (name, rest.trim()) {
        ("/compact", "") => Some(Command::Compact { instructions: None }),
        ("/compact", wishes) => Some(Command::Compact { instructions: Some(wishes.to_owned()) }),
        ("/context", "") => Some(Command::Context),
        ("/usage" | "/cost", "") => Some(Command::Usage),
        ("/btw", question) if !question.is_empty() => Some(Command::Beside { question: question.to_owned() }),
        ("/goal", words) => Some(Command::Goal { words: words.to_owned() }),
        ("/loop", words) => Some(Command::Loop { words: words.to_owned() }),
        ("/schedule", words) => Some(Command::Schedule { words: words.to_owned() }),
        _ => None,
    }
}

fn prompt(text: String) -> Command {
    Command::Prompt { parts: vec![Part::Text { text }] }
}

/// What a command without work for the model answers with.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Shows {
    #[default]
    Nothing,
    /// What the engine says to it.
    Words,
    /// What it has changed. What the engine says is why it hasn't.
    Change,
}

impl Shows {
    fn of(command: &Command) -> Self {
        match command {
            Command::Goal { words } | Command::Schedule { words } if words.is_empty() => Self::Words,
            Command::Compact { .. } => Self::Words,
            Command::SetModel { .. } | Command::SetEffort { .. } => Self::Change,
            _ => Self::Nothing,
        }
    }
}

/// What is known about the run so far.
#[derive(Default)]
struct Report {
    shows: Shows,
    /// The last words of the main agent.
    answer: String,
    structured: Option<Value>,
    /// How often an answer did not fit the schema.
    misfits: u32,
    outcome: Option<TurnOutcome>,
    error: Option<(ErrorKind, String, Option<String>)>,
    /// What the engine told the person last.
    notice: String,
    denials: Vec<Value>,
    /// What the last turn proved.
    receipt: Option<Receipt>,
    models: BTreeMap<String, (Usage, Option<Cost>)>,
    /// Commands the model sent to the background. The run waits for them.
    background: BTreeSet<String>,
    /// Those whose time was up. They end with the run.
    late: BTreeMap<String, String>,
    /// What goes on when this run is over.
    left: Vec<LeftRunning>,
    /// Agents at work.
    agents: usize,
    in_turn: bool,
    /// Prompts that will come by themselves.
    schedules: BTreeSet<String>,
    /// Questions that wait for an answer.
    questions: usize,
    /// The result of the last turn was printed already.
    is_told: bool,
}

enum Fit {
    Settled,
    /// What to tell the model, so that it answers again.
    Correct(String),
    GivenUp,
}

impl Report {
    fn hold_to(&mut self, schema: &Schema) -> Fit {
        if self.outcome != Some(TurnOutcome::Done) {
            return Fit::Settled;
        }
        match schema.check(&self.answer) {
            Ok(value) => {
                self.structured = Some(value);
                Fit::Settled
            }
            Err(problem) if self.misfits < CORRECTIONS => {
                self.misfits += 1;
                Fit::Correct(problem)
            }
            Err(problem) => {
                self.error = Some((ErrorKind::BadRequest, problem, None));
                Fit::GivenUp
            }
        }
    }

    /// The answer, in the form that was asked for.
    fn words(&self) -> String {
        match &self.structured {
            Some(value) => value.to_string(),
            None if self.answer.is_empty() && self.shows == Shows::Change => "It is so already.".to_owned(),
            None => self.answer.clone(),
        }
    }

    /// What the engine says to a command that only shows or changes something is the answer.
    fn take_shown(&mut self, body: &EventBody) {
        let words = match body {
            EventBody::Notice { text } if self.shows == Shows::Change => {
                self.error = Some((ErrorKind::BadRequest, out::short(text), None));
                self.outcome = Some(TurnOutcome::Failed);
                return;
            }
            EventBody::Notice { text } => out::short(text),
            EventBody::ModelChanged { model } => format!("This session goes on with {model}."),
            EventBody::EffortChanged { effort } => format!("Thinking {}.", effort_name(*effort)),
            EventBody::Goal { goal, .. } => format!("Goal: {}", goal.text),
            EventBody::Schedules { list } if list.is_empty() => "Nothing is scheduled.".to_owned(),
            EventBody::Schedules { list } => list.iter().map(planned).collect::<Vec<_>>().join("\n"),
            EventBody::Compacted { before_tokens, after_tokens, .. } => {
                format!(
                    "Summarized the conversation: {} → {} tokens.",
                    count(*before_tokens),
                    count(*after_tokens)
                )
            }
            EventBody::CompactionFailed { reason } => {
                self.error = Some((ErrorKind::Unavailable, format!("No summary: {reason}"), None));
                self.outcome = Some(TurnOutcome::Failed);
                return;
            }
            _ => return,
        };
        self.answer = words;
    }

    fn take(&mut self, event: &Event) {
        if self.shows != Shows::Nothing && event.agent_id.is_none() {
            self.take_shown(&event.body);
        }
        match &event.body {
            EventBody::PermissionRequested { .. }
            | EventBody::QuestionAsked { .. }
            | EventBody::PlanProposed { .. } => self.questions += 1,
            EventBody::PermissionResolved { .. }
            | EventBody::QuestionAnswered { .. }
            | EventBody::PlanAnswered { .. } => self.questions = self.questions.saturating_sub(1),
            EventBody::BackgroundStarted { id, title, late: true } => {
                self.late.insert(id.clone(), title.clone());
            }
            EventBody::BackgroundStarted { id, .. } => {
                self.background.insert(id.clone());
            }
            EventBody::BackgroundFinished { id, .. } => {
                self.background.remove(id);
                self.late.remove(id);
            }
            EventBody::AgentStarted { .. } => self.agents += 1,
            EventBody::AgentFinished { .. } => self.agents = self.agents.saturating_sub(1),
            EventBody::UsageUpdated { model, usage, cost, .. } => self.count(model, *usage, *cost),
            EventBody::PermissionDenied { call, reason, .. } => self.denials.push(denial(call, reason)),
            _ if event.agent_id.is_some() => {}
            EventBody::TurnStarted { .. } => {
                (self.in_turn, self.error, self.structured) = (true, None, None);
                self.is_told = false;
            }
            EventBody::MessageAdded { message: message @ Message { role: Role::Assistant, .. } } => {
                self.answer = message.plain_text();
            }
            EventBody::Error { kind, message, url } => {
                self.error = Some((*kind, message.clone(), url.clone()));
            }
            EventBody::Notice { text } => self.notice.clone_from(text),
            EventBody::TurnReceipt { receipt, answer, .. } => {
                self.receipt = Some(receipt.clone());
                if let Some(answer) = answer {
                    self.answer.clone_from(answer);
                }
            }
            EventBody::Context { report } => self.answer = out::short(&context::table(report)),
            EventBody::Usage { report } => self.answer = context::costs(report),
            EventBody::Beside { answer, is_error: false, .. } => self.answer = answer.clone(),
            EventBody::Beside { answer, .. } => {
                self.error = Some((ErrorKind::Unavailable, answer.clone(), None));
                self.outcome = Some(TurnOutcome::Failed);
            }
            EventBody::GoalEnded { end, reason, .. } if *end != GoalEnd::Reached => {
                let is_limit = *end == GoalEnd::Limit;
                self.outcome = Some(if is_limit { TurnOutcome::BudgetLimit } else { TurnOutcome::Failed });
                let words = format!("The goal is not reached: {reason}");
                self.error = Some((ErrorKind::BadRequest, words, None));
            }
            EventBody::Scheduled { schedule } => {
                self.schedules.insert(schedule.id.clone());
            }
            EventBody::Unscheduled { id, .. } => {
                self.schedules.remove(id);
            }
            EventBody::TurnFinished { outcome, .. } => {
                (self.in_turn, self.outcome) = (false, Some(*outcome));
            }
            _ => {}
        }
    }

    fn count(&mut self, model: &str, usage: Usage, cost: Option<Cost>) {
        let (sum, paid) = self.models.entry(model.to_owned()).or_default();
        *sum += usage;
        if let Some(cost) = cost {
            *paid = Some(paid.map_or(cost, |before| before + cost));
        }
    }

    fn has_findings(&self) -> bool {
        self.receipt.as_ref().and_then(|receipt| receipt.review.as_ref()).is_some_and(|review| !review.passed)
    }

    fn exit(&self) -> Exit {
        let kind = self.error.as_ref().map(|(kind, ..)| *kind);
        self.outcome.map_or(Exit::Done, |outcome| Exit::of_turn(outcome, kind))
    }
}

fn denial(call: &ToolCall, reason: &str) -> Value {
    let input: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
    json!({"tool_name": call.name, "tool_use_id": call.id, "tool_input": input, "reason": reason})
}

/// Parts of something that comes whole later.
fn is_piece(body: &EventBody) -> bool {
    matches!(
        body,
        EventBody::TextDelta { .. }
            | EventBody::ReasoningDelta { .. }
            | EventBody::ToolCallDelta { .. }
            | EventBody::ToolOutputDelta { .. }
    )
}

async fn show(event: &Event, run: &Run, report: &mut Report, printer: &mut Printer) {
    report.take(event);
    if matches!(event.body, EventBody::TurnStarted { .. }) && run._scratch.is_none() {
        mistakes::goes_on_with(Some(run.come_back.clone()));
    }
    if run.format == OutputFormat::StreamJson {
        let is_wanted = match &event.body {
            EventBody::HookStarted { .. } | EventBody::HookFinished { .. } => run.hook_events,
            body => run.partial_messages || !is_piece(body),
        };
        if is_wanted && let Ok(line) = serde_json::to_string(event) {
            printer.line(line).await;
        }
        return;
    }
    match &event.body {
        EventBody::Notice { .. } if report.shows != Shows::Nothing => {}
        EventBody::Notice { text } => note(&out::short(text)),
        // The words of a hook, letter for letter.
        EventBody::PromptsReturned { reason: Some(text), .. } => out::literal_note(&out::short(text)),
        EventBody::WaitsForMoney { reason: Some(why) } => note(&format!("{why}.")),
        body @ EventBody::UsageUpdated { .. } => {
            plan_credits::first_time(body, "blinkcode usage").iter().for_each(|text| note(text));
        }
        EventBody::Goal { goal, .. } if goal.rounds == 0 => {
            note(&format!("The goal gets ${:.2} and time until {}.", goal.budget_usd, clock(goal.until)));
        }
        EventBody::GoalEnded { end: GoalEnd::Reached, reason, .. } => {
            note(&format!("The goal is reached: {reason}."))
        }
        EventBody::Scheduled { schedule } if schedule.rounds == 0 => out::literal_note(&planned(schedule)),
        EventBody::Unscheduled { id, reason, .. } if reason != ON_TIME => {
            note(&format!("{id} comes no more: {reason}."))
        }
        EventBody::Retrying { attempt, max_attempts, delay_ms, reason, .. } => {
            let seconds = (*delay_ms as f64 / 1e3).ceil();
            let count =
                if *max_attempts > 0 { format!(" ({attempt} of {max_attempts})") } else { String::new() };
            note(&format!("{reason} Trying again in {seconds} s{count}."));
        }
        EventBody::PermissionDenied { call, reason, .. } => {
            note(&format!("{} was refused. {reason}", call.name))
        }
        EventBody::ToolStarted { call, title, .. } if run.verbose => {
            out::literal_note(&format!("{} {title}", call.name))
        }
        _ => {}
    }
}

async fn finish(
    session: &Session,
    run: &Run,
    report: &Report,
    exit: Exit,
    took: Duration,
    printer: &mut Printer,
) {
    let answer = report.words();
    if let Some(path) = run.output_file.as_ref().filter(|_| exit.is_done())
        && let Err(error) = std::fs::write(path, &answer)
    {
        note(&format!("Couldn't save the answer to {}: {error}", path.display()));
    }
    if report.is_told && exit == report.exit() {
        return;
    }
    let step = next_step(run, report, exit).await;
    if run.format != OutputFormat::Text {
        let mut result = result(session, run, report, exit, took, &answer);
        if let Some(step) = &step {
            result["error"]["next_step"] = step.as_str().into();
        }
        printer.line(result.to_string()).await;
    } else if exit.is_done() {
        printer.line(answer).await;
    }
    if run.format == OutputFormat::Text {
        report.receipt.iter().flat_map(receipt::lines).for_each(|line| out::literal_note(&line));
    }
    if !exit.is_done() && run.format == OutputFormat::Text {
        error(&reason(report, exit));
        if let Some((_, _, Some(url))) = &report.error {
            out::literal_note(url);
        }
        step.iter().for_each(|step| note(step));
    }
}

/// What helps when the account is why the run failed.
async fn next_step(run: &Run, report: &Report, exit: Exit) -> Option<String> {
    let (kind, ..) = report.error.as_ref().filter(|_| !exit.is_done())?;
    if !run.switch.is_on_blink() {
        return None;
    }
    let later = run.switch.new_payer();
    later.as_ref().or(run.payer.as_ref())?.in_words(*kind).await
}

/// Why the run did not end well, in words.
fn reason(report: &Report, exit: Exit) -> String {
    match (exit, &report.error) {
        (Exit::TurnLimit, _) => "Stopped at the limit of --max-turns.".into(),
        // Which limit, and what helps, is the last thing the engine said.
        (Exit::BudgetLimit, None) => {
            format!("Stopped at the spending limit. {}", report.notice).trim_end().into()
        }
        (Exit::OutOfTime, _) => "Stopped at the limit of --max-time.".into(),
        (Exit::Interrupted | Exit::Terminated, _) => "Interrupted.".into(),
        (_, Some((_, message, _))) => message.clone(),
        _ => "The run failed.".into(),
    }
}

/// The last line of JSON output. It has the keys scripts for Claude Code read, and ours.
fn result(session: &Session, run: &Run, report: &Report, exit: Exit, took: Duration, answer: &str) -> Value {
    let spent = session.spent();
    let models: serde_json::Map<String, Value> = report
        .models
        .iter()
        .map(|(model, (usage, cost))| (model.clone(), model_usage(usage, cost)))
        .collect();
    let mut result = json!({
        "type": "result",
        "subtype": exit.subtype(),
        "is_error": !exit.is_done(),
        "reason": exit.reason(),
        "exit_code": exit as u8,
        "result": answer,
        "session_id": run.session_id,
        "num_turns": spent.calls,
        "duration_ms": took.as_millis() as u64,
        "duration_api_ms": spent.model_time.as_millis() as u64,
        // Zero would say that it was free.
        "total_cost_usd": Some(spent.usd).filter(|usd| *usd > 0.0 || !spent.incomplete),
        "cost_is_complete": !spent.incomplete,
        "usage": usage(&spent.usage),
        "modelUsage": models,
        "permission_denials": report.denials,
        "receipt": report.receipt,
        "left_running": report.left.iter().map(|left| json!({
            "id": left.id,
            "command": left.command,
            "process_group": left.group,
            "output": left.file,
            "end_with": end_of(left),
        })).collect::<Vec<_>>(),
    });
    if let Some(value) = &report.structured {
        result["structured_output"] = value.clone();
    }
    if !exit.is_done() {
        let kind = report.error.as_ref().map(|(kind, ..)| *kind);
        let url = report.error.as_ref().and_then(|(_, _, url)| url.clone());
        result["error"] = json!({"kind": kind, "message": reason(report, exit), "url": url});
    }
    result
}

/// `input_tokens` leaves the cached ones out, as in the Messages API these names come from.
fn usage(usage: &Usage) -> Value {
    json!({
        "input_tokens": usage.input.saturating_sub(usage.cache_read + usage.cache_write),
        "cache_read_input_tokens": usage.cache_read,
        "cache_creation_input_tokens": usage.cache_write,
        "output_tokens": usage.output,
        "reasoning_tokens": usage.reasoning,
    })
}

fn model_usage(usage: &Usage, cost: &Option<Cost>) -> Value {
    json!({
        "inputTokens": usage.input.saturating_sub(usage.cache_read + usage.cache_write),
        "cacheReadInputTokens": usage.cache_read,
        "cacheCreationInputTokens": usage.cache_write,
        "outputTokens": usage.output,
        "costUSD": cost.map(|cost| cost.usd),
        "costIsReported": cost.is_some_and(|cost| cost.reported),
    })
}

/// The output of a run that never started, in the same form.
fn fail(format: OutputFormat, exit: Exit, message: &str) -> Exit {
    if format == OutputFormat::Text {
        error(message);
        return exit;
    }
    let line = json!({
        "type": "result",
        "subtype": exit.subtype(),
        "is_error": true,
        "reason": exit.reason(),
        "exit_code": exit as u8,
        "result": "",
        "error": {"kind": null, "message": message, "url": null},
    });
    match writeln!(std::io::stdout(), "{line}") {
        Ok(()) => exit,
        Err(_) => Exit::ReaderGone,
    }
}
