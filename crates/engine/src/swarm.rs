//! The crew of a swarm: agents of this session in copies of the project, commands through the
//! session's rules, and steps into its file. What to do and when is decided in
//! [`blinkcode_swarm::run`], and never here.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use blinkcode_api::{CommandRequest, Confinement, FileChange};
use blinkcode_protocol::{
    Access, Event, EventBody, Part, PermissionMode, RuleScope, Swarm, SwarmOrder, SwarmStep,
    swarm::SwarmPhase,
};
use blinkcode_swarm::{
    CopyFiles, Crew, Delivered, Done, Hire, Place as Copy, Price, Ran, Role, Settings, Words, Working,
    run_to_end, summary,
};
use serde_json::json;
use tokio::{sync::mpsc, task::AbortHandle};
use tokio_util::sync::CancellationToken;

use crate::{
    AgentDefinition, Limits, PermissionCheck, Permissions, Spent, Verdict,
    crew::Order,
    host::{AgentHost, Input},
    lock,
    meter::Meter,
    place::Place,
};

/// A check that takes longer hangs.
const LONGEST_CHECK: Duration = Duration::from_secs(15 * 60);
/// Model calls of one worker for one try.
const STEPS: u32 = 100;
/// Whoever reads gets these, and whoever writes the others as well.
const READING: [&str; 6] = ["Read", "Glob", "Grep", "Bash", "BashOutput", "KillShell"];
const WRITING: [&str; 3] = ["Write", "Edit", "apply_patch"];
/// Files that run something or decide what may run. A plan is no yes to changing them.
const PROTECTED: [&str; 6] = [".git", ".blinkcode", ".claude", ".agents", ".vscode", ".mcp.json"];

/// What a session needs to know before it can have a swarm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwarmSetup {
    /// The folder that copies of the project are made in. Outside of any project, and not in our
    /// data folder, which the sandbox hides from commands.
    pub homes: PathBuf,
    /// The model of the workers. The lead's when it is absent or can't be used.
    pub worker: Option<String>,
}

/// Where orders for a swarm arrive. The run begins with the first one.
pub(crate) struct SwarmDesk {
    setup: Option<SwarmSetup>,
    session_id: String,
    /// The swarm as its steps tell it, also from before the session was resumed.
    state: Arc<Mutex<Option<Swarm>>>,
    run: Option<(mpsc::UnboundedSender<SwarmOrder>, AbortHandle)>,
}

impl Drop for SwarmDesk {
    fn drop(&mut self) {
        // It holds the session, which would never be freed otherwise.
        if let Some((_, run)) = &self.run {
            run.abort();
        }
    }
}

impl SwarmDesk {
    pub fn new(setup: Option<SwarmSetup>, session_id: String, earlier: Option<Swarm>) -> Self {
        Self { setup, session_id, state: Arc::new(Mutex::new(earlier)), run: None }
    }

    /// Whether a swarm of an earlier start waits, so that the person has to hear of it.
    pub fn is_open(&self) -> bool {
        lock(&self.state).as_ref().is_some_and(Swarm::is_open)
    }

    /// Begins the run, if it hasn't begun.
    pub fn open(&mut self, host: &Arc<AgentHost>) -> Option<&mpsc::UnboundedSender<SwarmOrder>> {
        if self.run.is_none() {
            let setup = self.setup.clone()?;
            let lead = lock(&host.wanted).model.clone();
            let worker = setup.worker.and_then(|worker| host.shared.parts.catalog.find(&worker).ok());
            let worker = worker.unwrap_or_else(|| lead.clone());
            let cwd = host.shared.cwd.clone();
            let settings = Settings::new(setup.homes, self.session_id.clone(), cwd, lead, worker);
            let team =
                Team { host: Arc::clone(host), purse: Mutex::default(), state: Arc::clone(&self.state) };
            let earlier = lock(&self.state).clone();
            let (orders, received) = mpsc::unbounded_channel();
            let run = tokio::spawn(blinkcode_swarm::run(Arc::new(team), settings, earlier, received));
            self.run = Some((orders, run.abort_handle()));
        }
        self.run.as_ref().map(|(orders, _)| orders)
    }

