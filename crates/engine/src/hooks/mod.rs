//! Programs of the person that run at certain moments of a session.
//!
//! The format is the public one of Claude Code's hooks: the same events, the same JSON on
//! standard input, the same exit codes and JSON answers, so scripts written for it work here.
//! The caller hands in only hooks that may run: none of a project the person doesn't trust.

mod answer;
pub(crate) mod given;
mod judge;
pub(crate) mod moments;
mod run;
mod tool;
mod watch;

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use blinkcode_net::Net;
use blinkcode_protocol::{EventBody, HookOutcome};
use regex::Regex;
use serde_json::{Value, json};
use tokio::{
    sync::Semaphore,
    task::{JoinSet, spawn_blocking},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub(crate) use answer::{Permission, Said};
use answer::{judged, read};
pub(crate) use judge::OF_HOOK;
pub use run::Started;

use crate::{
    News,
    host::{AgentHost, Input},
    lock,
};

/// The usual limit for one hook.
const NORMAL_TIME: Duration = Duration::from_secs(600);
/// While one of these runs the person waits, so it gets less.
const SHORT_TIME: Duration = Duration::from_secs(30);
/// For one question to a model, and for a small agent.
const QUESTION_TIME: Duration = Duration::from_secs(30);
const JUDGE_TIME: Duration = Duration::from_secs(60);
/// So many of these work at the same time, and the others wait for a place.
const ASKED_AT_ONCE: usize = 12;
/// Two judges that wait for each other would never end.
const NO_JUDGE_FOR_A_JUDGE: &str = "A hook wants an agent to look at this call first, and you are such an \
                                    agent yourself. Find out what you need with Read, Glob and Grep.";
/// All hooks at the end of a session together. Nobody waits longer for a program to close.
const END_TIME: Duration = Duration::from_millis(1_500);
/// Longer text for the model goes to a file, and the model gets the path.
const LONGEST_CONTEXT: usize = 10_000;

/// One hook, ready to run.
#[derive(Debug, Clone, PartialEq)]
pub struct Hook {
    /// Such as `PreToolUse`.
    pub event: String,
    /// Which tools or other values it is for. A list such as `Edit|Write` means exactly
    /// these; anything with other signs is a regular expression. Absent or `*` means all.
    pub matcher: Option<String>,
    /// A permission rule. The hook runs only for calls it matches.
    pub condition: Option<String>,
    pub action: HookAction,
    pub timeout: Option<Duration>,
    /// Don't wait for it. What it says reaches the model with a later message.
    pub in_background: bool,
    /// In the background, and an exit code of 2 wakes the model.
    pub wakes: bool,
    /// When the hook itself fails, the action is blocked.
    pub must_work: bool,
    pub once: bool,
    /// Shown while it runs.
    pub status: Option<String>,
    /// More variables, such as `CLAUDE_PLUGIN_ROOT`.
    pub env: Vec<(String, String)>,
    /// The person or the company wrote it. What another hook exports counts only for commands in
    /// the sandbox, because the agent can change what lies behind it.
    pub is_own: bool,
    /// Its yes answers a question. Not where a company lets only its own rules allow anything, and
    /// somebody else wrote the hook: that would be a rule by another name.
    pub may_allow: bool,
}

/// Variables hooks wrote for later commands.
#[derive(Debug, Default)]
pub(crate) struct Exports {
    pub own: Vec<(String, String)>,
    /// Those of a project's or a plugin's hooks. They never leave the sandbox.
    pub inside: Vec<(String, String)>,
}

#[derive(Clone)]
pub enum HookAction {
    Command(Arc<dyn HookCommand>),
    /// The JSON is posted there, and the answer is read like standard output.
    Http {
        url: String,
        headers: Vec<(String, String)>,
    },
    /// One question to a model.
    Question {
        /// What the person wants to know. `$ARGUMENTS` stands for what happens, as JSON.
        prompt: String,
        /// `None` is the model that does the work.
        model: Option<String>,
        /// After a no the work goes on and the model hears why. Otherwise the turn ends there.
        goes_on: bool,
    },
    /// A small agent that looks for itself before it answers.
    Judge {
        prompt: String,
        model: Option<String>,
    },
    /// A tool of an MCP server. Its answer is read like standard output.
    Tool {
        server: String,
        tool: String,
        /// `${tool_input.file_path}` stands for a value of what happens.
        input: Value,
    },
}

/// The command of a hook. It may run a file of the project, which can change between two starts,
/// so the command line is given out only at the moment it is started.
#[async_trait::async_trait]
pub trait HookCommand: Send + Sync {
    /// What the screen and the log call it. The same words mean the same command.
    fn shown(&self) -> String;

    /// Makes sure that it may start now, calls `start` once with the command line, and makes
    /// sure that nothing was swapped meanwhile. Dropping what `start` gave ends the program. An
    /// error says to the person why it did not run.
    async fn start(&self, start: StartHook<'_>) -> Result<Started, String>;
}

/// Starts a command line, in the folder and with the variables of a hook.
pub type StartHook<'a> = Box<dyn FnOnce(CommandLine) -> std::io::Result<Started> + Send + 'a>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandLine {
    /// A line for the shell, or the program when `args` is there.
    pub command: String,
    pub args: Option<Vec<String>>,
    /// `bash` or `powershell`. Absent, the system's own shell.
    pub shell: Option<String>,
}

impl HookAction {
    /// What the screen and the log call it.
    fn name(&self) -> String {
        match self {
            Self::Command(command) => command.shown(),
            Self::Http { url, .. } => url.clone(),
            Self::Question { prompt, .. } | Self::Judge { prompt, .. } => in_one_line(prompt),
            Self::Tool { server, tool, .. } => format!("{server} › {tool}"),
        }
    }

    /// The same for two hooks that do the same.
    fn key(&self) -> String {
        match self {
            Self::Question { prompt, model, goes_on } => format!("question {model:?} {goes_on} {prompt}"),
            Self::Judge { prompt, model } => format!("judge {model:?} {prompt}"),
            Self::Tool { input, .. } => format!("{} {input}", self.name()),
            Self::Command(_) | Self::Http { .. } => self.name(),
        }
    }

    fn asks_a_model(&self) -> bool {
        matches!(self, Self::Question { .. } | Self::Judge { .. })
    }
}

fn in_one_line(prompt: &str) -> String {
    const MOST: usize = 80;
    let words = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}…", words[..at].trim_end()),
        None => words,
    }
}

