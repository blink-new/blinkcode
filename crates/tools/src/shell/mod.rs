//! Commands: running them, keeping them going in the background, and telling the model.

mod beside;
mod clean;
mod kept_empty;
mod output;
mod running;
mod wanted;

use std::{
    fs::File,
    hash::{BuildHasher, Hasher, RandomState},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use blinkcode_api::{
    CommandRequest, Confinement, GoesOn, SecretWant, Tool, ToolContext, ToolError, ToolOutput,
};
use blinkcode_protocol::{Access, Masker, ToolSpec};
use output::{Gap, Output};
use regex::Regex;
use running::{BY_THE_MODEL, Phase, Running, STOPPED_WITHIN, Start, Wake, WayOut};
pub use running::{Background, LeftRunning, Shells};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep, sleep_until};

use crate::{
    args::{parse, refusal},
    tool::{Form, Shared, from_spec, quiet, shown, spec},
};

const LONGEST_WAIT: Duration = Duration::from_secs(3600);
/// Linux refuses a longer argument.
const LONGEST_COMMAND: usize = 100_000;
/// How long a background command is watched for an early end, and for its line.
const FIRST_LOOK: Duration = Duration::from_secs(1);
const FIRST_MATCH: Duration = Duration::from_secs(10);
/// Asking for output that isn't there yet waits this long before saying so.
const NOTHING_NEW: Duration = Duration::from_secs(5);

/// Makes programs print plain text and not wait for a person.
const ENVIRONMENT: &[(&str, &str)] = &[
    ("PAGER", "cat"),
    ("GIT_PAGER", "cat"),
    ("GIT_EDITOR", "true"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("DEBIAN_FRONTEND", "noninteractive"),
    ("NO_COLOR", "1"),
    ("PYTHONUNBUFFERED", "1"),
];

pub struct Bash {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct Args {
    command: String,
    timeout: Option<f64>,
    #[serde(default)]
    run_in_background: bool,
    wake_on: Option<String>,
    wake_after: Option<f64>,
    #[serde(default)]
    tty: bool,
    unconfined_reason: Option<String>,
    #[serde(default)]
    secrets: Vec<String>,
}

impl Bash {
    pub fn new(shared: Arc<Shared>) -> Self {
        let seconds = shared.options.command_time.as_secs();
        Self {
            spec: spec(
                "Bash",
                &format!(
                    "Run a shell command. `cd` lasts, variables don't. Long output is cut, and whole in a file. \
                     After `timeout` (ms, default {seconds}000) it goes on in the background. Use \
                     run_in_background for servers and long builds: their end or a line matching wake_on wakes \
                     you, so never sleep or poll."
                ),
                json!({
                    "command": {"type": "string"},
                    "description": {"type": "string"},
                    "timeout": {"type": "number", "minimum": 0},
                    "run_in_background": {"type": "boolean"},
                    "wake_on": {"type": "string"},
                    "tty": {"type": "boolean"},
                    "unconfined_reason": {"type": "string"},
                    // `RequestSecret` tells about it.
                    "secrets": quiet(json!({"type": "array", "items": {"type": "string"}})),
                    "wake_after": quiet(json!({"type": "number", "minimum": 0})),
                }),
                &["command"],
            ),
            shared,
        }
    }

    /// What has to be right before anything is asked or started.
    fn args(&self, input: Value) -> Result<Args, ToolError> {
        let args: Args = parse(&self.spec, input)?;
        let wrong = |problem: &str| Err(refusal(&self.spec, &[problem.to_owned()]));
        if args.command.trim().is_empty() {
            return wrong("`command` is empty");
        }
        if args.command.contains('\0') {
            return wrong("`command` has a NUL character in it");
        }
        if args.command.len() > LONGEST_COMMAND {
            return wrong("`command` is too long. Put it into a file with Write and run that");
        }
        if let Some(problem) = args.secrets.iter().find_map(|name| crate::secret::name_problem(name)) {
            return wrong(&problem.replace("`name`", "A name in `secrets`"));
        }
        Ok(args)
    }
}

/// Models that count in seconds write `30`. Nobody means 30 milliseconds.
fn time(given: f64) -> Duration {
    let milliseconds = if given < 1_000.0 { given * 1_000.0 } else { given };
    Duration::from_millis(milliseconds as u64).min(LONGEST_WAIT)
}

#[async_trait::async_trait]
impl Tool for Bash {
    fn spec(&self) -> &ToolSpec {
        self.spec.sent()
    }

    fn prepare(&self, input: Value) -> Result<Value, ToolError> {
        let mut input = crate::args::prepare(&self.spec, input)?;
        // Before anybody is asked, so that what is shown is what runs.
        if let Some(command) = input["command"].as_str().map(|command| command.replace("\r\n", "\n")) {
            input["command"] = Value::String(command);
        }
        Ok(input)
    }

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let args = self.args(input.clone())?;
        Ok(Access::Execute {
            command: args.command,
            cwd: self.shared.folder(context),
            unconfined_reason: args.unconfined_reason.filter(|reason| !reason.trim().is_empty()),
            hosts: Vec::new(),
        })
    }

    fn secrets(&self, input: &Value) -> Option<SecretWant> {
        let names = input["secrets"].as_array()?.iter().filter_map(|name| name.as_str().map(str::to_owned));
        let mut names: Vec<String> = names.collect();
        names.sort();
        names.dedup();
        (!names.is_empty()).then_some(SecretWant { names, has_them: false })
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "command")
    }

    fn time_to_stop(&self) -> Duration {
        STOPPED_WITHIN
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args = self.args(input)?;
        let wake =
            Wake {
                on: match &args.wake_on {
                    Some(pattern) => Some(Regex::new(pattern).map_err(|error| {
                        refusal(&self.spec, &[format!("`wake_on` is not a regex: {error}")])
                    })?),
                    None => None,
                },
                after: args.wake_after.map(time),
            };
        let folder = self.folder(&context)?;
        let running = self.start(&args, &folder, &context).await?;
        let output = self.answer(&args, wake, &running, &folder, &context).await?;
        Ok(ToolOutput { told: self.kept_empty(&running, &context), ..output })
    }
}