    pub fn order(&mut self, host: &Arc<AgentHost>, mut order: SwarmOrder) {
        let say = |text: &str| host.emit(EventBody::Notice { text: text.into() });
        let starts = matches!(order, SwarmOrder::Start { .. } | SwarmOrder::GoOn { .. });
        if starts && host.mode() == PermissionMode::Plan {
            return say("In plan mode nobody changes a file, not even in a copy. Choose another mode first.");
        }
        if let SwarmOrder::Plan { options, .. } = &mut order {
            // The model the person uses now, which may have changed since the last swarm.
            options.lead.get_or_insert_with(|| lock(&host.wanted).model.clone());
        }
        match self.open(host) {
            Some(orders) => drop(orders.send(order)),
            None => say("This session can't have a swarm."),
        }
    }

    /// What the main agent has to know when the person speaks to it: it doesn't run the swarm,
    /// and is asked about it all the same.
    pub fn about(&self) -> Option<String> {
        let state = lock(&self.state);
        let state = state.as_ref().filter(|state| state.is_open() && !state.progress.is_empty())?;
        let phase = match state.phase {
            SwarmPhase::Finished => {
                "It is done, and its result waits: /swarm apply puts it into the project."
            }
            SwarmPhase::Paused => "It is paused. /swarm go on lets it go on.",
            _ => "It is running by itself. You neither start, stop nor do its parts.",
        };
        let mut text = format!("The state of the person's swarm now: {}. {phase}", summary(state));
        for (task, now) in state.tasks() {
            text.push_str(&format!("\n- {}: {}", task.name, format!("{:?}", now.state).to_lowercase()));
        }
        Some(text)
    }
}

struct Team {
    host: Arc<AgentHost>,
    /// The limit of the swarm. Every call has to fit into the session's as well.
    purse: Mutex<Option<Arc<Meter>>>,
    state: Arc<Mutex<Option<Swarm>>>,
}

impl Team {
    fn verdict(&self, command: &str, cwd: &Path) -> Verdict {
        let shared = &self.host.shared;
        let access = Access::Execute { command: command.into(), cwd: cwd.into(), unconfined_reason: None };
        let input = json!({"command": command});
        shared.parts.permissions.check(&PermissionCheck {
            tool: "Bash",
            input: &input,
            access: &access,
            mode: self.host.mode(),
            cwd,
        })
    }

    fn kind(role: Role, more: Vec<String>) -> AgentDefinition {
        let mut tools: Vec<String> = READING.map(str::to_owned).into();
        if role == Role::Worker {
            tools.extend(WRITING.map(str::to_owned));
        }
        tools.extend(more);
        let name = match role {
            Role::Lead => "lead",
            Role::Worker => "worker",
            Role::Reader => "reader",
            Role::Reviewer => "reviewer",
        };
        AgentDefinition {
            name: name.into(),
            tools: Some(tools),
            permission_mode: (role != Role::Worker).then_some(PermissionMode::Plan),
            max_turns: Some(STEPS),
            ..AgentDefinition::default()
        }
    }

    /// Nothing of a key gets into the session file through what a command printed.
    fn masked(&self, step: SwarmStep) -> SwarmStep {
        let Ok(text) = serde_json::to_string(&step) else { return step };
        match self.host.shared.masker.mask(&text) {
            std::borrow::Cow::Borrowed(_) => step,
            std::borrow::Cow::Owned(masked) => serde_json::from_str(&masked).unwrap_or(step),
        }
    }

    fn working(work: crate::crew::Working) -> Working {
        Box::pin(async move {
            let done = work.await;
            Done { outcome: done.outcome, words: done.words, error: done.error, by_person: done.by_person }
        })
    }
}

#[async_trait::async_trait]
impl Crew for Team {
    fn hire(&self, order: Hire) -> Result<(String, Working), String> {
        let shared = &self.host.shared;
        let purse = lock(&self.purse).clone();
        // The lead reads the person's own folder; everybody else has a copy.
        let place = match order.place {
            None => Place { purse, ..self.host.place.clone() },
            Some(copy) => Place {
                cwd: copy.cwd.clone(),
                files: Arc::new(CopyFiles::new(copy.clone())),
                permissions: Arc::new(InCopy {
                    copy,
                    ours: shared.hooks.scratch().to_owned(),
                    rules: Arc::clone(&shared.parts.permissions),
                }),
                purse,
            },
        };
        // Folder and task are in the words, at their end, so that the beginning is the same.
        let opening = (order.role != Role::Lead).then(|| shared.instructions.clone().unwrap_or_default());
        let (id, work) = self.host.start_order(Order {
            kind: Self::kind(order.role, order.more),
            prompt: order.words,
            title: order.title,
            model: Some(order.model),
            place: Some(place),
            opening,
            tools: order.tools,
            heard: order.heard,
            counted: false,
            stop: order.stop,
        })?;
        Ok((id, Self::working(work)))
    }

