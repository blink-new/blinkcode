//! The crew of a swarm: agents of this session in copies of the project, commands through the
//! session's rules, and steps into its file. What to do and when is decided in
//! [`blinkcode_swarm::run`], and never here.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use blinkcode_api::{CommandRequest, FileChange};
use blinkcode_protocol::{
    Access, ErrorKind, Event, EventBody, Part, PermissionMode, Swarm, SwarmOrder, SwarmStep,
    swarm::{SwarmPhase, TaskProgress, TaskState},
};
use blinkcode_swarm::{
    Crew, Delivered, Done, Hire, Kept, Place as Copy, Price, Ran, Role, Settings, Words, Working, in_shell,
    run_to_end, summary,
};
use serde_json::json;
use tokio::{sync::mpsc, task::JoinHandle};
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
/// Parts the main agent hears of by name.
const MOST_NAMED: usize = 20;
/// Whoever reads gets these, and whoever writes the others as well.
const READING: [&str; 6] = ["Read", "Glob", "Grep", "Bash", "BashOutput", "KillShell"];
const WRITING: [&str; 3] = ["Write", "Edit", "apply_patch"];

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
    run: Option<(mpsc::UnboundedSender<SwarmOrder>, JoinHandle<()>)>,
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
            // One without a price couldn't be held to a limit.
            let catalog = &host.shared.parts.catalog;
            let worker = setup.worker.and_then(|worker| catalog.find(&worker).ok());
            let worker = worker.filter(|worker| catalog.info(worker).price.is_some());
            let worker = worker.unwrap_or_else(|| lead.clone());
            let cwd = host.shared.cwd.clone();
            let settings = Settings::new(setup.homes, self.session_id.clone(), cwd, lead, worker);
            let team = Team {
                host: Arc::clone(host),
                session_id: self.session_id.clone(),
                purse: Mutex::default(),
                state: Arc::clone(&self.state),
            };
            let earlier = lock(&self.state).clone();
            let (orders, received) = mpsc::unbounded_channel();
            let run = tokio::spawn(blinkcode_swarm::run(Arc::new(team), settings, earlier, received));
            self.run = Some((orders, run));
        }
        self.run.as_ref().map(|(orders, _)| orders)
    }

    pub fn order(&mut self, host: &Arc<AgentHost>, mut order: SwarmOrder) {
        let starts = matches!(order, SwarmOrder::Start { .. } | SwarmOrder::GoOn { .. });
        if starts && host.mode() == PermissionMode::Plan {
            let why = "In plan mode nobody changes a file, not even in a copy. Choose another mode first.";
            return refuse(host, why.into());
        }
        if let SwarmOrder::Plan { options, .. } = &mut order {
            // The model the person uses now, which may have changed since the last swarm.
            options.lead.get_or_insert_with(|| lock(&host.wanted).model.clone());
        }
        match self.open(host) {
            Some(orders) => drop(orders.send(order)),
            None => refuse(host, "This session can't have a swarm.".into()),
        }
    }

    /// Takes no more orders and brings the last one to its end, such as deleting the copies. The
    /// workers end with it, and their work stays in their copies.
    pub async fn close(&mut self, patience: Duration) {
        if let Some((orders, mut run)) = self.run.take() {
            drop(orders);
            if tokio::time::timeout(patience, &mut run).await.is_err() {
                run.abort();
            }
        }
    }

    /// What the main agent has to know when the person speaks to it: it doesn't run the swarm,
    /// and is asked about it all the same.
    pub fn about(&self) -> Option<String> {
        let state = lock(&self.state);
        let state = state.as_ref().filter(|state| state.is_open() && !state.progress.is_empty())?;
        let phase = match state.phase {
            SwarmPhase::Finished => {
                format!(
                    "It is done, and its result waits. {}",
                    for_the_person("take it", "--apply", &self.session_id)
                )
            }
            SwarmPhase::Paused => {
                format!("It is paused. {}", for_the_person("let it go on", "--go-on", &self.session_id))
            }
            _ => "It is running by itself. You neither start, stop nor do its parts.".into(),
        };
        let mut text = format!("The state of the person's swarm now: {}. {phase}", summary(state));
        // This stays in the conversation, so it holds what a question is likely to be about.
        let is_open = |now: &TaskProgress| !matches!(now.state, TaskState::Landed | TaskState::Waiting);
        let mut rows: Vec<_> = state.tasks().collect();
        rows.sort_by_key(|(_, now)| !is_open(now));
        for (task, now) in rows.iter().take(MOST_NAMED) {
            text.push_str(&format!("\n- {}: {}", task.name, format!("{:?}", now.state).to_lowercase()));
        }
        if let Some(more) = rows.len().checked_sub(MOST_NAMED).filter(|more| *more > 0) {
            text.push_str(&format!("\n- and {more} more"));
        }
        Some(text)
    }
}