impl Bash {
    /// Waits for the command as long as somebody wants to.
    async fn answer(
        &self,
        args: &Args,
        wake: Wake,
        running: &Arc<Running>,
        folder: &Path,
        context: &ToolContext,
    ) -> Result<ToolOutput, ToolError> {
        if args.run_in_background {
            return self.leave(running, wake, context).await;
        }
        let limit = args.timeout.map_or(self.shared.options.command_time, time);
        let until = Instant::now() + limit;
        loop {
            tokio::select! {
                code = running.shell_ended() => return Ok(self.ended(running, code, folder, context)),
                () = context.cancel.cancelled() => return Err(interrupted(running).await),
                () = sleep_until(until) => {
                    let why = format!("It still runs after {} s, so it goes on in the background", limit.as_secs());
                    return Ok(self.goes_on(running, wake, context, folder, &why));
                }
                () = context.session.sent_to_background(&context.call_id) => {
                    let why = "The person sent it to the background, where it goes on";
                    return Ok(self.goes_on(running, wake, context, folder, why));
                }
                () = sleep(Duration::from_millis(500)) => {
                    if let Some(why) = waits_for_input(running) {
                        return Ok(self.goes_on(running, wake, context, folder, &why));
                    }
                }
            }
        }
    }

    fn folder(&self, context: &ToolContext) -> Result<PathBuf, ToolError> {
        let folder = self.shared.folder(context);
        if folder.is_dir() {
            return Ok(folder);
        }
        if !context.cwd.is_dir() {
            return Err(ToolError::Failed(format!(
                "the folder {} is gone, so nothing can run",
                folder.display()
            )));
        }
        self.go_to(context, &context.cwd);
        Err(ToolError::Failed(format!(
            "The folder {} is gone. You are back in {}. Nothing was run.",
            folder.display(),
            context.cwd.display()
        )))
    }

    /// The next command begins here. Said by the program, because a command can print anything.
    fn go_to(&self, context: &ToolContext, folder: &Path) {
        self.shared.set_folder(context, folder);
        context.session.folder_changed(folder);
    }