    fn go_on(&self, agent: &str, words: &str, stop: &CancellationToken) -> Result<Working, String> {
        self.host.go_on(agent, words, stop).map(Self::working)
    }

    fn tell(&self, agent: &str, words: Words) {
        let input = match words {
            Words::Note(text) => Input::Aside(text),
            Words::Person(text) => Input::Prompt(vec![Part::Text { text }]),
        };
        self.host.shared.crew.tell(agent, input);
    }

    async fn run(&self, command: &str, place: &Copy, stop: &CancellationToken) -> Result<Ran, String> {
        // The person said yes to this very command with the plan, so a question is answered.
        let confinement = match self.verdict(command, &place.cwd) {
            Verdict::Deny { reason } => return Err(reason),
            Verdict::Allow { confinement, .. } | Verdict::Ask { confinement, .. } => confinement,
        };
        let shared = &self.host.shared;
        let request = CommandRequest {
            command: command.into(),
            cwd: place.cwd.clone(),
            env: Vec::new(),
            confinement: held_to(confinement, &place.root, shared.hooks.scratch()),
            terminal: None,
        };
        run_to_end(&*shared.parts.commands, request, LONGEST_CHECK, stop).await
    }

    fn forbids(&self, command: &str) -> Option<String> {
        match self.verdict(command, &self.host.shared.cwd) {
            Verdict::Deny { reason } => Some(reason),
            Verdict::Allow { .. } | Verdict::Ask { .. } => None,
        }
    }

    fn record(&self, step: SwarmStep) -> Event {
        let step = self.masked(step);
        let body = EventBody::Swarm(step.clone());
        let seq = self.host.record(body.clone());
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
        let event = Event { seq, at, agent_id: None, body };
        let state = {
            let mut state = lock(&self.state);
            Swarm::follow(&mut state, &event);
            if let Some(state) = &mut *state {
                state.usd = self.spent().max(state.usd);
            }
            state.clone()
        };
        // Nobody is woken for this. It goes with the person's next message.
        match (&step, state) {
            (SwarmStep::Finished { .. }, Some(state)) => self.host.deliver(Input::Aside(format!(
                "The person's swarm is done: {}. Its result is not in the project yet. The person takes it with \
                 /swarm apply.",
                summary(&state)
            ))),
            (SwarmStep::Applied { files }, _) => self.host.deliver(Input::Aside(format!(
                "The result of the person's swarm is in the project now. These files changed: {}. Read one again \
                 before you edit it.",
                files.join(", ")
            ))),
            _ => {}
        }
        event
    }

    fn say(&self, text: String) {
        self.host.emit(EventBody::Notice { text });
    }

    fn model(&self, name: &str) -> Result<String, String> {
        self.host.shared.parts.catalog.find(name)
    }

    fn price(&self, model: &str) -> Option<Price> {
        let price = self.host.shared.parts.catalog.info(model).price?;
        Some(Price { input: price.input, cached_input: price.cached_input, output: price.output })
    }

    fn open_purse(&self, limit_usd: f64, spent_usd: f64) {
        let limits = Limits { usd: Some(limit_usd), ..Limits::default() };
        *lock(&self.purse) = Some(Meter::new(limits, Spent { usd: spent_usd, ..Spent::default() }));
    }

    fn raise_limit(&self, limit_usd: f64) {
        if let Some(purse) = &*lock(&self.purse) {
            purse.set_usd(Some(limit_usd));
        }
    }

    fn spent(&self) -> f64 {
        lock(&self.purse).as_ref().map_or(0.0, |purse| purse.spent().usd)
    }

