//! A run without the screen: events in, text or JSON out, and an exit code that says how it
//! ended.

use std::{
    collections::BTreeMap,
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use blinkcode_engine::Session;
use blinkcode_protocol::{
    Command, Cost, ErrorKind, Event, EventBody, Message, Part, Receipt, Role, ToolCall, TurnOutcome, Usage,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::{mpsc, watch};

use crate::{
    exit::Exit,
    out::{error, note},
    session::{self, Assembled, Failure, Held, Request},
};

pub mod args;
mod schema;
pub mod stdin;
mod words;

use args::{InputFormat, OutputFormat, RunArgs};
use schema::{CORRECTIONS, Schema};

/// How long a run waits for background commands that say nothing.
const BACKGROUND: Duration = Duration::from_secs(10 * 60);

/// Runs the task of the command line on a runtime of its own and says how it ended.
pub fn main(args: RunArgs) -> Exit {
    let format = args.output_format;
    if args.input_format == InputFormat::StreamJson && args.prompt.is_some() {
        return fail(format, Exit::Usage, "With --input-format stream-json the task comes through stdin.");
    }
    if args.include_partial_messages && format != OutputFormat::StreamJson {
        return fail(format, Exit::Usage, "--include-partial-messages needs --output-format stream-json.");
    }
    let workers = thread::available_parallelism().map_or(2, |cores| cores.get().clamp(2, 8));
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(workers).enable_all().build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => return fail(format, Exit::Failed, &format!("Could not start: {error}")),
    };
    let exit = runtime.block_on(async {
        match prepare(args).await {
            Ok((session, input, options)) => run(session, input, options).await,
            Err(Failure { exit, message }) => fail(format, exit, &message),
        }
    });
    // A thread that still waits for a silent stdin must not hold the program.
    runtime.shutdown_background();
    exit
}

/// What is wrong with the request itself comes first, before anything is read or paid.
async fn prepare(args: RunArgs) -> Result<(Session, Input, Run), Failure> {
    let schema = args.output_schema.as_deref().map(Schema::read).transpose().map_err(Failure::usage)?;
    let input = match args.input_format {
        InputFormat::Text => {
            let attached = attached(&args)?;
            Input::Task(stdin::read_task(args.prompt.as_deref()).map_err(Failure::usage)?, attached)
        }
        InputFormat::StreamJson => Input::Lines,
    };
    let Assembled { session, session_id, mut start, scratch, held_by, .. } =
        session::assemble(Request { args: &args, attended: false }).await?;
    // Only who reads the first line waits for this answer.
    if args.output_format == OutputFormat::StreamJson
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
        partial_messages: args.include_partial_messages,
        schema,
        output_file: args.output_last_message,
        verbose: args.verbose,
        max_time: args.max_time,
        keep_running: false,
        session_id,
        start,
    };
    Ok((session, input, run))
}

struct Run {
    /// Temporary files, deleted when the run is over.
    _scratch: Option<TempDir>,
    format: OutputFormat,
    partial_messages: bool,
    schema: Option<Schema>,
    output_file: Option<PathBuf>,
    verbose: bool,
    max_time: Option<Duration>,
    /// Background commands live on by themselves, so nothing waits for them.
    keep_running: bool,
    session_id: String,
    /// The first line of stream-json: what this run has at hand.
    start: Value,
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
    tokio::select! {
        biased;
        // Asked a second time, it ends at once. Dropping the session ends its commands.
        exit = again.after(1) => exit,
        exit = work(session, input, run, &mut signals) => exit,
    }
}

async fn work(session: Session, input: Input, run: Run, signals: &mut Signals) -> Exit {
    let mut printer = Printer::start();
    let mut report = Report::default();
    let began = Instant::now();
    if run.format == OutputFormat::StreamJson {
        printer.line(run.start.to_string()).await;
    }
    let forced = drive(&session, input, &run, &mut report, &mut printer, signals).await;
    session.send(Command::Shutdown).await;
    while let Some(event) = session.next_event().await {
        show(&event, &run, &mut report, &mut printer).await;
    }
    let exit = forced.unwrap_or_else(|| report.exit());
    finish(&session, &run, &report, exit, began.elapsed(), &mut printer).await;
    if printer.close().await { exit } else { Exit::ReaderGone }
}