    async fn start(
        &self,
        args: &Args,
        folder: &Path,
        context: &ToolContext,
    ) -> Result<Arc<Running>, ToolError> {
        let (shells, options) = (&self.shared.shells, &self.shared.options);
        if shells.is_full() {
            return Err(ToolError::Failed(format!("Too many commands run already. {}", list(shells))));
        }
        let id = shells.next_id(&options.output_folder);
        // The sandbox opens only folders that are there.
        let _ = std::fs::create_dir_all(&options.output_folder);
        let file = options.output_folder.join(format!("{id}.txt"));
        let is_confined = context.confinement != Confinement::None;
        let mut lost = Vec::new();
        if !is_confined {
            let of_project = options.variables.of_project.iter().map(|(name, _)| name.clone());
            lost.extend(of_project.chain(context.session.lost_outside()));
            lost.sort();
            lost.dedup();
        }
        let has_secret = !args.secrets.is_empty();
        let is_beside_others = !shells.alive().is_empty();
        let Some(place) = shells.beside.enter(has_secret, beside::can_look(is_confined)) else {
            return Err(self.not_beside(has_secret));
        };
        let secrets = context.secrets.take(&args.secrets);
        if let Some(name) = args.secrets.iter().find(|name| !secrets.iter().any(|(given, _)| given == *name))
        {
            return Err(ToolError::Failed(format!("The secret {name} isn't there, so nothing was run.")));
        }
        // What it gets is hidden whatever its length, and what the session knows as everywhere.
        let own = (!secrets.is_empty()).then(|| Masker::of_command(secrets.iter().map(|(_, value)| value)));
        let session = context.session.masker();
        // A pipe to us breaks when we end. What must outlive us writes to a file, by itself: with a
        // secret it could write that, so such a command ends with us.
        let keep_running = shells.keep_running && secrets.is_empty();
        let outlives = keep_running && args.run_in_background && !args.tty;
        let log = if outlives { self.own_log(&id, &context.confinement)? } else { None };
        let mark = format!("7773;{:016x};", random());
        let mut request = CommandRequest {
            command: wrapped(
                &args.command,
                &mark,
                (args.tty, context.notes_steps),
                log.as_ref().map(|(path, _)| path.as_path()),
            ),
            cwd: folder.to_owned(),
            // In a terminal somebody answers, so programs may ask.
            env: ENVIRONMENT
                .iter()
                .filter(|_| !args.tty)
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .chain(options.variables.own.iter().cloned())
                .chain(is_confined.then_some(&options.variables.of_project).into_iter().flatten().cloned())
                .collect(),
            confinement: context.confinement.clone(),
            terminal: args.tty.then_some((40, 120)),
        };
        // The person said yes to what this line names, and not to anything that a command has put in its place.
        if !is_confined && args.unconfined_reason.is_none() && !context.session.is_of_the_person() {
            let given =
                request.env.iter().rev().find(|(name, _)| name == "PATH").map(|(_, path)| path.clone());
            let given = given.or_else(|| context.session.exported("PATH"));
            if let Some(path) = given.or_else(|| std::env::var("PATH").ok()) {
                request.env.push(("PATH".into(), (options.path_outside)(&path)));
            }
        }
        let names = secrets.iter().map(|(name, _)| name.clone()).collect();
        let command = context.commands.start_with_secrets(request, secrets).await;
        let command = command.map_err(|error| ToolError::Failed(error.to_string()))?;
        // The password of its way out stands in its variables, and counts as long as it runs.
        let way_out = command.own_secrets();
        if log.is_some() {
            // It writes that file by itself, and other tools read it.
            way_out.iter().for_each(|secret| session.learn(secret));
        }
        let hidden = own.into_iter().chain([session]).collect();
        let start = Start {
            id,
            command: args.command.clone(),
            terminal: args.tty,
            output: Output::new(options.output_limit, file, Arc::clone(&options.room)),
            live: Some(context.live.clone()),
            folder_mark: mark.into_bytes(),
            log,
            is_confined,
            lost,
            limit: options.background_limit,
            keep_running,
            secrets: names,
            hidden,
            way_out: WayOut::new(way_out),
            is_beside_others,
            place,
        };
        let running = Running::start(command, start, shells);
        shells.keep(Arc::clone(&running));
        Ok(running)
    }

    /// Why a command can't run beside those that run already.
    fn not_beside(&self, has_secret: bool) -> ToolError {
        let shells = &self.shared.shells;
        let running = list(shells);
        ToolError::Failed(if has_secret {
            format!(
                "Another command runs that could read the secret from this one. Nothing was run. {running} Wait \
                 until it has ended, or stop it with KillShell."
            )
        } else {
            format!(
                "A command with a secret runs, and this one could read it there. Nothing was run. {running} Wait \
                 until it has ended, or stop it with KillShell. Two that need each other can be one command."
            )
        })
    }

    /// A new file only the person can read, in the folder of the outputs. When the command may not
    /// write there it keeps the pipe, and may end with us.
    fn own_log(&self, id: &str, confinement: &Confinement) -> Result<Option<(PathBuf, File)>, ToolError> {
        let folder = &self.shared.options.output_folder;
        let real = crate::paths::real;
        if let Confinement::Sandbox { writable, .. } = confinement
            && !writable.iter().any(|open| real(folder).starts_with(real(open)))
        {
            return Ok(None);
        }
        let failed = |error| ToolError::Failed(format!("{}: {error}", folder.display()));
        output::new_file(&folder.join(format!("{id}.log"))).map(Some).map_err(failed)
    }

    /// A background command. Its first words are worth a moment: most mistakes show there.
    async fn leave(
        &self,
        running: &Arc<Running>,
        wake: Wake,
        context: &ToolContext,
    ) -> Result<ToolOutput, ToolError> {
        let look = if wake.on.is_some() { FIRST_MATCH } else { FIRST_LOOK };
        let until = Instant::now() + look;
        let mut heard = running.heard();
        let mut matched = false;
        while !matched {
            tokio::select! {
                () = running.all_ended() => break,
                () = context.cancel.cancelled() => return Err(interrupted(running).await),
                () = sleep_until(until) => break,
                Ok(()) = heard.changed() => {
                    let fresh = running.peek_fresh();
                    matched = wake.on.as_ref().is_some_and(|on| fresh.lines().any(|line| on.is_match(line)));
                }
            }
        }
        let on =
            wake.on.as_ref().map(|on| format!(", and on a line that matches `{on}`")).unwrap_or_default();
        if let Some(code) = running.to_background(Arc::clone(&context.session), wake, true) {
            return Ok(finished(running, code, "", context, false));
        }
        running.take_fresh();
        let (said, gap) = running.text();
        let file =
            running.file().map(|file| format!(" All output goes to {}.", file.display())).unwrap_or_default();
        let id = &running.id;
        let alone = alone(&context.confinement);
        let note = format!("[{id} runs in the background. You are told when it ends{on}{alone}.{file}]");
        let goes_on = Some(GoesOn { id: id.clone(), began_there: true });
        Ok(ToolOutput { goes_on, ..output(&said, &note, gap, None, running) })
    }

