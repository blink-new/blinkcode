//! A run without the screen: events in, text or JSON out, and an exit code that says how it
//! ended.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{IsTerminal, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use blinkcode_engine::Session;
use blinkcode_protocol::{
    Command, Cost, ErrorKind, Event, EventBody, GoalEnd, Message, Part, Receipt, Role, Schedule, ToolCall,
    TurnOutcome, Usage, When,
};
use blinkcode_tools::{Background, LeftRunning};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};

use crate::{
    exit::Exit,
    out::{error, note},
    plan_credits,
    session::{self, Assembled, Cleaning, Failure, Held, Live, Request, payer::Payer},
};

pub mod args;
mod context;
mod lines;
mod receipt;
mod schema;
pub mod stdin;

use args::{InputFormat, OutputFormat, RunArgs};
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
            Input::Task(stdin::read_task(args.prompt.as_deref()).map_err(Failure::usage)?, attached)
        }
        InputFormat::StreamJson => Input::Lines,
    };
    let Assembled { session, session_id, mut start, scratch, handles, live, .. } =
        session::assemble(Request { args: &args, attended: args.attended, has_screen: false }).await?;
    // Only who reads the first line waits for this answer.
    if args.output_format == OutputFormat::StreamJson
        && let Some(held_by) = handles.held_by
        && let Ok(held) = tokio::task::spawn_blocking(held_by).await
    {
        let (name, why) = match held {
            Held::Sandbox => ("sandbox", None),
            Held::Outside(why) => ("outside", Some(why)),
            Held::NoneRuns(why) => ("none", Some(why)),
        };
        start["commands"] = json!(name);
        if let Some(why) = why {
            start["commands_because"] = json!(why);
        }
    }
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
        cleaning: handles.cleaning,
        session_id,
        start,
        live,
    };
    Ok((session, input, run))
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
    cleaning: Option<Cleaning>,
    session_id: String,
    /// The first line of stream-json: what this run has at hand.
    start: Value,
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

async fn work(session: Session, input: Input, mut run: Run, signals: &mut Signals) -> Exit {
    let mut printer = Printer::start();
    let cleaning = run.cleaning.take().map(Cleaning::begin);
    let mut report = Report::default();
    let began = Instant::now();
    if run.format == OutputFormat::StreamJson {
        printer.line(run.start.to_string()).await;
    }
    let forced = drive(&session, input, &run, &mut report, &mut printer, (signals, began)).await;
    leave(&run, &mut report, forced.is_none()).await;
    session.send(Command::Shutdown).await;
    while let Some(event) = session.next_event().await {
        show(&event, &run, &mut report, &mut printer).await;
    }
    let mut exit = forced.unwrap_or_else(|| report.exit());
    if run.is_review && exit == Exit::Done && report.has_findings() {
        exit = Exit::Findings;
    }
    finish(&session, &run, &report, exit, began.elapsed(), &mut printer).await;
    // Nobody waits for it. What it had to say is said the next time then.
    if let Some(cleaning) = cleaning.filter(JoinHandle::is_finished)
        && let Ok(Some(announcement)) = cleaning.await
    {
        note(&announcement.words);
        // In a script nobody may have read it, so nothing goes because of it.
        if std::io::stderr().is_terminal() {
            let _ = announcement.was_said();
        }
    }
    if printer.close().await { exit } else { Exit::ReaderGone }
}