impl PartialEq for HookAction {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Http { url, headers }, Self::Http { url: other, headers: others }) => {
                url == other && headers == others
            }
            _ => std::mem::discriminant(self) == std::mem::discriminant(other) && self.key() == other.key(),
        }
    }
}

/// Headers may hold secrets.
impl std::fmt::Debug for HookAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HookAction({:?})", self.name())
    }
}

/// The hooks of a session and what they run with.
#[derive(Clone, Default)]
pub struct Hooks {
    pub list: Vec<Hook>,
    /// The whole environment of a hook. No key of ours or of a provider belongs in it.
    pub env: Vec<(String, String)>,
    /// The session file, for hooks that read it.
    pub transcript: Option<PathBuf>,
    /// For hooks that are web addresses. Without it they fail.
    pub net: Option<Net>,
    /// Where long texts for the model go, and what a hook hands on. No command may write there.
    pub scratch: PathBuf,
}

pub(crate) struct HookSet {
    hooks: Mutex<Arc<Vec<Hook>>>,
    setup: Hooks,
    session_id: String,
    done_once: Mutex<HashSet<String>>,
    /// Hooks nobody waits for, except the end of the session, for a moment.
    pub aside: TaskTracker,
    pub exported: Arc<Mutex<Exports>>,
    /// Places for hooks that ask a model.
    asking: Semaphore,
    /// Files a hook wants to hear about, besides those a matcher names.
    watched: Mutex<Vec<PathBuf>>,
    is_watching: AtomicBool,
}

/// One moment at which hooks may run.
pub(crate) struct Moment<'a> {
    pub event: &'a str,
    /// What the matcher is compared with, such as the tool's name.
    pub subject: &'a str,
    /// The fields of this event, beside those every event has.
    pub fields: Value,
    /// Whether a rule in `if` fits. Asked only for hooks that have one.
    pub fits: &'a (dyn Fn(&str) -> bool + Sync),
}

impl<'a> Moment<'a> {
    pub fn new(event: &'a str, subject: &'a str, fields: Value) -> Self {
        Self { event, subject, fields, fits: &|_| true }
    }
}