    fn ended(&self, running: &Arc<Running>, code: i32, folder: &Path, context: &ToolContext) -> ToolOutput {
        // The engine can run it again after a yes to the hosts it was refused, from where it began.
        let may_run_again = matches!(running.phase(), Phase::Ended(_))
            && failed(running, code)
            && !running.missed().hosts.is_empty();
        let mut notes = if may_run_again { String::new() } else { self.moved(running, folder, context) };
        let mut goes_on = None;
        if matches!(running.phase(), Phase::LeftRunning(_))
            && running.to_background(Arc::clone(&context.session), Wake::default(), false).is_none()
        {
            running.take_fresh();
            let stays = running.can_stay() && !context.session.outlives_the_answer();
            let after = if stays { ", also when you are done" } else { "" };
            notes.push_str(&format!(
                "[something it started goes on as {0}{after}; KillShell stops it{1}]\n",
                running.id,
                alone(&context.confinement)
            ));
            // The command is over. What it left is there from its start, such as a server.
            goes_on = Some(GoesOn { id: running.id.clone(), began_there: true });
        }
        ToolOutput { goes_on, ..finished(running, code, &notes, context, may_run_again) }
    }

    fn goes_on(
        &self,
        running: &Arc<Running>,
        wake: Wake,
        context: &ToolContext,
        folder: &Path,
        why: &str,
    ) -> ToolOutput {
        if let Some(code) = running.to_background(Arc::clone(&context.session), wake, false) {
            return self.ended(running, code, folder, context);
        }
        running.take_fresh();
        let then = if context.session.outlives_the_answer() {
            "You are told when it ends. BashOutput shows more, KillShell stops it."
        } else {
            "It ends with your last answer. If you need it, wait with BashOutput and a timeout; KillShell \
             stops it."
        };
        let note = format!("[{why} as {id}. {then}]", id = running.id);
        let (said, gap) = running.text();
        let goes_on = Some(GoesOn { id: running.id.clone(), began_there: false });
        ToolOutput { goes_on, ..output(&said, &note, gap, None, running) }
    }

    /// Follow the shell to where it ended, and say so.
    fn moved(&self, running: &Running, before: &Path, context: &ToolContext) -> String {
        let Some(after) = running.folder().filter(|after| after != before && after.is_dir()) else {
            return String::new();
        };
        if crate::paths::real(&after) == crate::paths::real(before) {
            return String::new();
        }
        self.go_to(context, &after);
        format!("[you are now in {}]\n", after.display())
    }
}

/// Stands before a step in what the shell says at its end. No folder begins like that.
const STEP: &str = "step ";

/// Not for security, but so that no output can pretend to be the shell.
fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

/// The command as the shell gets it. First of all it can't wait for input that never comes,
/// and at its end it says where it is. The text of the command itself stays as it was allowed.
///
/// With `notes_steps` it also says how each step ended. The command must not notice: a word of `case` runs nothing, so
/// `$?`, `PIPESTATUS` and `$_` stay as they are, and nothing is printed before the end.
fn wrapped(
    command: &str,
    mark: &str,
    (terminal, notes_steps): (bool, bool),
    writes_to: Option<&Path>,
) -> String {
    let place = if cfg!(windows) { "$(pwd -W 2>/dev/null || pwd)" } else { "$PWD" };
    let mut lines = String::new();
    if !terminal {
        // With one pipe for both, errors stay between the lines they belong to.
        lines.push_str("exec </dev/null 2>&1\n");
    }
    if let Some(path) = writes_to {
        lines.push_str(&format!("exec >>'{}' 2>&1\n", path.to_string_lossy().replace('\'', r"'\''")));
    }
    let folder = format!("printf \"\\033]{mark}%s\\007\" \"{place}\"");
    lines.push_str(&format!("trap '{folder}' EXIT"));
    if notes_steps {
        // Other shells know no arrays. They never read these words, and `()` would be a mistake for some of them even
        // here. On the same line, so that a shell gives every line of the command the number it had.
        lines.push_str(&format!(
            "; if [ -n \"${{BASH_VERSION-}}\" ]; then eval '__steps=()'; \
             trap 'printf \"\\033]{mark}{STEP}%s\\007\" \"${{__steps[@]-}}\" \"$? ${{PIPESTATUS[*]-}}\"; {folder}' EXIT; \
             trap 'case \"${{__steps[${{#__steps[@]}}]:=$? ${{PIPESTATUS[*]-}}}}\" in esac' DEBUG; fi"
        ));
    }
    format!("{lines}\n{command}")
}

async fn interrupted(running: &Running) -> ToolError {
    running.stop("interrupted");
    running.all_ended().await;
    let (said, gap) = running.text();
    let printed = if said.trim().is_empty() {
        "It had printed nothing.".to_owned()
    } else {
        format!("It had printed:\n{said}")
    };
    let text = format!("stopped after {} s. {printed}", running.started.elapsed().as_secs());
    let mut display = about(&said, "", gap, None, running);
    // The screen says by itself that it was stopped, and when.
    display["words"] = said.into();
    ToolError::Stopped(Box::new(ToolOutput { display: Some(display), ..ToolOutput::text(text) }))
}