/// What a shell would leave running, we leave running, and say so. The rest ends with this run.
async fn leave(run: &Run, report: &mut Report, is_done: bool) {
    // A session that is not kept takes its files with it.
    report.left = run.background.leave(is_done, run._scratch.is_some()).await;
    for left in &report.left {
        report.late.remove(&left.id);
        let command = left.command.lines().next().unwrap_or_default();
        let end = end_of(left).map(|end| format!(" End it with `{end}`.")).unwrap_or_default();
        let file = left.file.as_ref().map_or_else(
            || " Its output is lost from here on.".to_owned(),
            |file| format!(" It prints to {}.", file.display()),
        );
        note(&format!("{} goes on after this run: {command}.{end}{file}", left.id));
    }
    for (id, title) in &report.late {
        note(&format!("{id} still ran and ends with this run: {title}"));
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
            let schema = run.schema.as_ref().map(|schema| format!("\n\n{}", schema.instruction()));
            let command = match own_command(&task) {
                Some(command) => command,
                None => Command::Prompt {
                    parts: std::iter::once(task + &schema.unwrap_or_default())
                        .chain(attached)
                        .map(|text| Part::Text { text })
                        .collect(),
                },
            };
            session.send(command).await;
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

async fn send(session: &Session, order: Order, run: &Run, printer: &mut Printer) {
    if run.echo && order.line["type"] == "user" {
        let mut line = order.line;
        line["session_id"] = json!(run.session_id);
        line["isReplay"] = json!(true);
        printer.line(line.to_string()).await;
    }
    session.send(order.command).await;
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

/// What is known about the run so far.
#[derive(Default)]
struct Report {
    /// The last words of the main agent.
    answer: String,
    structured: Option<Value>,
    /// How often an answer did not fit the schema.
    misfits: u32,
    outcome: Option<TurnOutcome>,
    error: Option<(ErrorKind, String, Option<String>)>,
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
            None => self.answer.clone(),
        }
    }

    fn take(&mut self, event: &Event) {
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
            EventBody::TurnReceipt { receipt, .. } => self.receipt = Some(receipt.clone()),
            EventBody::Context { report } => self.answer = context::table(report),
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
            let before = paid.unwrap_or(Cost { usd: 0.0, reported: true });
            *paid = Some(Cost { usd: before.usd + cost.usd, reported: before.reported && cost.reported });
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
        EventBody::Notice { text } => {
            plan_credits::once(text, "blinkcode usage").iter().for_each(|text| note(text));
        }
        EventBody::Goal { goal } if goal.rounds == 0 => {
            note(&format!("The goal gets ${:.2} and time until {}.", goal.budget_usd, clock(goal.until)));
        }
        EventBody::GoalEnded { end: GoalEnd::Reached, reason, .. } => {
            note(&format!("The goal is reached: {reason}."))
        }
        EventBody::Scheduled { schedule } if schedule.rounds == 0 => note(&planned(schedule)),
        EventBody::Unscheduled { id, reason, .. } if reason != ON_TIME => {
            note(&format!("{id} comes no more: {reason}."))
        }
        EventBody::Retrying { attempt, max_attempts, delay_ms, reason, .. } => {
            let seconds = (*delay_ms as f64 / 1e3).ceil();
            note(&format!("{reason} Trying again in {seconds} s ({attempt} of {max_attempts})."));
        }
        EventBody::PermissionDenied { call, reason, .. } => {
            note(&format!("{} was refused. {reason}", call.name))
        }
        EventBody::ToolStarted { call, title, .. } if run.verbose => note(&format!("{} {title}", call.name)),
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
        note(&format!("The answer could not be written to {}: {error}", path.display()));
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
        report.receipt.iter().flat_map(receipt::lines).for_each(|line| note(&line));
    }
    if !exit.is_done() && run.format == OutputFormat::Text {
        error(&reason(report, exit));
        if let Some((_, _, Some(url))) = &report.error {
            note(url);
        }
        step.iter().for_each(|step| note(step));
    }
}

/// What helps when the account is why the run failed.
async fn next_step(run: &Run, report: &Report, exit: Exit) -> Option<String> {
    let (kind, ..) = report.error.as_ref().filter(|_| !exit.is_done())?;
    run.payer.as_ref()?.in_words(*kind).await
}

/// Why the run did not end well, in words.
fn reason(report: &Report, exit: Exit) -> String {
    match (exit, &report.error) {
        (Exit::TurnLimit, _) => "Stopped at the limit of --max-turns.".into(),
        (Exit::BudgetLimit, None) => "Stopped at the spending limit.".into(),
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

/// Writes lines on a thread of its own, so that a slow reader never blocks a signal.
struct Printer {
    lines: Option<mpsc::Sender<String>>,
    gone: mpsc::Receiver<()>,
    thread: Option<thread::JoinHandle<bool>>,
}

impl Printer {
    fn start() -> Self {
        let (lines, mut received) = mpsc::channel::<String>(64);
        let (tell, gone) = mpsc::channel(1);
        let thread = thread::spawn(move || {
            let mut out = std::io::stdout().lock();
            while let Some(mut line) = received.blocking_recv() {
                line.push('\n');
                if out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_err() {
                    tell.try_send(()).ok();
                    return false;
                }
            }
            // Kept until here, so that a normal end is not taken for a reader that left.
            drop(tell);
            true
        });
        Self { lines: Some(lines), gone, thread: Some(thread) }
    }

    async fn line(&mut self, line: String) {
        if let Some(lines) = &self.lines {
            // It fails only when the reader is gone, which `reader_gone` reports.
            lines.send(line).await.ok();
        }
    }

    async fn reader_gone(&mut self) {
        if self.gone.recv().await.is_none() {
            std::future::pending::<()>().await;
        }
    }

    /// Waits until everything is written. False when the reader went away before that.
    async fn close(mut self) -> bool {
        self.lines = None;
        let Some(thread) = self.thread.take() else { return false };
        tokio::task::spawn_blocking(move || thread.join().unwrap_or(false)).await.unwrap_or(false)
    }
}

/// The signals that ended the run so far. Listening from the start means none is missed.
#[derive(Clone)]
struct Signals(watch::Receiver<Vec<Exit>>);

impl Signals {
    fn listen() -> Self {
        let (tell, told) = watch::channel(Vec::new());
        tokio::spawn(async move {
            #[cfg(unix)]
            let mut terminate =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
            #[cfg(not(unix))]
            let mut terminate = None::<Never>;
            while let Some(exit) = next_signal(&mut terminate).await {
                tell.send_modify(|seen| seen.push(exit));
            }
        });
        Self(told)
    }

    /// The signal that came after `count` others.
    async fn after(&mut self, count: usize) -> Exit {
        match self.0.wait_for(|seen| seen.len() > count).await {
            Ok(seen) => seen[count],
            Err(_) => std::future::pending().await,
        }
    }
}

#[cfg(unix)]
async fn next_signal(terminate: &mut Option<tokio::signal::unix::Signal>) -> Option<Exit> {
    let terminated = async {
        match terminate {
            Some(signal) => signal.recv().await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        interrupted = tokio::signal::ctrl_c() => interrupted.ok().map(|()| Exit::Interrupted),
        _ = terminated => Some(Exit::Terminated),
    }
}

#[cfg(not(unix))]
enum Never {}

#[cfg(not(unix))]
async fn next_signal(_: &mut Option<Never>) -> Option<Exit> {
    tokio::signal::ctrl_c().await.ok().map(|()| Exit::Interrupted)
}