/// Reads events until the work is done. Returns the exit code when something other than the
/// last turn decides it.
async fn drive(
    session: &Session,
    input: Input,
    run: &Run,
    report: &mut Report,
    printer: &mut Printer,
    signals: &mut Signals,
) -> Option<Exit> {
    let mut lines = None;
    match input {
        Input::Task(task, attached) => {
            let schema = run.schema.as_ref().map(|schema| format!("\n\n{}", schema.instruction()));
            let command = match compact(&task) {
                Some(instructions) => Command::Compact { instructions },
                None => Command::Prompt {
                    parts: std::iter::once(task + &schema.unwrap_or_default())
                        .chain(attached)
                        .map(|text| Part::Text { text })
                        .collect(),
                },
            };
            session.send(command).await;
        }
        Input::Lines => lines = Some(read_lines()),
    }
    let mut forced: Option<Exit> = None;
    let out_of_time = tokio::time::sleep(run.max_time.unwrap_or(Duration::from_secs(u32::MAX.into())));
    tokio::pin!(out_of_time);
    let quiet = tokio::time::sleep(BACKGROUND);
    tokio::pin!(quiet);
    loop {
        let waits_for_background = report.agents > 0 || report.background > 0 && !run.keep_running;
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
            line = next_line(&mut lines), if lines.is_some() && forced.is_none() => {
                match line.map(|line| read_command(&line)) {
                    None => lines = None,
                    Some(Ok(command)) => {
                        session.send(command).await;
                    }
                    Some(Err(problem)) => {
                        report.error = Some((ErrorKind::BadRequest, problem, None));
                        return Some(Exit::Usage);
                    }
                }
                None
            }
            () = session.idle(), if forced.is_some() || (lines.is_none() && !waits_for_background) => {
                // The last events may have come while we asked.
                match session.try_next_event() {
                    Some(event) => Some(event),
                    None => return forced,
                }
            }
            () = &mut quiet, if lines.is_none() && report.background > 0 && report.agents == 0 && !report.in_turn => {
                let count = report.background;
                note(&format!("{count} background commands said nothing for 10 minutes and are ended."));
                return None;
            }
        };
        let Some(event) = event else { continue };
        quiet.as_mut().reset(tokio::time::Instant::now() + BACKGROUND);
        show(&event, run, report, printer).await;
        let ended = event.agent_id.is_none() && matches!(event.body, EventBody::TurnFinished { .. });
        if ended
            && forced.is_none()
            && let Some(schema) = &run.schema
        {
            match report.hold_to(schema) {
                Fit::Settled => {}
                Fit::Correct(problem) => {
                    session.send(prompt(problem)).await;
                }
                Fit::GivenUp => return Some(Exit::Schema),
            }
        }
    }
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

/// `/compact` makes room, and what stands behind it says what matters.
fn compact(task: &str) -> Option<Option<String>> {
    let rest = task.trim().strip_prefix("/compact")?;
    let wishes = rest.trim();
    (rest.is_empty() || rest.starts_with(char::is_whitespace))
        .then(|| (!wishes.is_empty()).then(|| wishes.to_owned()))
}

fn prompt(text: String) -> Command {
    Command::Prompt { parts: vec![Part::Text { text }] }
}

/// Takes our own commands, and the messages scripts for Claude Code send.
fn read_command(line: &str) -> Result<Command, String> {
    let value: Value =
        serde_json::from_str(line).map_err(|error| format!("A line on stdin is not valid JSON: {error}"))?;
    if value["type"] == "user" {
        return match &value["message"]["content"] {
            Value::String(text) => Ok(prompt(text.clone())),
            Value::Array(blocks) => {
                let parts = blocks.iter().map(read_block).collect::<Result<_, _>>()?;
                Ok(Command::Prompt { parts })
            }
            _ => Err("A user message on stdin has no content.".into()),
        };
    }
    serde_json::from_value(value).map_err(|error| format!("A line on stdin is no command: {error}"))
}

fn read_block(block: &Value) -> Result<Part, String> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let part = match block["type"].as_str() {
        Some("text") => text(&block["text"]).map(|text| Part::Text { text }),
        Some("image") => text(&block["source"]["media_type"])
            .zip(text(&block["source"]["data"]))
            .map(|(media_type, data)| Part::Image { media_type, data }),
        _ => None,
    };
    part.ok_or_else(|| "A user message on stdin has a part that is neither text nor a picture.".into())
}

fn read_lines() -> mpsc::Receiver<String> {
    let (lines, received) = mpsc::channel(16);
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { return };
            if !line.trim().is_empty() && lines.blocking_send(line).is_err() {
                return;
            }
        }
    });
    received
}