fn finished(
    running: &Running,
    code: i32,
    notes: &str,
    context: &ToolContext,
    may_run_again: bool,
) -> ToolOutput {
    let (said, gap) = running.text();
    let missed = running.missed();
    // Whoever can run it again says what was refused, together with what came of it.
    let told = lines(&missed.told(!may_run_again, code != 0));
    let mut notes = format!("{notes}{told}");
    if code == 0 {
        let said = if said.is_empty() && notes.is_empty() { "(no output)" } else { &said };
        return output(said, &notes, gap, Some(code), running);
    }
    notes.push_str(&format!("[exit code {code}{}]", meaning(code)));
    // What a program prints counts only for one that doesn't know of our proxy.
    if let Confinement::Sandbox { writable, .. } = &context.confinement
        && missed.is_empty()
        && looks_confined(&said)
    {
        let hosts = wanted::hosts(&said);
        let wanted = if hosts.is_empty() {
            String::new()
        } else {
            format!(" It wanted to reach {}; name that in the reason.", hosts.join(", "))
        };
        let folder = context.cwd.canonicalize().unwrap_or_else(|_| context.cwd.clone());
        let is_open = writable.iter().any(|open| folder.starts_with(open));
        let place = match is_open {
            // A mount covers each of them, and who replaces one hears that it is busy.
            true if said.contains(".git/") => {
                "in the project, and there not to what .git keeps of settings and hooks,"
            }
            true => "in the project",
            false => "to the temporary folder $TMPDIR",
        };
        notes.push_str(&format!(
            "\n[This may be the sandbox: it allows writing only {place} and no network.{wanted} If \
             the command needs more, run it again with unconfined_reason.]",
        ));
    }
    if let Some(why) = out_of_reach(running, &said, &context.confinement) {
        notes.push_str(why);
    }
    let refused_hosts = if may_run_again { missed.hosts } else { Vec::new() };
    let is_error = failed(running, code);
    ToolOutput { is_error, refused_hosts, ..output(&said, &notes, gap, Some(code), running) }
}

/// Why nobody answered on this computer, when it can be that a server of the agent runs all the same. The
/// model would search for a fault that isn't there.
fn out_of_reach(running: &Running, said: &str, confinement: &Confinement) -> Option<&'static str> {
    const SIGNS: [&str; 3] = ["onnection refused", "ECONNREFUSED", "ouldn't connect to server"];
    let Confinement::Sandbox { alone, .. } = confinement else { return None };
    if !SIGNS.iter().any(|sign| said.contains(sign)) {
        return None;
    }
    if *alone {
        return Some("\n[A command with a secret runs alone, so it can't reach a server you started.]");
    }
    running.is_beside_others.then_some(
        "\n[If this was a server you started: it is out of reach when the settings have closed or opened a file \
         for commands since then. Start it again.]",
    )
}

/// Notes of the program, each on a line of its own.
fn lines(notes: &[String]) -> String {
    notes.iter().map(|note| format!("[{note}]\n")).collect()
}

fn failed(running: &Running, code: i32) -> bool {
    code != 0 && !(code == 1 && says_no_with_one(&running.command))
}

/// `code` is how the command ended by itself, and absent while it runs or when it was stopped.
fn output(said: &str, notes: &str, gap: Option<Gap>, code: Option<i32>, running: &Running) -> ToolOutput {
    let mut notes = notes.to_owned();
    if !running.lost.is_empty() {
        let names = running.lost.join(", ");
        let note = format!("[not set outside the sandbox, because a file of the project sets it: {names}]");
        notes = join(&notes, &note);
    }
    let display = about(said, &notes, gap, code, running);
    let steps = running.steps();
    ToolOutput { display: Some(display), exit_code: code, steps, ..ToolOutput::text(join(said, &notes)) }
}

/// For the screen: it shows the end, says how much there is before it, and finds all of it in the file. `notes` are
/// our own words behind what the command printed.
fn about(said: &str, notes: &str, gap: Option<Gap>, code: Option<i32>, running: &Running) -> Value {
    let mut display = json!({
        "kind": "command",
        "shell_id": running.id,
        "exit_code": code,
        "file": running.file(),
        "notes": notes.trim_end().lines().count(),
    });
    if let Some(gap) = gap {
        let after = join(&said[gap.end..], notes).trim_end().lines().count();
        display["left_out"] = json!({"lines": gap.lines, "after": after});
        let (bytes, is_all) = running.saved();
        display["saved"] = json!({"bytes": bytes, "all": is_all});
    }
    display
}

/// Who can connect to a server of this command. Models don't know it.
fn alone(confinement: &Confinement) -> &'static str {
    match confinement {
        Confinement::None => "",
        Confinement::Sandbox { alone: true, .. } => {
            ". It has a secret and runs alone: nobody can connect to it, your other commands neither"
        }
        Confinement::Sandbox { .. } => {
            ". Your other commands can connect to it, and nobody outside the sandbox: a server for others needs \
             unconfined_reason"
        }
    }
}

fn join(said: &str, notes: &str) -> String {
    let end = if said.is_empty() || said.ends_with('\n') || notes.is_empty() { "" } else { "\n" };
    format!("{said}{end}{notes}")
}