/// What the main agent can tell the person. No tool of its own does it, and two programs can't have one session.
fn for_the_person(what: &str, order: &str, session: &str) -> String {
    format!(
        "Only the person can {what}, from their shell and after they have left this session: {}",
        in_shell(order, session)
    )
}

/// Tells the person, or their script, that an order isn't followed.
fn refuse(host: &AgentHost, why: String) {
    host.emit(EventBody::Error { kind: ErrorKind::BadRequest, message: why, url: None });
}

struct Team {
    host: Arc<AgentHost>,
    session_id: String,
    /// The limit of the swarm. Every call has to fit into the session's as well.
    purse: Mutex<Option<Arc<Meter>>>,
    state: Arc<Mutex<Option<Swarm>>>,
}

impl Team {
    fn verdict(&self, command: &str, cwd: &Path, rules: &dyn Permissions) -> Verdict {
        let access = Access::Execute { command: command.into(), cwd: cwd.into(), unconfined_reason: None };
        let input = json!({"command": command});
        let mode = self.host.mode();
        rules.check(&PermissionCheck {
            tool: "Bash",
            input: &input,
            access: &access,
            mode,
            cwd,
            agent_id: None,
        })
    }

    fn kind(&self, order: &mut Hire) -> AgentDefinition {
        let role = order.role;
        let mut tools: Vec<String> = READING.map(str::to_owned).into();
        if role == Role::Worker {
            tools.extend(WRITING.map(str::to_owned));
        }
        tools.append(&mut order.more);
        let name = match role {
            Role::Lead => "lead",
            Role::Worker => "worker",
            Role::Reader => "reader",
            Role::Reviewer => "reviewer",
        };
        // Never more than the person wants.
        let chosen = lock(&self.host.wanted).effort;
        // A model without this level would only say that it changes nothing, once for each worker.
        let catalog = &self.host.shared.parts.catalog;
        let effort = order.effort.filter(|most| catalog.effort(&order.model, Some(*most)) == Some(*most));
        let effort = effort.map(|most| chosen.map_or(most, |chosen| chosen.min(most)));
        AgentDefinition {
            name: name.into(),
            tools: Some(tools),
            effort,
            permission_mode: (role != Role::Worker).then_some(PermissionMode::Plan),
            max_turns: Some(order.steps),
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
            Done {
                outcome: done.outcome,
                words: done.words,
                error: done.error,
                needs_person: matches!(done.kind, Some(ErrorKind::Payment | ErrorKind::SignIn)),
                by_person: done.by_person,
            }
        })
    }
}

