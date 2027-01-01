//! Programs of the person that run at certain moments of a session.
//!
//! The format is the public one of Claude Code's hooks: the same events, the same JSON on
//! standard input, the same exit codes and JSON answers, so scripts written for it work here.
//! The caller hands in only hooks that may run: none of a project the person doesn't trust.

mod answer;
mod run;

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use blinkcode_api::Tool;
use blinkcode_net::Net;
use blinkcode_protocol::{EventBody, HookOutcome, PermissionMode};
use regex::Regex;
use serde_json::{Map, Value, json};
use tokio::task::{JoinHandle, JoinSet, spawn_blocking};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use answer::read;
pub(crate) use answer::{Fault, Permission, Said};
pub use run::Started;

use crate::{
    calls::masked,
    host::{AgentHost, Input},
    lock,
};

/// The usual limit for one hook.
const NORMAL_TIME: Duration = Duration::from_secs(600);
/// While one of these runs the person waits, so it gets less.
const SHORT_TIME: Duration = Duration::from_secs(30);
/// All hooks at the end of a session together. Nobody waits longer for a program to close.
const END_TIME: Duration = Duration::from_millis(1_500);
/// Longer text for the model goes to a file, and the model gets the path.
const LONGEST_CONTEXT: usize = 10_000;

/// At these moments a hook can refuse something. One that is missing or broken there leaves a gap
/// like a missing `deny` rule, so the person hears of it at once.
const GUARDS: [&str; 3] = ["PreToolUse", "PermissionRequest", "UserPromptSubmit"];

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
    /// Said with it when it fails: which variables it didn't get.
    pub hint: Option<String>,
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

    /// Asked when it didn't work: whether nothing may go by without it all the same.
    fn must_work(&self) -> bool {
        false
    }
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

pub(crate) fn blocked_call(reason: &str) -> String {
    format!("A hook blocked this call: {reason}")
}

impl HookAction {
    /// What the screen and the log call it.
    fn name(&self) -> String {
        match self {
            Self::Command(command) => command.shown(),
            Self::Http { url, .. } => url.clone(),
        }
    }

    fn must_work(&self) -> bool {
        matches!(self, Self::Command(command) if command.must_work())
    }
}

impl PartialEq for HookAction {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Command(one), Self::Command(other)) => one.shown() == other.shown(),
            (Self::Http { url, headers }, Self::Http { url: other, headers: others }) => {
                url == other && headers == others
            }
            _ => false,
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
    /// Those of skills in use, and which agent they are for. The main agent's are for all.
    of_skills: Mutex<Vec<(Option<String>, Hook)>>,
    /// For the start of the session, which was over when they got their yes.
    late: Mutex<Vec<Hook>>,
    setup: Hooks,
    session_id: String,
    done_once: Mutex<HashSet<String>>,
    /// Hooks that did not work, by event and name. Each is told once.
    faulty: Mutex<HashSet<(String, String)>>,
    /// Hooks nobody waits for, except the end of the session, for a moment.
    aside: TaskTracker,
    /// The session has ended, and so do they.
    over: CancellationToken,
    pub exported: Arc<Mutex<Exports>>,
}

/// One moment at which hooks may run.
pub(crate) struct Moment<'a> {
    pub event: &'a str,
    /// What the matcher is compared with, such as the tool's name. Of several it has to fit one.
    pub subjects: Vec<String>,
    /// The fields of this event, beside those every event has.
    pub fields: Value,
    /// Whether a rule in `if` fits. Asked only for hooks that have one.
    pub fits: &'a (dyn Fn(&str) -> bool + Sync),
}

impl<'a> Moment<'a> {
    pub fn new(event: &'a str, subject: &str, fields: Value) -> Self {
        Self { event, subjects: vec![subject.to_owned()], fields, fits: &|_| true }
    }
}

impl HookSet {
    pub fn new(mut setup: Hooks, session_id: String) -> Self {
        let hooks = Mutex::new(Arc::new(std::mem::take(&mut setup.list)));
        Self {
            hooks,
            of_skills: Mutex::default(),
            late: Mutex::default(),
            setup,
            session_id,
            done_once: Mutex::default(),
            faulty: Mutex::default(),
            aside: TaskTracker::new(),
            over: CancellationToken::new(),
            exported: Arc::default(),
        }
    }

    /// Runs hooks beside the work. They belong to the session: it waits for them a moment, and ends them.
    pub fn beside<T: Default + Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> JoinHandle<T> {
        let over = self.over.clone();
        self.aside.spawn(async move { over.run_until_cancelled(work).await.unwrap_or_default() })
    }

    /// Settings changed. Hooks that run now go on to their end.
    pub fn replace(&self, list: Vec<Hook>) {
        let mut hooks = lock(&self.hooks);
        // Any other setting may have changed. What was told of the same hooks isn't told again.
        if **hooks != list {
            lock(&self.faulty).clear();
        }
        *hooks = Arc::new(list);
    }