fn meaning(code: i32) -> &'static str {
    match code {
        126 => ": the file is not executable",
        127 => ": a program was not found",
        130 => ": interrupted",
        137 => ": killed, perhaps because memory ran out",
        139 => ": it crashed (segmentation fault)",
        143 => ": ended from outside",
        _ => "",
    }
}

fn looks_confined(said: &str) -> bool {
    const SIGNS: &[&str] = &[
        "Operation not permitted",
        "Device or resource busy",
        "Read-only file system",
        "Permission denied",
        "Could not resolve host",
        "Temporary failure in name resolution",
        "Network is unreachable",
        "getaddrinfo",
        "ENOTFOUND",
        "EAI_AGAIN",
        "no such host",
        "Name or service not known",
        "nodename nor servname",
        "EROFS",
        "EPERM",
    ];
    SIGNS.iter().any(|sign| said.contains(sign))
}

/// `grep` and its like answer "no" with exit code 1. That is no failure.
fn says_no_with_one(command: &str) -> bool {
    // Only what stands outside of quotes parts commands: `grep "a|b"` is one.
    let (mut last, mut quote) = (0, None);
    let command = command.trim();
    for (at, c) in command.char_indices() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (None, '|' | ';' | '&' | '\n') => last = at + 1,
            (Some(open), c) if c == open => quote = None,
            _ => {}
        }
    }
    let last = &command[last..];
    let mut words = last.split_whitespace();
    let program = words.next().unwrap_or_default();
    let program = program.rsplit('/').next().unwrap_or_default();
    match program {
        "grep" | "egrep" | "fgrep" | "rg" | "find" | "diff" | "cmp" | "test" | "[" | "[[" | "pgrep"
        | "which" => true,
        "git" => matches!(words.find(|word| !word.starts_with('-')), Some("diff" | "grep")),
        _ => false,
    }
}

/// A program that asks and gets no answer prints a line without an end, and then nothing.
fn waits_for_input(running: &Running) -> Option<String> {
    let (quiet, line) = running.quiet();
    let line = line.trim_end();
    if running.terminal {
        let waits = quiet > Duration::from_secs(if line.is_empty() { 8 } else { 2 });
        return waits
            .then(|| "It waits, perhaps for input: type with BashOutput `input`. It goes on".to_owned());
    }
    let lower = line.to_lowercase();
    let asks = ["password", "passphrase", "[y/n]", "(y/n)", "yes/no", "continue?", "press ", "are you sure"];
    let is_question = lower.ends_with('?') || asks.iter().any(|ask| lower.contains(ask));
    (quiet > Duration::from_secs(5) && is_question).then(|| {
        format!(
            "It seems to wait for an answer to `{}`, and nobody can type one. Stop it and use a flag such as \
             --yes, or run it with tty. It goes on",
            running::short(line)
        )
    })
}

fn list(shells: &Shells) -> String {
    let alive: Vec<String> =
        shells.alive().iter().map(|r| format!("{} ({})", r.id, running::short(&r.command))).collect();
    if alive.is_empty() { "None is running.".to_owned() } else { format!("Running: {}.", alive.join(", ")) }
}

fn find(shared: &Shared, id: &str) -> Result<Arc<Running>, ToolError> {
    shared
        .shells
        .get(id)
        .ok_or_else(|| ToolError::Failed(format!("There is no command `{id}`. {}", list(&shared.shells))))
}

pub struct BashOutput {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct OutputArgs {
    shell_id: String,
    filter: Option<String>,
    input: Option<String>,
    timeout: Option<f64>,
}

impl BashOutput {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            spec: spec(
                "BashOutput",
                "New output of a background command.",
                json!({
                    "shell_id": {"type": "string"},
                    "filter": {"type": "string", "description": "Regex for the lines to get"},
                    "input": {"type": "string", "description": "Type this into a tty one; end a line with \\n"},
                    "timeout": {"type": "number", "minimum": 0,
                        "description": "ms to wait for more"},
                }),
                &["shell_id"],
            ),
            shared,
        }
    }
}