async fn next_line(lines: &mut Option<mpsc::Receiver<String>>) -> Option<String> {
    match lines {
        Some(lines) => lines.recv().await,
        None => None,
    }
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
    background: usize,
    /// Agents at work.
    agents: usize,
    in_turn: bool,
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

    fn take(&mut self, event: &Event) {
        match &event.body {
            EventBody::BackgroundStarted { .. } => self.background += 1,
            EventBody::BackgroundFinished { .. } => self.background = self.background.saturating_sub(1),
            EventBody::AgentStarted { .. } => self.agents += 1,
            EventBody::AgentFinished { .. } => self.agents = self.agents.saturating_sub(1),
            EventBody::UsageUpdated { model, usage, cost, .. } => self.count(model, *usage, *cost),
            EventBody::PermissionDenied { call, reason, .. } => self.denials.push(denial(call, reason)),
            _ if event.agent_id.is_some() => {}
            EventBody::TurnStarted { .. } => {
                (self.in_turn, self.error, self.structured) = (true, None, None);
            }
            EventBody::MessageAdded { message: message @ Message { role: Role::Assistant, .. } } => {
                self.answer = message.plain_text();
            }
            EventBody::Error { kind, message, url } => {
                self.error = Some((*kind, message.clone(), url.clone()));
            }
            EventBody::TurnReceipt { receipt, .. } => self.receipt = Some(receipt.clone()),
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
        if (!is_piece(&event.body) || run.partial_messages)
            && let Ok(line) = serde_json::to_string(event)
        {
            printer.line(line).await;
        }
        return;
    }
    match &event.body {
        EventBody::Notice { text } => note(text),
        EventBody::Retrying { attempt, max_attempts, delay_ms, reason } => {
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
    let answer = match &report.structured {
        Some(value) => value.to_string(),
        None => report.answer.clone(),
    };
    if let Some(path) = run.output_file.as_ref().filter(|_| exit == Exit::Done)
        && let Err(error) = std::fs::write(path, &answer)
    {
        note(&format!("The answer could not be written to {}: {error}", path.display()));
    }
    if run.format != OutputFormat::Text {
        printer.line(result(session, run, report, exit, took, &answer).to_string()).await;
    } else if exit == Exit::Done {
        printer.line(answer).await;
    }
    if exit != Exit::Done && run.format == OutputFormat::Text {
        error(&reason(report, exit));
        if let Some((_, _, Some(url))) = &report.error {
            note(url);
        }
    }
}

/// Why the run did not end well, in words.
fn reason(report: &Report, exit: Exit) -> String {
    match (exit, &report.error) {
        (Exit::TurnLimit, _) => "Stopped at the limit of --max-turns.".into(),
        (Exit::BudgetLimit, _) => "Stopped at the spending limit.".into(),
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
        "is_error": exit != Exit::Done,
        "reason": exit.reason(),
        "exit_code": exit as u8,
        "result": answer,
        "session_id": run.session_id,
        "num_turns": spent.calls,
        "duration_ms": took.as_millis() as u64,
        "duration_api_ms": spent.model_time.as_millis() as u64,
        "total_cost_usd": spent.usd,
        "cost_is_complete": !spent.incomplete,
        "usage": usage(&spent.usage),
        "modelUsage": models,
        "permission_denials": report.denials,
        "receipt": report.receipt,
    });
    if let Some(value) = &report.structured {
        result["structured_output"] = value.clone();
    }
    if exit != Exit::Done {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// CC-043
    #[test]
    fn lines_can_be_ours_or_those_of_claude_code() {
        let ours = r#"{"type":"prompt","parts":[{"type":"text","text":"hi"}]}"#;
        let theirs = r#"{"type":"user","message":{"role":"user","content":"hi"}}"#;
        let blocks = r#"{"type":"user","message":{"content":[{"type":"text","text":"hi"}]}}"#;
        for line in [ours, theirs, blocks] {
            assert_eq!(read_command(line), Ok(prompt("hi".into())), "{line}");
        }
        assert_eq!(read_command(r#"{"type":"interrupt"}"#), Ok(Command::Interrupt));
        for wrong in ["{", r#"{"type":"dance"}"#, r#"{"type":"user"}"#, "7"] {
            assert!(read_command(wrong).is_err(), "{wrong}");
        }
    }
}