    /// A skill is in use, so its hooks count from now on. Using it again adds nothing.
    pub fn add(&self, agent_id: Option<&str>, hooks: &[Hook]) {
        let mut known = lock(&self.of_skills);
        for hook in hooks {
            let is_there = known.iter().any(|(whose, there)| whose.as_deref() == agent_id && there == hook);
            if !is_there {
                known.push((agent_id.map(str::to_owned), hook.clone()));
            }
        }
    }

    /// A folder for texts that are too long for the conversation.
    pub fn scratch(&self) -> &std::path::Path {
        &self.setup.scratch
    }

    pub fn has(&self, event: &str) -> bool {
        lock(&self.hooks).iter().any(|hook| hook.event == event)
            || lock(&self.of_skills).iter().any(|(_, hook)| hook.event == event)
    }

    /// Those that should have run at the start of the session, once.
    pub fn take_late(&self) -> Vec<Hook> {
        std::mem::take(&mut lock(&self.late))
    }

    /// The hooks for a moment. The same action in two files runs once. In two plugins the same words
    /// are two actions, because each has variables of its own.
    fn matching(&self, moment: &Moment<'_>, agent_id: Option<&str>) -> Vec<Hook> {
        let mut hooks = lock(&self.hooks).to_vec();
        let of_skills = lock(&self.of_skills);
        let ours = of_skills.iter().filter(|(whose, _)| whose.is_none() || whose.as_deref() == agent_id);
        hooks.extend(ours.map(|(_, hook)| hook.clone()));
        drop(of_skills);
        self.fitting(&hooks, moment)
    }

    fn fitting(&self, hooks: &[Hook], moment: &Moment<'_>) -> Vec<Hook> {
        let mut found: Vec<Hook> = Vec::new();
        for hook in hooks.iter().filter(|hook| hook.event == moment.event) {
            let fits = moment.subjects.iter().any(|subject| matches(hook.matcher.as_deref(), subject))
                && hook.condition.as_deref().is_none_or(moment.fits)
                && !found.iter().any(|other| other.action == hook.action && other.env == hook.env);
            // Only one that fits is used up.
            let is_first = || {
                let what = || format!("{}\n{}\n{:?}", hook.event, hook.action.name(), hook.env);
                !hook.once || lock(&self.done_once).insert(what())
            };
            if fits && is_first() {
                found.push(hook.clone());
            }
        }
        found
    }

    fn time_for(&self, hook: &Hook) -> Duration {
        hook.timeout.unwrap_or(match hook.event.as_str() {
            "UserPromptSubmit"
            | "UserPromptExpansion"
            | "Interrupt"
            | "PreModelSwitch"
            | "PostModelSwitch" => SHORT_TIME,
            _ => NORMAL_TIME,
        })
    }
}

/// What a hook can call this tool, first the name it is told: the one of Claude Code.
pub(crate) fn names_of(tool: &dyn Tool) -> Vec<String> {
    let called = tool.spec().name.clone();
    let Some(name) = tool.of_server() else { return vec![called] };
    let mut names = name.all();
    names.push(called);
    names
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

/// The names scripts for Claude Code know.
fn mode_name(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Default => "default",
        PermissionMode::AcceptEdits => "acceptEdits",
        PermissionMode::Plan => "plan",
        PermissionMode::Auto => "auto",
        PermissionMode::DontAsk => "dontAsk",
        PermissionMode::Bypass => "bypassPermissions",
    }
}

impl AgentHost {
    /// Runs the hooks for a moment side by side and puts together what they said. Hooks in
    /// the background are started and not waited for.
    pub async fn hooks(self: &Arc<Self>, moment: Moment<'_>, cancel: &CancellationToken) -> Said {
        self.run_hooks(self.shared.hooks.matching(&moment, self.id.as_deref()), moment, cancel).await
    }

    /// Runs those of `late` that are for this moment.
    pub async fn late_hooks(self: &Arc<Self>, late: &[Hook], moment: Moment<'_>) -> Said {
        let hooks = self.shared.hooks.fitting(late, &moment);
        self.run_hooks(hooks, moment, &CancellationToken::new()).await
    }