#[async_trait::async_trait]
impl Tool for BashOutput {
    from_spec!();

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let Some(typed) = input["input"].as_str() else { return Ok(Access::None) };
        // What is typed into a shell is a command like any other, and runs where the shell does.
        let shell = input["shell_id"].as_str().and_then(|id| self.shared.shells.get(id));
        let is_outside = shell.is_some_and(|shell| !shell.is_confined);
        Ok(Access::Execute {
            command: typed.to_owned(),
            cwd: self.shared.folder(context),
            unconfined_reason: is_outside.then(|| "It is typed into a command that runs there.".to_owned()),
            hosts: Vec::new(),
        })
    }

    fn secrets(&self, input: &Value) -> Option<SecretWant> {
        input["input"].as_str()?;
        let names = self.shared.shells.get(input["shell_id"].as_str()?)?.secrets.clone();
        (!names.is_empty()).then_some(SecretWant { names, has_them: true })
    }

    fn title(&self, input: &Value) -> String {
        match input["input"].as_str() {
            Some(_) => format!("{} ← {}", shown(input, "shell_id"), shown(input, "input")),
            None => shown(input, "shell_id"),
        }
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: OutputArgs = parse(&self.spec, input)?;
        let filter = match &args.filter {
            Some(pattern) => Some(
                Regex::new(pattern)
                    .map_err(|error| refusal(&self.spec, &[format!("`filter` is not a regex: {error}")]))?,
            ),
            None => None,
        };
        let running = find(&self.shared, &args.shell_id)?;
        let watching = running.watch();
        if let Some(typed) = args.input {
            if !running.terminal {
                return Err(ToolError::Failed(format!(
                    "Nothing can be typed into {}: start it with tty.",
                    running.id
                )));
            }
            // A new prompt must not be taken for the old one.
            running.take_fresh();
            if !running.write(typed.into_bytes()).await {
                return Err(ToolError::Failed(format!("{} has ended.", running.id)));
            }
            answer(&running, args.timeout.map_or(NOTHING_NEW, time), &context).await;
        } else {
            let wait = args.timeout.map_or(NOTHING_NEW, time);
            something_new(&running, filter.as_ref(), args.timeout.is_some(), wait, &context).await;
        }
        let phase = watching.done();
        let (fresh, cut) = running.take_fresh();
        let options = &self.shared.options;
        let part = format!("{}-{:08x}.txt", running.id, random() as u32);
        let mut shown =
            Output::new(options.output_limit, options.output_folder.join(part), Arc::clone(&options.room));
        for line in fresh.lines().filter(|line| filter.as_ref().is_none_or(|filter| filter.is_match(line))) {
            shown.line(line);
        }
        let (mut text, mut gap) = shown.text();
        shown.flush();
        if cut {
            const OLDER: &str = "[older output is only in the file]\n";
            text.insert_str(0, OLDER);
            gap.iter_mut().for_each(|gap| gap.end += OLDER.len());
        }
        let (_, open_line) = running.quiet();
        text.push_str(&open_line);
        let seconds = running.started.elapsed().as_secs();
        let state = match phase {
            Phase::Ended(code) => {
                let missed = lines(&running.missed().told(true, code != 0));
                format!("{missed}[ended with exit code {code}{}]", meaning(code))
            }
            Phase::LeftRunning(_) | Phase::Running if text.is_empty() => {
                format!("[nothing new; it runs since {seconds} s, and you are told when it ends]")
            }
            Phase::LeftRunning(_) | Phase::Running => format!("[it runs since {seconds} s]"),
        };
        // A shell that has left a server behind has ended, and was reported when it did.
        let code = match phase {
            Phase::Ended(code) if !running.was_stopped() => Some(code),
            _ => None,
        };
        let mut done = output(&text, &state, gap, code, &running);
        // What was cut here lies in a file of its own.
        if let (Some(display), Some(file)) = (&mut done.display, shown.file()) {
            let (bytes, is_all) = shown.saved();
            (display["file"], display["saved"]) = (json!(file), json!({"bytes": bytes, "all": is_all}));
        }
        Ok(done)
    }
}

/// Wait for what the model wants to see: the end, or a line that passes the filter. Without a
/// time of its own, any new output will do.
async fn something_new(
    running: &Running,
    filter: Option<&Regex>,
    to_the_end: bool,
    wait: Duration,
    context: &ToolContext,
) {
    let until = Instant::now() + wait;
    let mut heard = running.heard();
    loop {
        let fresh = running.peek_fresh();
        let is_there = match filter {
            Some(filter) => fresh.lines().any(|line| filter.is_match(line)),
            None => !to_the_end && !fresh.is_empty(),
        };
        if is_there {
            return;
        }
        tokio::select! {
            () = running.all_ended() => return,
            () = context.cancel.cancelled() => return,
            () = sleep_until(until) => return,
            changed = heard.changed() => if changed.is_err() { return },
        }
    }
}

/// After typing: until the program has said something and is quiet again.
async fn answer(running: &Running, wait: Duration, context: &ToolContext) {
    let (typed, until) = (Instant::now(), Instant::now() + wait);
    loop {
        tokio::select! {
            () = running.all_ended() => return,
            () = context.cancel.cancelled() => return,
            () = sleep_until(until) => return,
            () = sleep(Duration::from_millis(100)) => {
                let (quiet, _) = running.quiet();
                if quiet < typed.elapsed() && quiet > Duration::from_millis(400) {
                    return;
                }
            }
        }
    }
}

pub struct KillShell {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct KillArgs {
    shell_id: String,
}

impl KillShell {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            spec: spec(
                "KillShell",
                "Stop a background command.",
                json!({"shell_id": {"type": "string"}}),
                &["shell_id"],
            ),
            shared,
        }
    }
}