impl HookSet {
    pub fn new(mut setup: Hooks, session_id: String) -> Self {
        let hooks = Mutex::new(Arc::new(std::mem::take(&mut setup.list)));
        Self {
            hooks,
            setup,
            session_id,
            done_once: Mutex::default(),
            aside: TaskTracker::new(),
            exported: Arc::default(),
            asking: Semaphore::new(ASKED_AT_ONCE),
            watched: Mutex::default(),
            is_watching: AtomicBool::new(false),
        }
    }

    /// Settings changed. Hooks that run now go on to their end.
    pub fn replace(&self, list: Vec<Hook>) {
        *lock(&self.hooks) = Arc::new(list);
    }

    /// A folder for texts that are too long for the conversation.
    pub fn scratch(&self) -> &std::path::Path {
        &self.setup.scratch
    }

    pub fn has(&self, event: &str) -> bool {
        lock(&self.hooks).iter().any(|hook| hook.event == event)
    }

    /// The hooks for a moment. The same action in two files runs once.
    fn matching(&self, moment: &Moment<'_>) -> Vec<Hook> {
        let hooks = Arc::clone(&lock(&self.hooks));
        let mut found: Vec<Hook> = Vec::new();
        for hook in hooks.iter().filter(|hook| hook.event == moment.event) {
            let names = given::names_of(moment.event, moment.subject);
            let matcher = hook.matcher.as_deref();
            let is_for = |name: &&str| match moment.event {
                "FileChanged" => watch::names_file(matcher, name),
                _ => matches(matcher, name),
            };
            let fits = names.iter().any(is_for)
                && hook.condition.as_deref().is_none_or(moment.fits)
                && !found.iter().any(|other| other.action == hook.action);
            // Only one that fits is used up.
            let is_first = || {
                !hook.once || lock(&self.done_once).insert(format!("{}\n{}", hook.event, hook.action.key()))
            };
            if fits && is_first() {
                found.push(hook.clone());
            }
        }
        found
    }

    fn time_for(&self, hook: &Hook) -> Duration {
        hook.timeout.unwrap_or(match hook.event.as_str() {
            _ if matches!(hook.action, HookAction::Question { .. }) => QUESTION_TIME,
            _ if matches!(hook.action, HookAction::Judge { .. }) => JUDGE_TIME,
            "UserPromptSubmit"
            | "UserPromptExpansion"
            | "Interrupt"
            | "PreModelSwitch"
            | "PostModelSwitch" => SHORT_TIME,
            _ => NORMAL_TIME,
        })
    }
}

/// `Edit|Write` and `Edit, Write` are lists of exact names. Anything else is a pattern.
fn matches(matcher: Option<&str>, subject: &str) -> bool {
    let Some(matcher) = matcher.map(str::trim).filter(|text| !text.is_empty() && *text != "*") else {
        return true;
    };
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '|' | ',' | ' ');
    if matcher.chars().all(plain) {
        return matcher.split(['|', ',']).any(|name| name.trim() == subject);
    }
    // A pattern that can't be read guards nothing. It counts as fitting, so that a guard
    // with a typing mistake is noticed and not skipped.
    Regex::new(matcher).map_or(true, |pattern| pattern.is_match(subject))
}

impl AgentHost {
    /// Runs the hooks for a moment side by side and puts together what they said. Hooks in
    /// the background are started and not waited for.
    pub async fn hooks(self: &Arc<Self>, moment: Moment<'_>, cancel: &CancellationToken) -> Said {
        let set = Arc::clone(&self.shared.hooks);
        let is_judge = self.is_judge.load(Ordering::Relaxed);
        if is_judge && matches!(moment.event, "SubagentStart" | "SubagentStop") {
            return Said::default();
        }
        let mut hooks = set.matching(&moment);
        if is_judge && hooks.iter().any(|hook| matches!(hook.action, HookAction::Judge { .. })) {
            if moment.event == "PreToolUse" && !judge::ONLY_LOOKS.contains(&moment.subject) {
                return Said { block: Some(NO_JUDGE_FOR_A_JUDGE.into()), ..Said::default() };
            }
            hooks.retain(|hook| !matches!(hook.action, HookAction::Judge { .. }));
        }
        if hooks.is_empty() {
            return Said::default();
        }
        let input = Arc::new(self.hook_input(&moment).to_string());
        let mut running = JoinSet::new();
        for (place, hook) in hooks.into_iter().enumerate() {
            let (host, input) = (Arc::clone(self), Arc::clone(&input));
            if hook.in_background || hook.wakes {
                tokio::spawn(async move { host.run_in_background(hook, &input).await });
            } else {
                running.spawn(async move { (place, host.run_hook(&hook, &input).await) });
            }
        }
        let mut answers = Vec::new();
        loop {
            tokio::select! {
                biased;
                () = cancel.cancelled() => break,
                done = running.join_next() => match done {
                    Some(Ok(answer)) => answers.push(answer),
                    Some(Err(_)) => {}
                    None => break,
                },
            }
        }
        // In the order of the settings, whichever was faster.
        answers.sort_by_key(|(place, _)| *place);
        let mut said = Said::default();
        for (_, answer) in answers {
            said.add(answer);
        }
        for text in said.messages.drain(..) {
            self.emit(EventBody::Notice { text });
        }
        self.limit_context(&mut said);
        if let Some(paths) = said.watch.take() {
            self.watch_these(paths);
        }
        said
    }