    async fn run_hooks(
        self: &Arc<Self>,
        hooks: Vec<Hook>,
        moment: Moment<'_>,
        cancel: &CancellationToken,
    ) -> Said {
        let set = Arc::clone(&self.shared.hooks);
        if hooks.is_empty() {
            return Said::default();
        }
        let mut input = self.hook_input(&moment);
        // A guard may look for keys in what a call would write, so ours are left in as long as no other
        // value has to stay out.
        if self.shared.masker.knows_of_commands() {
            input = masked(input, &self.shared.masker);
        }
        let input = Arc::new(input.to_string());
        let mut running = JoinSet::new();
        for (place, hook) in hooks.into_iter().enumerate() {
            let (host, input) = (Arc::clone(self), Arc::clone(&input));
            if hook.in_background || hook.wakes {
                set.beside(async move { host.run_in_background(hook, &input).await });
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
        said.faults.drain(..).for_each(|fault| self.tell_fault(fault));
        self.limit_context(&mut said);
        said
    }

    /// Once for each hook, not at each call.
    fn tell_fault(&self, Fault { event, name, text }: Fault) {
        let guards = GUARDS.contains(&event.as_str());
        if !lock(&self.shared.hooks.faulty).insert((event, name.clone())) {
            return;
        }
        if !guards {
            return self.note_on_set_up(text);
        }
        // Exit codes and what a shell says are for whoever mends it.
        let is_kept = self.shared.parts.surroundings.keeps_note(&text);
        let short = format!("Hook `{name}` failed and isn't blocking calls · /doctor");
        // In the main conversation, whichever agent's call went through.
        self.shared.outbox.emit(None, EventBody::Notice { text: if is_kept { short } else { text } });
    }

    /// About what the person set up themselves. It can wait until they ask, if somebody keeps it.
    pub fn note_on_set_up(&self, text: String) {
        if !self.shared.parts.surroundings.keeps_note(&text) {
            self.emit(EventBody::Notice { text });
        }
    }

    /// Takes over hooks of changed settings.
    pub async fn hear_of_hooks(&self) {
        let around = Arc::clone(&self.shared.parts.surroundings);
        let Ok(Some(now)) = spawn_blocking(move || around.hooks()).await else { return };
        self.shared.hooks.replace(now.list);
        lock(&self.shared.hooks.late).extend(now.late);
        for text in now.notes {
            self.shared.outbox.emit(None, EventBody::Notice { text });
        }
    }

    /// For moments nobody waits for, such as a notification.
    pub fn hooks_aside(self: &Arc<Self>, event: &'static str, subjects: Vec<String>, fields: Value) {
        if self.shared.hooks.has(event) {
            let host = Arc::clone(self);
            self.shared.hooks.beside(async move {
                let moment = Moment { event, subjects, fields, fits: &|_| true };
                host.hooks(moment, &CancellationToken::new()).await;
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
        let HookSet { aside, over, .. } = &*self.shared.hooks;
        aside.close();
        if tokio::time::timeout(END_TIME, aside.wait()).await.is_err() {
            over.cancel();
            aside.wait().await;
        }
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
        said.faults.into_iter().for_each(|fault| self.tell_fault(fault));
        for text in said.context.into_iter().chain(said.messages) {
            self.deliver(Input::Aside(format!("A hook in the background says: {text}")));
        }
    }

    async fn run_hook(self: &Arc<Self>, hook: &Hook, input: &str) -> Said {
        let set = &self.shared.hooks;
        let name = self.shared.masker.mask(&hook.action.name()).into_owned();
        let status = hook.status.clone();
        self.emit(EventBody::HookStarted { event: hook.event.clone(), name: name.clone(), status });
        let began = Instant::now();
        let time = set.time_for(hook);
        let done = match &hook.action {
            HookAction::Command(command) => {
                let (cwd, env) = (&self.place.cwd, self.hook_env(hook));
                let (done, exports) = run::command(&**command, cwd, env, input, time, set.scratch()).await;
                if hook.is_own && !exports.is_empty() {
                    self.shared.parts.permissions.exported(&exports);
                }
                let mut exported = lock(&set.exported);
                if hook.is_own { &mut exported.own } else { &mut exported.inside }.extend(exports);
                done
            }
            HookAction::Http { url, headers } => match &set.setup.net {
                Some(net) => run::http(net, url, headers, input, time).await,
                None => run::Done::failed("Hooks don't have network access here"),
            },
        };
        let exit_code = done.exit_code;
        let mut said = read(done, hook);
        if !hook.may_allow && said.permission == Some(Permission::Allow) {
            said.permission = None;
            // Once is enough. No event is called that.
            if lock(&set.done_once).insert(format!("its yes\n{name}")) {
                said.messages.push(format!(
                    "Ignored approval from hook `{name}`. Only your company's rules can grant permission."
                ));
            }
        }
        said.mask(&self.shared.masker);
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
        env.extend(hook.env.iter().cloned());
        env
    }

    fn hook_input(&self, moment: &Moment<'_>) -> Value {
        let set = &self.shared.hooks;
        let using = lock(&self.wanted).clone();
        let effort = self.shared.parts.catalog.effort(&using.model, using.effort);
        let mut input = Map::new();
        input.insert("session_id".into(), json!(set.session_id));
        input.insert("transcript_path".into(), json!(set.setup.transcript));
        input.insert("cwd".into(), json!(self.place.cwd));
        input.insert("hook_event_name".into(), json!(moment.event));
        input.insert("permission_mode".into(), json!(mode_name(self.mode())));
        input.insert("model".into(), json!(using.model));
        if let Some(effort) = effort {
            input.insert("effort".into(), json!(effort));
        }
        if let Some(id) = &self.id {
            input.insert("agent_id".into(), json!(id));
        }
        if let Value::Object(fields) = &moment.fields {
            input.extend(fields.clone());
        }
        Value::Object(input)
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