#[async_trait::async_trait]
impl Tool for KillShell {
    from_spec!();

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "shell_id")
    }

    async fn run(&self, input: Value, _context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: KillArgs = parse(&self.spec, input)?;
        let running = find(&self.shared, &args.shell_id)?;
        if let Phase::Ended(code) = running.phase() {
            return Ok(ToolOutput::text(format!("{} had already ended with exit code {code}.", running.id)));
        }
        running.stop(BY_THE_MODEL);
        running.all_ended().await;
        Ok(ToolOutput::text(format!("Stopped {} ({}).", running.id, running::short(&running.command))))
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use std::process::Command;

    use super::*;

    /// What people and models write, with a program that ends with 3 for their tests.
    const LINES: [&str; 28] = [
        "sh -c 'exit 3'",
        "sh -c 'echo a; exit 3' 2>&1 | tail -20",
        "sh -c 'exit 3' > f 2>&1; code=$?; tail -5 f; echo \"exit $code\"",
        "sh -c 'exit 3' | tail -1; echo \"exit ${PIPESTATUS-none}\"",
        "sh -c 'exit 3' | tee f | tail -1 && echo yes || echo no",
        "sh -c 'exit 3' || true",
        "sh -c 'exit 3' && echo ok || echo bad",
        "sh -c 'exit 3' | cat; exit 4",
        "false && echo a; echo b",
        "cd / && sh -c 'exit 3' 2>&1 | tail -1",
        "(cd / && sh -c 'exit 3') 2>&1 | tail -1; echo x",
        "out=$(sh -c 'echo a; exit 3' 2>&1); echo \"$out\" | tail -1",
        "source ./env.sh && sh -c 'exit 3' 2>&1 | tail -5",
        ". ./env.sh && sh -c 'exit 3' 2>&1 | tail -5",
        "sh -c 'exit 3' & wait; echo x",
        "echo one two; echo \"last was $_\"",
        "mkdir -p a/b && cd $_ && pwd | sed 's/.*a.b/ab/'",
        "set -e; sh -c 'exit 3' | tail -1; false; echo never",
        "set -o pipefail; sh -c 'exit 3' | tail -1; echo $?",
        "set -eu; echo $?",
        "f() { echo in; false; }; f; echo after",
        "{ sh -c 'exit 3'; echo inner; } > g; cat g",
        "if sh -c 'exit 3'; then echo a; else echo b; fi",
        "for i in 1 2 3; do echo $i; done | tail -1",
        "set -a; X=1; env | grep -c __steps; true",
        "nosuchprogram 2>&1 | tail -2",
        "echo a\nnosuchprogram\necho $?",
        "exec sh -c 'exit 5'",
    ];

    #[derive(Debug, PartialEq)]
    struct Said {
        text: String,
        code: Option<i32>,
        folder: Option<String>,
    }

    /// What the line said without what we say ourselves, and the steps that were noted.
    fn said(shell: &[&str], line: &str, notes_steps: bool) -> (Said, Vec<String>) {
        let place = tempfile::tempdir().unwrap();
        std::fs::write(place.path().join("env.sh"), "A=1; export A\nready() { true; }\nready\n").unwrap();
        let line = wrapped(line, "7773;x;", (false, notes_steps), None);
        let args = shell[1..].iter().copied().chain(["-c", &line]);
        let output = Command::new(shell[0]).args(args).current_dir(place.path()).output().unwrap();
        assert!(output.stderr.is_empty(), "both go one way");
        let text = String::from_utf8(output.stdout).unwrap();
        // The same folder has two names on a Mac.
        let root = place.path().canonicalize().unwrap().display().to_string();
        let text = text.replace(&root, "").replace(&place.path().display().to_string(), "");
        let marks = Regex::new("\u{1b}\\]7773;x;([^\u{7}]*)\u{7}").unwrap();
        let (steps, folders): (Vec<_>, Vec<_>) = marks
            .captures_iter(&text)
            .map(|mark| mark[1].to_owned())
            .partition(|mark| mark.starts_with(STEP));
        assert!(folders.len() < 2, "{folders:?}");
        let text = marks.replace_all(&text, "").into_owned();
        (Said { text, code: output.status.code(), folder: folders.into_iter().next() }, steps)
    }

    /// Whoever writes a line can't tell whether its steps were noted, in any shell that may run it. Bash alone notes
    /// them. The others don't read a word of that: a computer without Bash gets the same as ever.
    #[test]
    fn no_shell_shows_that_steps_are_noted() {
        let shells: [&[&str]; 5] =
            [&["bash"], &["env", "SHELLOPTS=nounset", "bash"], &["dash"], &["busybox", "sh"], &["zsh", "-f"]];
        let is_there = |shell: &&&[&str]| {
            let args = shell[1..].iter().copied().chain(["-c", "true"]);
            Command::new(shell[0]).args(args).output().is_ok_and(|output| output.status.success())
        };
        let shells: Vec<_> = shells.iter().filter(is_there).collect();
        println!("{shells:?}");
        assert!(
            shells.iter().any(|shell| shell[0] == "bash") && shells.len() > 2,
            "no other shell here: {shells:?}"
        );
        for shell in shells {
            for line in LINES {
                let ((plain, none), (noted, steps)) = (said(shell, line, false), said(shell, line, true));
                assert_eq!(plain, noted, "{shell:?}: {line}");
                assert!(none.is_empty(), "{shell:?}: {line}");
                let has_steps = shell.contains(&"bash") && !line.starts_with("exec");
                assert_eq!(!steps.is_empty(), has_steps, "{shell:?}: {line}: {steps:?}");
            }
        }
    }
}