    /// What happened outside the engine, such as a file of instructions that was read.
    pub fn hear_news(self: &Arc<Self>) {
        for News { event, subject, fields } in self.shared.parts.surroundings.news() {
            self.hooks_aside(event, subject, fields);
        }
    }

    /// Takes over hooks of changed settings.
    pub async fn hear_of_hooks(self: &Arc<Self>) {
        let around = Arc::clone(&self.shared.parts.surroundings);
        let Ok(Some(now)) = spawn_blocking(move || around.hooks()).await else { return };
        self.shared.hooks.replace(now.list);
        for text in now.notes {
            self.shared.outbox.emit(None, EventBody::Notice { text });
        }
        self.hear_news();
        self.watch_files();
    }

    /// For moments nobody waits for, such as a notification.
    pub fn hooks_aside(self: &Arc<Self>, event: &'static str, subject: String, fields: Value) {
        if self.shared.hooks.has(event) {
            let host = Arc::clone(self);
            self.shared.hooks.aside.spawn(async move {
                host.hooks(Moment::new(event, &subject, fields), &CancellationToken::new()).await;
            });
        }
    }

    /// The last hooks of a session, all of them within a short time.
    pub async fn end_hooks(self: &Arc<Self>, reason: &str) {
        if self.shared.hooks.has("SessionEnd") {
            let moment = Moment::new("SessionEnd", reason, json!({"reason": reason}));
            tokio::time::timeout(END_TIME, self.hooks(moment, &CancellationToken::new())).await.ok();
        }
        // One that tells of a failure must not be cut off by the end that follows.
        let aside = &self.shared.hooks.aside;
        aside.close();
        tokio::time::timeout(END_TIME, aside.wait()).await.ok();
    }

    async fn run_in_background(self: Arc<Self>, hook: Hook, input: &str) {
        let wakes = hook.wakes;
        let said = {
            let mut said = Said::default();
            said.add(self.run_hook(&hook, input).await);
            said
        };
        if let Some(reason) = said.block.filter(|_| wakes) {
            self.deliver(Input::Note(format!("A hook in the background reports: {reason}")));
        }
        for text in said.context.into_iter().chain(said.messages) {
            self.deliver(Input::Aside(format!("A hook in the background says: {text}")));
        }
    }