#[async_trait::async_trait]
impl Crew for Team {
    fn hire(&self, mut order: Hire) -> Result<(String, Working), String> {
        let kind = self.kind(&mut order);
        let purse = lock(&self.purse).clone();
        // The lead reads the person's own folder; everybody else has a copy.
        let place = match order.place {
            None => Place { purse, ..self.host.place.clone() },
            Some(copy) => self.host.place_in(copy, purse),
        };
        // Folder and task are in the words, at their end, so that the beginning is the same.
        let opening =
            (order.role != Role::Lead).then(|| self.host.shared.instructions.clone().unwrap_or_default());
        let (id, work) = self.host.start_order(Order {
            kind,
            prompt: order.words,
            shows: order.shows,
            last_word: order.last_word,
            // The next one works where this one did, and a server would hold up everybody.
            takes_along: true,
            title: order.title,
            model: Some(order.model),
            place: Some(place),
            opening,
            tools: order.tools,
            heard: order.heard,
            skill: None,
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
        if self.host.mode() == PermissionMode::Plan {
            // The sandbox would let it write nowhere, and its failure would say nothing.
            return Err("the session is in plan mode now".into());
        }
        // The person said yes to this very command with the plan, so a question is answered.
        let confinement = match self.verdict(command, &place.cwd, &self.host.rules_in(place.clone())) {
            Verdict::Deny { reason } => return Err(reason),
            Verdict::Allow { confinement, .. } | Verdict::Ask { confinement, .. } => confinement,
        };
        self.host.guard_command(command, &place.cwd, stop).await?;
        let shared = &self.host.shared;
        let request = CommandRequest {
            command: command.into(),
            cwd: place.cwd.clone(),
            env: Vec::new(),
            confinement,
            terminal: None,
        };
        run_to_end(&*shared.parts.commands, request, LONGEST_CHECK, stop).await
    }

    fn forbids(&self, command: &str) -> Option<String> {
        match self.verdict(command, &self.host.shared.cwd, &*self.host.shared.parts.permissions) {
            Verdict::Deny { reason } => Some(reason),
            Verdict::Allow { .. } | Verdict::Ask { .. } => None,
        }
    }

    fn record(&self, step: SwarmStep) -> Event {
        let step = self.masked(step);
        let body = EventBody::Swarm(step.clone());
        let (event, state) = {
            // Held while the step is saved and shown: who asks right after it hears of it, too.
            let mut state = lock(&self.state);
            let seq = self.host.record(body.clone());
            let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
            let event = Event { seq, at, agent_id: None, body };
            Swarm::follow(&mut state, &event);
            if let Some(state) = &mut *state {
                state.usd = self.spent().max(state.usd);
            }
            (event, state.clone())
        };
        // Nobody is woken for this. It goes with the person's next message.
        match (&step, state) {
            (SwarmStep::Finished { .. }, Some(state)) => {
                let open = match state.unrepaired() {
                    [] => String::new(),
                    open => format!(" This is still wrong, and no agent could repair it:\n- {}\n", open.join("\n- ")),
                };
                self.host.deliver(Input::Aside(format!(
                    "The person's swarm is done: {}.{open} Its result is not in the project yet. {}",
                    summary(&state),
                    for_the_person("take it", "--apply", &self.session_id)
                )));
            }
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

    fn refuse(&self, why: String) {
        refuse(&self.host, why);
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

    fn refusals(&self) -> u64 {
        lock(&self.purse).as_ref().map_or(0, |purse| purse.refusals())
    }

    fn is_at_limit(&self) -> bool {
        lock(&self.purse).as_ref().is_some_and(|purse| purse.is_at_limit())
    }

    async fn may_deliver(&self, files: &[Delivered]) -> Result<(), Kept> {
        self.host.may_deliver(files).await
    }

    async fn deliver(&self, files: Vec<Delivered>) -> Result<(), String> {
        let shared = Arc::clone(&self.host.shared);
        let written = tokio::task::spawn_blocking(move || {
            let journal = shared.parts.files.for_agent(None);
            let mut changes = Vec::new();
            for file in &files {
                if file.path.exists() {
                    // What it knows of a file is what it lets us replace.
                    let real = blinkcode_swarm::real(&file.path)?;
                    let open = std::fs::File::open(&real).map_err(|error| error.to_string())?;
                    journal.read(&real, &open).map_err(|error| error.to_string())?;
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