    async fn deliver(&self, files: Vec<Delivered>) -> Result<(), String> {
        let shared = Arc::clone(&self.host.shared);
        let written = tokio::task::spawn_blocking(move || {
            let journal = shared.parts.files.for_agent(None);
            let mut changes = Vec::new();
            for file in &files {
                if file.path.exists() {
                    // What it knows of a file is what it lets us replace.
                    journal.read(&file.path).map_err(|error| error.to_string())?;
                }
                changes.push(FileChange { path: file.path.clone(), content: file.content.clone() });
            }
            journal.apply("swarm-apply", changes).map_err(|error| error.to_string())?;
            shared.evidence.changed();
            files.iter().filter(|file| file.is_program && file.content.is_some()).for_each(make_program);
            Ok(())
        });
        written.await.unwrap_or_else(|_| Err("The files could not be written.".into()))
    }
}

/// The right to run a file. Without it the file is still there, so a failure is no reason to stop.
fn make_program(file: &Delivered) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(about) = std::fs::metadata(&file.path) {
            let mode = about.permissions().mode();
            let runs = std::fs::Permissions::from_mode(mode | (mode & 0o444) >> 2);
            std::fs::set_permissions(&file.path, runs).ok();
        }
    }
    #[cfg(not(unix))]
    let _ = file;
}

/// The rules in a copy. The engine has asked the session's own rules before, and their no is
/// final, so this can only say yes where they would have asked.
struct InCopy {
    copy: Copy,
    /// Where the whole output of a command goes.
    ours: PathBuf,
    rules: Arc<dyn Permissions>,
}

impl Permissions for InCopy {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        let allow = |by: &str| Verdict::Allow { by: by.into(), confinement: Confinement::None };
        match request.access {
            Access::Write { paths } => {
                if let Some(reason) = paths.iter().find_map(|path| self.copy.refuses(path)) {
                    return Verdict::Deny { reason };
                }
                if paths.iter().any(|path| is_protected(path)) || request.mode == PermissionMode::Plan {
                    return self.rules.check(request);
                }
                allow("your yes to the plan")
            }
            Access::Read { paths } if paths.iter().all(|path| self.is_inside(path)) => {
                allow("reads in its copy")
            }
            _ => match self.rules.check(request) {
                Verdict::Allow { by, confinement } => {
                    Verdict::Allow { by, confinement: self.held(confinement) }
                }
                Verdict::Ask { reason, suggested_rule, destructive, confinement } => {
                    Verdict::Ask { reason, suggested_rule, destructive, confinement: self.held(confinement) }
                }
                deny @ Verdict::Deny { .. } => deny,
            },
        }
    }

    fn rule_fits(&self, rule: &str, request: &PermissionCheck<'_>) -> bool {
        self.rules.rule_fits(rule, request)
    }

    fn remember(&self, rule: &str, scope: RuleScope) -> Result<(), String> {
        self.rules.remember(rule, scope)
    }
}

impl InCopy {
    fn held(&self, confinement: Confinement) -> Confinement {
        held_to(confinement, &self.copy.root, &self.ours)
    }

    fn is_inside(&self, path: &Path) -> bool {
        let real = |path: &Path| std::fs::canonicalize(path).ok();
        let full = if path.is_absolute() { path.to_owned() } else { self.copy.cwd.join(path) };
        matches!((real(&full), real(&self.copy.root)), (Some(path), Some(root)) if path.starts_with(&root))
    }
}

fn is_protected(path: &Path) -> bool {
    path.components().any(|part| PROTECTED.iter().any(|name| part.as_os_str().eq_ignore_ascii_case(name)))
}

/// What a command of a worker may write: its copy, and what every command needs for itself. No
/// folder of the person is among it, not even one they opened for the session.
fn held_to(confinement: Confinement, copy: &Path, ours: &Path) -> Confinement {
    match confinement {
        Confinement::None => Confinement::None,
        Confinement::Sandbox { writable, unreadable, network } => {
            // Every path begins with an empty one.
            let has_ours = !ours.as_os_str().is_empty();
            let kept = writable.into_iter().filter(|path| has_ours && path.starts_with(ours));
            Confinement::Sandbox {
                writable: [copy.to_owned()].into_iter().chain(kept).collect(),
                unreadable,
                network,
            }
        }
    }
}