    async fn run_hook(self: &Arc<Self>, hook: &Hook, input: &str) -> Said {
        let set = &self.shared.hooks;
        // One that a judge waits for must not wait for the place of that judge.
        let needs_place = hook.action.asks_a_model() && !self.is_judge.load(Ordering::Relaxed);
        let _place = if needs_place { set.asking.acquire().await.ok() } else { None };
        let name = self.shared.masker.mask(&hook.action.name()).into_owned();
        let status = hook.status.clone();
        self.emit(EventBody::HookStarted { event: hook.event.clone(), name: name.clone(), status });
        let began = Instant::now();
        let time = set.time_for(hook);
        let mut exit_code = None;
        let mut said = match &hook.action {
            HookAction::Command(command) => {
                let (cwd, env) = (&self.place.cwd, self.hook_env(hook));
                let (done, exports) = run::command(&**command, cwd, env, input, time, set.scratch()).await;
                {
                    let mut exported = lock(&set.exported);
                    if hook.is_own { &mut exported.own } else { &mut exported.inside }.extend(exports);
                }
                exit_code = done.exit_code;
                read(done, hook)
            }
            HookAction::Http { url, headers } => {
                let done = match &set.setup.net {
                    Some(net) => run::http(net, url, headers, input, time).await,
                    None => run::Done::failed("there is no network for hooks here"),
                };
                exit_code = done.exit_code;
                read(done, hook)
            }
            HookAction::Question { prompt, model, goes_on } => {
                let answer = self.ask_question(prompt, model.as_deref(), input, time).await;
                judged(answer, hook, *goes_on)
            }
            HookAction::Judge { prompt, model } => {
                let answer = self.ask_judge(&hook.event, prompt, model.as_deref(), input, time).await;
                judged(answer, hook, true)
            }
            HookAction::Tool { server, tool, input: arguments } => {
                read(self.call_hook_tool((server, tool), arguments, input, time).await, hook)
            }
        };
        said.voids_yes = !hook.may_allow && said.updated_input.is_some();
        if !hook.may_allow && said.permission == Some(Permission::Allow) {
            said.permission = None;
            // Once is enough. No event is called that.
            if lock(&set.done_once).insert(format!("its yes\n{name}")) {
                said.messages.push(format!(
                    "The yes of the hook `{name}` doesn't count, because your company lets only its own rules \
                     allow anything."
                ));
            }
        }
        said.mask(&self.shared.masker);
        said.allowed_by = said.permission.filter(|word| *word == Permission::Allow).map(|_| name.clone());
        let outcome = match (&said.block, &said.trouble) {
            (Some(_), _) => HookOutcome::Blocked,
            (None, Some(_)) => HookOutcome::Failed,
            (None, None) => HookOutcome::Success,
        };
        self.emit(EventBody::HookFinished {
            event: hook.event.clone(),
            name,
            outcome,
            exit_code,
            message: said.block.clone().or(said.trouble.clone()),
            duration_ms: began.elapsed().as_millis() as u64,
        });
        said
    }

    fn hook_env(&self, hook: &Hook) -> Vec<(String, String)> {
        let cwd = self.shared.cwd.display().to_string();
        let mut env = self.shared.hooks.setup.env.clone();
        for name in ["CLAUDE_PROJECT_DIR", "BLINKCODE_PROJECT_DIR"] {
            if !env.iter().any(|(known, _)| known == name) {
                env.push((name.into(), cwd.clone()));
            }
        }
        let effort = self.effort_now().and_then(given::level);
        if let Some(level) = effort.as_ref().and_then(Value::as_str) {
            env.push(("CLAUDE_EFFORT".into(), level.to_owned()));
        }
        env.extend(hook.env.iter().cloned());
        env
    }

    /// Puts very long texts into files, so that a hook can't fill the context.
    fn limit_context(&self, said: &mut Said) {
        for (at, text) in said.context.iter_mut().enumerate() {
            if text.chars().count() <= LONGEST_CONTEXT {
                continue;
            }
            let name = format!("hook-{}-{at}.txt", self.shared.outbox.last_number());
            let path = self.shared.hooks.setup.scratch.join(name);
            let start: String = text.chars().take(LONGEST_CONTEXT / 5).collect();
            let saved = path.parent().is_some_and(|folder| std::fs::create_dir_all(folder).is_ok())
                && std::fs::write(&path, text.as_bytes()).is_ok();
            *text = if saved {
                format!("{start}\n[This text is long. All of it is in {}.]", path.display())
            } else {
                format!("{start}\n[The rest is left out, because it is very long.]")
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CC-611
    #[test]
    fn names_are_exact_and_patterns_are_not() {
        for (matcher, subject, expected) in [
            (None, "Edit", true),
            (Some("*"), "Edit", true),
            (Some(""), "Edit", true),
            (Some("Edit|Write"), "Edit", true),
            (Some("Edit, Write"), "Write", true),
            (Some("Edit|Write"), "NotebookEdit", false),
            (Some("mcp__a__.*"), "mcp__a__read", true),
            (Some("mcp__a__.*"), "mcp__b__read", false),
            (Some("Edit.*"), "NotebookEdit", true),
            (Some("^Edit$"), "NotebookEdit", false),
            (Some("(broken"), "Edit", true),
        ] {
            assert_eq!(matches(matcher, subject), expected, "{matcher:?} on {subject}");
        }
    }
}
