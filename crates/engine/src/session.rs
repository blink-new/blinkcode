//! A running session: commands in, events out.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, Confinement, RunningCommand};
use blinkcode_models::estimate_request;
use blinkcode_protocol::{
    Command, Effort, Event, EventBody, Goal, GoalEnd, Masker, Message, ModelRequest, Part, PermissionMode,
    Role, Schedule, Swarm, Todo, ToolCall, ToolResult, TurnOutcome, report::UsageReport,
};
use tokio::{
    sync::{Notify, RwLock, mpsc, oneshot},
    task::{JoinHandle, JoinSet, spawn_blocking},
};
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::{
    AgentDefinition, Compaction, CrewLimits, Hook, Hooks, Limits, Parts, RetryPolicy, ReviewOptions,
    RewindWish, Spent, WentBack,
    agent::{Agent, from_program},
    asides::RunLimits,
    compaction::ask_beside,
    crew::{Crew, TASK, ended_with_the_program},
    goal::{self, After, Pursuit},
    hand_over::HandedOver,
    hooks::{Exports, HookSet},
    host::{AgentHost, Asking, By, Input, Shared, Wanted},
    lock,
    meter::Meter,
    outbox::Outbox,
    receipt::Evidence,
    schedule::{Change, Due, INTERRUPTED, Schedules},
    swarm::{SwarmDesk, SwarmSetup},
    toolbox::Toolbox,
};

/// Commands a front end can send ahead before it has to wait.
const COMMAND_QUEUE: usize = 64;
/// Counting changes and writing the receipt takes less, unless something is wrong with the disk.
const ENDING: Duration = Duration::from_secs(3);
/// How long a session may take to end its running tools.
const SHUTDOWN: Duration = Duration::from_secs(5);

pub struct SessionOptions {
    pub session_id: String,
    /// One random value for the conversation, also after a resume. It keeps a provider's
    /// cache warm.
    pub conversation: Option<String>,
    pub cwd: PathBuf,
    pub model: String,
    /// Whose model it is, when it isn't one of the Blink gateway. Only for the session file.
    pub provider: Option<String>,
    /// Thinks in plan mode, in place of `model`. Agents and their limits still go by `model`.
    pub plan_model: Option<String>,
    /// `None` leaves the choice to the model's own default.
    pub effort: Option<Effort>,
    pub permission_mode: PermissionMode,
    /// The mode it has from its first moment, when a person comes back to a session, or goes on from another one, that
    /// had another one. They can still go to `permission_mode`.
    pub goes_on_in: Option<PermissionMode>,
    /// The mode was chosen before everything was known. When this gives a sentence for the
    /// person, the session goes back to asking first, unless they have changed the mode by then.
    pub second_look: Option<Pin<Box<dyn Future<Output = Option<String>> + Send>>>,
    /// The same for the whole session, so that providers can cache it.
    pub system_prompt: String,
    /// What is only true now, such as the date and the state of the repository. It goes in
    /// front of the first prompt.
    pub opening: Option<String>,
    /// More for it that takes time to find out, such as the state of the repository. The
    /// session starts without it, and the first turn waits.
    pub opening_rest: Option<Pin<Box<dyn Future<Output = Option<String>> + Send>>>,
    pub limits: Limits,
    /// How long the whole run may take. Whoever starts the session ends it then; here the model
    /// only hears of it in time.
    pub max_time: Option<Duration>,
    pub compaction: Compaction,
    /// Whether a person can answer questions. Without one, what needs a question is refused.
    pub attended: bool,
    pub retry: RetryPolicy,
    /// Takes keys out of everything that is shown, saved or sent.
    pub masker: Masker,
    /// The program's version, for the session file.
    pub version: String,
    /// Go on with an earlier session instead of starting one.
    pub resume: Option<Resume>,
    /// What another process hands over with it, which had it until now.
    pub handed: Option<HandedOver>,
    /// Nothing runs before [`Session::begin`], also not what goes on by itself.
    pub waits_for_word: bool,
    pub hooks: Hooks,
    pub agents: Agents,
    /// Without it the session can't have a swarm.
    pub swarm: Option<SwarmSetup>,
    /// Let an agent that hasn't seen the work check every change once. `None` is no.
    pub review: Option<ReviewOptions>,
    /// The model for reviews the person asks for. Absent, it is the one of the session.
    pub reviewer: Option<String>,
}

impl SessionOptions {
    /// Without limits, hooks and agents of the person, and with nobody there to answer.
    pub fn new(session_id: String, cwd: PathBuf, model: String) -> Self {
        Self {
            conversation: Some(session_id.clone()),
            session_id,
            cwd,
            model,
            provider: None,
            plan_model: None,
            effort: None,
            permission_mode: PermissionMode::Default,
            goes_on_in: None,
            second_look: None,
            system_prompt: String::new(),
            opening: None,
            opening_rest: None,
            limits: Limits::default(),
            max_time: None,
            compaction: Compaction::default(),
            attended: false,
            retry: RetryPolicy::default(),
            masker: Masker::new([]),
            version: String::new(),
            resume: None,
            handed: None,
            waits_for_word: false,
            hooks: Hooks::default(),
            agents: Agents::default(),
            swarm: None,
            review: None,
            reviewer: None,
        }
    }
}

/// Agents this session may start.
#[derive(Debug, Clone, Default)]
pub struct Agents {
    /// Those of the person, their projects and plugins. The built-in kinds are added.
    pub definitions: Vec<AgentDefinition>,
    pub limits: CrewLimits,
    /// The model for agents that name none. Absent, it is the model of the one who starts them.
    pub model: Option<String>,
    /// Like `opening`, without the instruction files, for agents that leave them out.
    pub facts: Option<String>,
    /// Give each agent an address of its own at the provider, in place of a common one. Only to
    /// measure what the common one is worth.
    pub own_addresses: bool,
    /// The instruction files alone, for agents whose folder is not that of the session.
    pub instructions: Option<String>,
    /// What the person adds to the instructions of every agent, and not to those of the main one.
    pub append: Option<String>,
}

/// Where an earlier session stopped, as its file tells it.
#[derive(Debug, Clone, Default)]
pub struct Resume {
    /// The conversation, with a result for every call.
    pub messages: Vec<Message>,
    pub todos: Vec<Todo>,
    /// The last plan the person said yes to.
    pub plan: Option<String>,
    /// Where its shell was last.
    pub folder: Option<String>,
    /// The number of the last turn.
    pub turn: u64,
    /// Limits go on counting from here.
    pub spent: Spent,
    /// Who used what.
    pub usage: UsageReport,
    /// The mode its file ends with. When it goes on in another one, the file says so.
    pub mode: Option<PermissionMode>,
    /// How many agents it had started.
    pub agents: u64,
    /// The same agents one by one.
    pub crew: Vec<EarlierAgent>,
    /// Background commands that ran when the program ended, and nobody has heard of that yet.
    pub commands: Vec<EarlierCommand>,
    /// What the person ran before the first prompt, and what it printed. The model reads it with that prompt.
    pub own: Vec<(String, String)>,
    /// Its last swarm, which can go on.
    pub swarm: Option<Swarm>,
    /// It was held in another program, so its model has not read `opening`. It goes in front of
    /// the next prompt.
    pub needs_opening: bool,
    /// Another model, mode or folder than before, so the session file is told again.
    pub is_changed: bool,
    /// Another model answers than the one it had, and nobody chose that. So nothing starts by itself before the
    /// person has sent something or chosen a model.
    pub waits_for_person: bool,
    /// Calls of the last answer that waited for the person when the program ended. With somebody
    /// there they are asked about again.
    pub waiting: Option<WaitingCalls>,
    /// Prompts that were still to come by themselves.
    pub schedules: Vec<Schedule>,
    /// A goal that was not reached yet. It goes on when the person says so.
    pub goal: Option<Goal>,
}

/// Nothing of them happened yet. `results` has the other calls of the same answer.
#[derive(Debug, Clone, PartialEq)]
pub struct WaitingCalls {
    pub calls: Vec<ToolCall>,
    /// The ids of those that the person was asked about. Only the person says yes to them, whatever the mode is now:
    /// somebody may have ended the program because of that question.
    pub asked: Vec<String>,
    pub results: Vec<ToolResult>,
}

/// An agent of an earlier program, which can be gone on with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierAgent {
    pub id: String,
    pub name: String,
    /// The name of its definition. Without it nobody knows what the agent may do.
    pub kind: Option<String>,
    /// Where it worked, when that was a copy and not the project.
    pub folder: Option<PathBuf>,
    pub model: String,
    /// False for one that was at work when the program ended.
    pub is_done: bool,
}

/// A background command that the program before this one started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierCommand {
    pub id: String,
    pub title: String,
    /// It may still run, without anybody watching it. Any other ended with that program.
    pub goes_on: bool,
}

/// One conversation with its agents. Dropping it stops all of them.
pub struct Session {
    orders: mpsc::Sender<Order>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) host: Arc<AgentHost>,
    /// Calls from outside: those that change something wait for each other.
    pub(crate) turns: Arc<RwLock<()>>,
    /// See [`SessionOptions::waits_for_word`].
    word: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Session {
    /// Starts the session on the running Tokio runtime. Nothing is sent to a model before
    /// the first prompt.
    pub fn start(mut parts: Parts, options: SessionOptions) -> Self {
        let hooks = Arc::new(HookSet::new(options.hooks, options.session_id.clone()));
        let earlier = options.resume.as_ref().map_or(0, |resume| resume.agents);
        let left = options.resume.as_ref().map(|resume| resume.crew.clone()).unwrap_or_default();
        let crew = Crew::new(options.agents.definitions, options.agents.limits, earlier, left);
        let tools = Toolbox::new(parts.tools.clone());
        // The model learns these here, and the list of tools stays the same.
        let lists: Vec<String> = tools.has(TASK).then(|| crew.describe()).into_iter().collect();
        let for_agents = options.opening.clone();
        let all: Vec<String> = options.opening.into_iter().chain(lists.iter().cloned()).collect();
        let opening = (!all.is_empty()).then(|| all.join("\n\n"));
        parts.commands =
            Arc::new(WithExports { inner: parts.commands, exported: Arc::clone(&hooks.exported) });
        let allowed = |mode| match parts.permissions.may_use(mode) {
            Ok(()) => (mode, None),
            Err(reason) => (PermissionMode::Default, Some(reason)),
        };
        let (begins, refused) = allowed(options.permission_mode);
        let (mode, refused) = options.goes_on_in.map_or((begins, refused), allowed);
        let left = options.resume.as_ref().and_then(|resume| resume.mode);
        let mut resume = options.resume;
        let session_id = options.session_id.clone();
        let earlier_swarm = resume.as_mut().and_then(|resume| resume.swarm.take());
        let mut handed = options.handed;
        let spent = match &handed {
            Some(handed) => handed.spent,
            None => resume.as_ref().map_or_else(Spent::default, |resume| resume.spent),
        };
        let evidence = handed.as_mut().map(|handed| std::mem::take(&mut handed.evidence));
        let shared = Arc::new(Shared {
            outbox: Outbox::new(Arc::clone(&parts.log)),
            meter: Meter::new(options.limits, spent),
            limits: RunLimits { usd: options.limits.usd, time: options.max_time, began: Instant::now() },
            usage: Mutex::new(resume.as_ref().map(|resume| resume.usage.clone()).unwrap_or_default()),
            masker: options.masker,
            retry: options.retry,
            hooks,
            evidence: evidence.map(Evidence::from_state).unwrap_or_default(),
            plan: Mutex::default(),
            review: options.review,
            crew,
            opening: for_agents,
            switches: Arc::default(),
            facts: options.agents.facts,
            lists,
            own_addresses: options.agents.own_addresses,
            instructions: options.agents.instructions,
            for_agents: options.agents.append,
            conversation: options.conversation.clone(),
            compaction: options.compaction.clone(),
            agent_model: options.agents.model,
            reviewer: options.reviewer,
            refused: Mutex::default(),
            quiet_until: Mutex::default(),
            cwd: options.cwd.clone(),
            attended: options.attended,
            is_alone: AtomicBool::new(false),
            is_round: AtomicBool::new(false),
            heard_person: Mutex::default(),
            is_prepared: AtomicBool::new(false),
            is_handing_over: AtomicBool::new(false),
            mode: Mutex::new(mode),
            may_bypass: begins == PermissionMode::Bypass,
            retry_now: Notify::new(),
            open: Mutex::new(BTreeMap::new()),
            asking: Asking::default(),
            last_request: AtomicU64::new(0),
            parts,
        });
        if resume.as_ref().is_none_or(|resume| resume.is_changed) {
            shared.outbox.emit(
                None,
                EventBody::SessionStarted {
                    session_id: options.session_id,
                    cwd: options.cwd.display().to_string(),
                    model: options.model.clone(),
                    permission_mode: begins,
                    effort: options.effort,
                    provider: options.provider,
                    version: options.version,
                    forked_from: None,
                },
            );
        }
        if mode != begins || left.is_some_and(|left| left != mode) {
            shared.outbox.emit(None, EventBody::PermissionModeChanged { mode });
        }
        if let Some(reason) = refused {
            let text = format!("This session asks before each change. {reason}");
            shared.outbox.emit(None, EventBody::Notice { text });
        }
        let wanted = Wanted { model: options.model, effort: options.effort };
        let info = shared.parts.catalog.info(&wanted.model);
        let servers = shared.parts.servers.as_ref().map(|servers| servers.for_agent(&info, None));
        let host = AgentHost::make(Arc::clone(&shared), |host| {
            host.wanted = Mutex::new(wanted);
            host.plan_model = Mutex::new(options.plan_model);
            host.tools = tools.with_servers(servers);
        });
        let source = if resume.is_some() { "resume" } else { "startup" };
        let mut agent = Agent::new(Arc::clone(&host), options.system_prompt, opening, options.limits);
        agent.start_hooks = Some(Agent::session_start(&host, source));
        agent.began_by = source;
        agent.conversation = options.conversation;
        // A session that begins with a plan.
        agent.take_over_settings();
        agent.compaction = options.compaction;
        let waits_for_person = resume.as_ref().is_some_and(|resume| resume.waits_for_person);
        let earlier = resume.as_ref().map(|resume| resume.schedules.clone()).unwrap_or_default();
        let (schedules, changes) = match &mut handed {
            Some(handed) => (Schedules::taken_over(std::mem::take(&mut handed.schedules)), Vec::new()),
            None => Schedules::resume(earlier),
        };
        let goal = resume.as_ref().and_then(|resume| resume.goal.clone()).map(Pursuit::new);
        let mut swarm = SwarmDesk::new(options.swarm, session_id, earlier_swarm);
        if swarm.is_open() {
            swarm.open(&host);
        }
        if let Some(resume) = resume {
            *lock(&host.todos) = resume.todos;
            *lock(&host.shared.plan) = resume.plan;
            // A new shell begins in the folder of the session, wherever the old one was.
            let begins = host.shared.cwd.display().to_string();
            if let Some(was) = resume.folder.filter(|folder| *folder != begins) {
                host.deliver(Input::Aside(format!(
                    "The session goes on in {begins}. Before that it was in {was}. Look at a file here before you \
                     rely on what you saw there."
                )));
                host.emit(EventBody::FolderChanged { folder: begins });
            }
            host.tell_cut_off(&resume.crew);
            host.tell_own(&resume.own);
            if let Some(text) = ended_with_the_program(&resume.commands) {
                host.emit(EventBody::Notice { text });
            }
            agent.earlier = resume.commands;
            let mut messages = resume.messages;
            agent.waiting = resume.waiting.filter(|_| options.attended);
            if agent.waiting.is_some() {
                // It says that these calls never ran.
                messages.pop();
            }
            agent.resume(messages, resume.turn);
            agent.opening_due |= resume.needs_opening;
        }
        agent.opening_rest = options.opening_rest.filter(|_| agent.opening_due).map(tokio::spawn);
        if let Some(look) = options.second_look {
            let (shared, first) = (Arc::downgrade(&shared), mode);
            tokio::spawn(async move {
                if let Some(why) = look.await
                    && let Some(shared) = shared.upgrade()
                {
                    shared.fall_back(first, why);
                }
            });
        }
        let (orders, received) = mpsc::channel(COMMAND_QUEUE);
        let main = Arc::clone(&host);
        let desk = Desk {
            host,
            received,
            running: None,
            resting: Some(agent),
            idle: Vec::new(),
            held: false,
            waits_for_person,
            swarm,
            schedules,
            goal,
            goal_rests: true,
            counting: None,
            beside: JoinSet::new(),
            own: JoinSet::new(),
            handing_over: None,
        };
        desk.tell(Ok(changes));
        let word = Arc::new(Notify::new());
        if !options.waits_for_word {
            word.notify_one();
        }
        let task = tokio::spawn(desk.run(handed, Arc::clone(&word)));
        Self { orders, shared, host: main, turns: Arc::default(), word, task }
    }

    /// For a session that waits for this word.
    pub fn begin(&self) {
        self.word.notify_one();
    }

    /// False when the session has ended.
    pub async fn send(&self, command: Command) -> bool {
        self.orders.send(Order::Command(command)).await.is_ok()
    }

    /// The same for a command that came over a connection. `by` says which, and stands beside every
    /// answer it gives.
    pub async fn send_from(&self, command: Command, by: String) -> bool {
        self.orders.send(Order::From(command, by)).await.is_ok()
    }

    /// Stops before the next step, and gives what another process needs to go on from there beside
    /// the session file. The session ends with that. `None` when it broke before.
    pub async fn hand_over(&self) -> Option<HandedOver> {
        let (tell, told) = oneshot::channel();
        self.orders.send(Order::HandOver(tell)).await.ok()?;
        told.await.ok()
    }

    /// Ends without an answer to what it asks. Whoever goes on with it is asked again.
    pub async fn leave_open(&self) {
        self.orders.send(Order::LeaveOpen).await.ok();
    }

    /// The first request that this prompt would make, for the person to read before anything
    /// is sent. `None` while the session works, and when a hook at its start doesn't let it.
    pub async fn would_send(&self, prompt: Vec<Part>) -> Option<ModelRequest> {
        let (tell, told) = oneshot::channel();
        self.orders.send(Order::WouldSend(prompt, tell)).await.ok()?;
        told.await.ok().flatten()
    }

    /// Returns when no turn runs and nothing is left that would start one, or when the
    /// session has ended. Background commands may still be running.
    pub async fn idle(&self) {
        let (tell, told) = oneshot::channel();
        if self.orders.send(Order::TellWhenIdle(tell)).await.is_ok() {
            told.await.ok();
        }
    }

    /// Tells everybody something about the session that didn't happen in it.
    pub fn tell(&self, body: EventBody) {
        self.shared.outbox.emit(None, body);
    }

    /// The next event, or `None` after the session has ended. Can be dropped and called again
    /// without losing one.
    pub async fn next_event(&self) -> Option<Event> {
        self.shared.outbox.next().await
    }

    /// Takes the keys of this session out of text that didn't come through it, such as a saved output.
    pub fn masker(&self) -> Masker {
        self.shared.masker.clone()
    }

    /// The files that are different from how the session found them, as the person would write them.
    pub async fn changed_files(&self) -> Vec<String> {
        let files = Arc::clone(&self.shared.parts.files);
        tokio::task::spawn_blocking(move || files.changed_files()).await.unwrap_or_default()
    }

    /// The settings changed: these hooks count from now on.
    pub fn set_hooks(&self, hooks: Vec<Hook>) {
        self.shared.hooks.replace(hooks);
    }

    /// The next event, if one is waiting to be read.
    pub fn try_next_event(&self) -> Option<Event> {
        self.shared.outbox.take()
    }

    /// What the session has used, over all agents and helper calls.
    pub fn spent(&self) -> Spent {
        self.shared.meter.spent()
    }

    /// The limit in dollars gets smaller, and never larger.
    pub fn lower_limit(&self, usd: f64) {
        self.shared.meter.lower_usd(usd);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.outbox.reader_gone();
        self.shared.crew.let_go();
        self.task.abort();
    }
}

/// Gives every command the variables that hooks wrote for it.
struct WithExports {
    inner: Arc<dyn CommandRunner>,
    exported: Arc<Mutex<Exports>>,
}

#[async_trait::async_trait]
impl CommandRunner for WithExports {
    async fn start(&self, mut request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        let mut env = {
            let exported = lock(&self.exported);
            let mut env = exported.own.clone();
            if request.confinement != Confinement::None {
                env.extend_from_slice(&exported.inside);
            }
            env
        };
        env.append(&mut request.env);
        self.inner.start(CommandRequest { env, ..request }).await
    }

    fn can_confine(&self) -> bool {
        self.inner.can_confine()
    }

    fn kept_empty(&self, project: &Path, confinement: &Confinement) -> Vec<&'static str> {
        self.inner.kept_empty(project, confinement)
    }
}

enum Order {
    Command(Command),
    From(Command, String),
    HandOver(oneshot::Sender<HandedOver>),
    LeaveOpen,
    /// Answer when nothing runs and nothing waits to be read.
    TellWhenIdle(oneshot::Sender<()>),
    WouldSend(Vec<Part>, oneshot::Sender<Option<ModelRequest>>),
}

/// Takes the commands of the front end while an agent works.
struct Desk {
    host: Arc<AgentHost>,
    received: mpsc::Receiver<Order>,
    running: Option<Running>,
    resting: Option<Agent>,
    idle: Vec<oneshot::Sender<()>>,
    /// A turn was stopped or failed. Notices wait until the person says something.
    held: bool,
    /// See [`Resume::waits_for_person`].
    waits_for_person: bool,
    swarm: SwarmDesk,
    schedules: Schedules,
    goal: Option<Pursuit>,
    /// It waits for the person to say that it goes on.
    goal_rests: bool,
    /// As long as this is here, somebody waits for the numbers of `CountRewinds`.
    counting: Option<DropGuard>,
    /// Questions beside the work that are being answered.
    beside: JoinSet<()>,
    /// Commands the person runs.
    own: JoinSet<()>,
    /// Who waits for the session, to go on with it elsewhere.
    handing_over: Option<oneshot::Sender<HandedOver>>,
}

struct Running {
    task: JoinHandle<(Agent, TurnOutcome)>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Desk {
    async fn run(mut self, handed: Option<HandedOver>, word: Arc<Notify>) {
        word.notified().await;
        if let Some(handed) = handed {
            self.go_on_with(handed);
        }
        loop {
            if !self.waits_for_person && self.resting.as_ref().is_some_and(|agent| agent.waiting.is_some()) {
                self.start();
            }
            if self.running.is_none()
                && let Some(tell) = self.handing_over.take()
            {
                tell.send(self.hand_over()).ok();
                break;
            }
            if self.running.is_none() && self.beside.is_empty() && (self.held || !self.host.has_work()) {
                for waiting in self.idle.drain(..) {
                    // Whoever asked may have stopped waiting.
                    waiting.send(()).ok();
                }
            }
            tokio::select! {
                order = self.received.recv() => match order {
                    None | Some(Order::Command(Command::Shutdown)) => break,
                    Some(Order::From(command, by)) => self.handle(command, Some(by)),
                    Some(Order::Command(
                        command @ (Command::PlanRewind { .. } | Command::Rewind { .. }),
                    )) => {
                        self.rewind(command).await;
                    }
                    Some(Order::Command(command)) => self.handle(command, None),
                    Some(Order::TellWhenIdle(waiting)) => self.idle.push(waiting),
                    Some(Order::LeaveOpen) => {
                        // As if the program had been killed: nothing says that the question was answered.
                        self.running = None;
                        break;
                    }
                    Some(Order::HandOver(tell)) => {
                        self.host.shared.is_handing_over.store(true, Ordering::Relaxed);
                        self.handing_over = Some(tell);
                    }
                    Some(Order::WouldSend(prompt, tell)) => {
                        let request = match &mut self.resting {
                            Some(agent) => agent.would_send(prompt).await,
                            None => None,
                        };
                        // Whoever asked may have stopped waiting.
                        tell.send(request).ok();
                    }
                },
                done = finished(&mut self.running) => self.rest(done),
                Some(_) = self.beside.join_next() => {}
                () = Schedules::wait(self.schedules.next()),
                    if self.running.is_none() && !self.waits_for_person => self.start_due(),
                Some(_) = self.own.join_next() => {}
                () = self.host.woken.notified(), if self.running.is_none() => {
                    self.take_in_own();
                    if !self.held && !self.waits_for_person {
                        self.start_if_needed();
                    }
                }
            }
        }
        self.end().await;
    }

    /// What only this process knows. The rest stands in the session file.
    fn hand_over(&mut self) -> HandedOver {
        // What was typed until now goes along, also when nobody took it in yet.
        while let Ok(order) = self.received.try_recv() {
            if let Order::Command(Command::Prompt { parts }) = order {
                self.host.deliver(Input::Prompt(parts));
            }
        }
        let shared = &self.host.shared;
        let is_at_work = self.resting.as_ref().is_some_and(|agent| agent.is_handed_over);
        let began = self.resting.as_ref().and_then(|agent| agent.began).filter(|_| is_at_work);
        let wanted = lock(&self.host.wanted).clone();
        let mode = *lock(&shared.mode);
        HandedOver {
            is_at_work,
            has_goal: self.goal.is_some() && !self.goal_rests,
            prompts: self.host.take_back_prompts(),
            schedules: self.schedules.hand_over(),
            mode,
            model: wanted.model,
            effort: wanted.effort,
            spent: shared.meter.spent(),
            evidence: shared.evidence.state(),
            began,
        }
    }

    /// Goes on where another process stopped.
    fn go_on_with(&mut self, handed: HandedOver) {
        for prompt in handed.prompts {
            self.host.deliver(Input::Prompt(prompt));
        }
        if !handed.is_at_work {
            if handed.has_goal {
                self.hear_goal("go on");
            }
            return self.start_if_needed();
        }
        if let Some(agent) = &mut self.resting {
            agent.handed = handed.began;
        }
        if let Some(goal) = self.goal.as_mut().filter(|_| handed.has_goal) {
            (goal.is_running, self.goal_rests) = (true, false);
            self.host.purses.limit_round(Some(Arc::clone(&goal.purse)));
        }
        if let Some(purse) = self.schedules.purse_of_round() {
            self.host.purses.limit_round(Some(purse));
            self.host.shared.is_alone.store(true, Ordering::Relaxed);
        }
        self.start();
    }

    fn handle(&mut self, command: Command, by: By) {
        let shared = &self.host.shared;
        if matches!(
            command,
            Command::Prompt { .. }
                | Command::Permission { .. }
                | Command::Answer { .. }
                | Command::AnswerPlan { .. }
                | Command::RetryNow
        ) {
            *lock(&shared.heard_person) = Some(Instant::now());
        }
        self.waits_for_person &= !match &command {
            Command::Prompt { .. } | Command::SetModel { .. } | Command::Swarm(_) => true,
            // Alone they only show what there is.
            Command::Goal { words } | Command::Loop { words } | Command::Schedule { words } => {
                !words.trim().is_empty() && !words.trim_start().starts_with("stop")
            }
            _ => false,
        };
        match command {
            Command::Prompt { parts } if parts.is_empty() => self.start(),
            // Words in place of a yes are no yes.
            // After an interrupt nobody waits for that yes, though the plan may still be there.
            Command::Prompt { parts }
                if !lock(&self.host.turn).is_cancelled() && shared.object_to_plan(&parts, by.clone()) => {}
            Command::Prompt { parts } => {
                if let Some(text) = self.swarm.about() {
                    self.host.deliver(Input::Aside(text));
                }
                self.host.deliver(Input::Prompt(parts));
                self.start_if_needed();
            }
            Command::Loop { words } => {
                let read = self.schedules.read_loop(&words);
                self.tell(read);
            }
            Command::Goal { words } => self.hear_goal(words.trim()),
            Command::Schedule { words } if words.trim().is_empty() => {
                self.host.emit(EventBody::Schedules { list: self.schedules.list() });
            }
            Command::Schedule { words } => {
                let read = self.schedules.read(&words);
                self.tell(read);
            }
            Command::Interrupt if self.running.is_some() => {
                self.end_loops(INTERRUPTED);
                let prompts = self.host.interrupt();
                self.give_back(prompts);
            }
            Command::Interrupt => self.end_loops(INTERRUPTED),
            Command::RetryNow => shared.try_now(),
            Command::Beside { question } => self.answer_beside(question),
            Command::RunOwn(command) => {
                self.own.spawn(Arc::clone(&self.host).run_own(command));
            }
            Command::Stop { id } => {
                let found =
                    shared.switches.stop(&id) || shared.crew.stop(&id) || self.host.kill_background(&id);
                if !found {
                    self.say(&format!("Nothing with the id {id} runs."));
                }
            }
            Command::ToBackground { id } => {
                if !shared.switches.send_behind(&id) && !shared.crew.send_behind(&id) {
                    self.say(&format!("Nothing with the id {id} runs that anybody waits for."));
                }
            }
            Command::Usage => {
                let report = lock(&shared.usage).clone();
                self.host.emit(EventBody::Usage { report });
            }
            Command::Context => match &mut self.resting {
                Some(agent) => agent.show_filling(),
                // It looks before its next request.
                None => self.host.deliver(Input::Look),
            },
            Command::Permission { request_id, decision } => {
                shared.answer_permission(&request_id, decision, by)
            }
            Command::Answer { request_id, answers } => shared.answer_question(&request_id, answers, by),
            Command::AnswerPlan { request_id, answer } => shared.answer_plan(&request_id, answer, by),
            Command::SetPermissionMode { mode } => {
                shared.set_mode(mode);
                self.take_over_settings();
            }
            Command::SetModel { model } => match shared.parts.catalog.find(&model) {
                Ok(model) => {
                    lock(&self.host.wanted).model = model;
                    if self.host.mode() == PermissionMode::Plan {
                        // Their word, for this plan and all others.
                        *lock(&self.host.plan_model) = None;
                    }
                    self.take_over_settings();
                    // A call that waits to be sent again goes to the new model now.
                    self.host.shared.try_now();
                }
                Err(reason) => {
                    let text = format!("The model stays as it was. {reason}");
                    self.host.emit(EventBody::Notice { text });
                }
            },
            Command::SetEffort { effort } => {
                lock(&self.host.wanted).effort = Some(effort);
                self.take_over_settings();
            }
            Command::Compact { instructions } => {
                self.host.deliver(Input::Compact(instructions));
                self.start_if_needed();
            }
            Command::AgentMessage { agent_id, text } => self.host.message_agent(&agent_id, text),
            Command::AgentStop { agent_id } => {
                if !shared.crew.stop(&agent_id) {
                    self.host.emit(EventBody::Notice { text: shared.crew.no_agent(&agent_id) });
                }
            }
            Command::Rewind { .. } | Command::PlanRewind { .. } => {}
            Command::CountRewinds { prompts } => {
                let is_over = CancellationToken::new();
                self.counting = Some(is_over.clone().drop_guard());
                let (files, shared) = (Arc::clone(&shared.parts.files), Arc::clone(shared));
                if !prompts.is_empty() {
                    spawn_blocking(move || {
                        files.count_rewinds(&prompts, &mut |to_event, files| {
                            if is_over.is_cancelled() {
                                return false;
                            }
                            shared.outbox.emit(None, EventBody::RewindCounted { to_event, files });
                            true
                        });
                    });
                }
            }
            Command::DiffTurn { from, until } => {
                let (files, shared) = (Arc::clone(&shared.parts.files), Arc::clone(shared));
                spawn_blocking(move || {
                    let (diff, more) = files.diff_between(from, until).unzip();
                    shared.outbox.emit(None, EventBody::TurnDiffed { from, diff, more: more.unwrap_or(0) });
                });
            }
            Command::GoToBackground | Command::ComeBack => {
                self.say("Only the program that shows a session can do that.")
            }
            Command::Swarm(order) => self.swarm.order(&self.host, order),
            // The program that starts sessions takes these before they come here.
            Command::TakeOver { .. } | Command::ShowTakeover { .. } | Command::DeclineTakeover { .. } => {
                let text = "Only the start screen can take over a session of another agent.".into();
                self.host.emit(EventBody::Notice { text });
            }
            Command::Shutdown => {}
        }
    }

    /// Shows what going back would do, or goes back. Never under a turn or an agent, which would
    /// go on with files and a conversation that are no longer there.
    async fn rewind(&mut self, command: Command) {
        let files = Arc::clone(&self.host.shared.parts.files);
        let shared = Arc::clone(&self.host.shared);
        let failed = |text: String| shared.outbox.emit(None, EventBody::Notice { text });
        let wish = match command {
            Command::PlanRewind { to_event } => {
                match spawn_blocking(move || files.plan_rewind(to_event)).await {
                    Ok(Ok(plan)) => shared.outbox.emit(None, EventBody::RewindPlanned { plan }),
                    Ok(Err(problem)) => failed(problem),
                    Err(_) => failed("Going back could not be planned.".into()),
                };
                return;
            }
            Command::Rewind { to_event, files, conversation, overwrite } => {
                RewindWish { to_event, files, conversation, overwrite }
            }
            _ => return,
        };
        if self.running.is_some() && self.host.is_ending.load(Ordering::Relaxed) {
            // The answer is there, so for the person the work is done.
            let end = tokio::time::timeout(ENDING, finished(&mut self.running)).await;
            if let Ok(done) = end {
                self.rest(done);
            }
        }
        if self.running.is_some() || shared.crew.is_busy() {
            failed("Stop the work first, then go back.".into());
            return;
        }
        let conversation = wish.conversation;
        match spawn_blocking(move || files.rewind(&wish)).await {
            Ok(Ok(WentBack { event, now })) => {
                let changed = match &event.body {
                    EventBody::Rewound { files, .. } => files.clone(),
                    _ => Vec::new(),
                };
                // Before a goal was set there was none, or another one. That rests, as after a new start.
                let text = |goal: &Option<Pursuit>| goal.as_ref().map(|goal| goal.goal.text.clone());
                if conversation && text(&self.goal) != now.goal.as_ref().map(|goal| goal.text.clone()) {
                    (self.goal, self.goal_rests) = (now.goal.clone().map(Pursuit::new), true);
                }
                shared.outbox.pass_on(event);
                if !changed.is_empty() {
                    shared.evidence.changed();
                }
                if let Some(agent) = &mut self.resting {
                    if conversation {
                        agent.go_back(now);
                    } else if !changed.is_empty() {
                        let text = format!(
                            "The person took back changes to files. These are as they were before: {}",
                            changed.join(", ")
                        );
                        self.host.deliver(Input::Aside(text));
                    }
                }
            }
            Ok(Err(problem)) => {
                failed(problem);
            }
            Err(_) => {
                failed("Going back failed. Look at the files before you go on.".into());
            }
        }
    }

    /// Between turns a change counts at once; in a turn it waits for the next model call.
    fn take_over_settings(&mut self) {
        if let Some(agent) = &mut self.resting {
            agent.take_over_settings();
        }
    }

    /// Commands the person ran while nobody works belong to the conversation at once, so they are
    /// also there after a resume. Before the first prompt there is none yet, and they go with it.
    fn take_in_own(&mut self) {
        if let Some(agent) = self.resting.as_mut().filter(|agent| !agent.opening_due) {
            for text in self.host.take_own() {
                agent.add(Message::user(text));
            }
        }
    }

    fn start_if_needed(&mut self) {
        if self.host.has_work() {
            self.start();
        }
    }

    fn start(&mut self) {
        if self.handing_over.is_some() {
            return;
        }
        let Some(mut agent) = self.resting.take() else { return };
        self.held = false;
        let cancel = CancellationToken::new();
        *lock(&self.host.turn) = cancel.clone();
        // Between two turns a wish to make room is no turn of its own.
        let only_compact = {
            let inbox = lock(&self.host.inbox);
            inbox.iter().any(|input| matches!(input, Input::Compact(_)))
                && inbox.iter().all(|input| {
                    matches!(input, Input::Compact(_) | Input::Aside(_) | Input::Own(_) | Input::Look)
                })
        };
        let is_round = self.goal.as_ref().is_some_and(|goal| goal.is_running);
        let shared = is_round.then(|| Arc::clone(&self.host.shared));
        let task = tokio::spawn(async move {
            if let Some(shared) = &shared {
                goal::look(shared).await;
            }
            let outcome = if only_compact { agent.compact(cancel).await } else { agent.turn(cancel).await };
            if let Some(shared) = &shared {
                goal::look(shared).await;
            }
            (agent, outcome)
        });
        self.running = Some(Running { task });
    }

    fn rest(&mut self, (mut agent, outcome): (Agent, TurnOutcome)) {
        self.running = None;
        if agent.is_handed_over {
            self.resting = Some(agent);
            return;
        }
        agent.say_end();
        if self.host.has_look() {
            agent.show_filling();
        }
        let (answer, why) = (agent.answer(), agent.last_error.clone().unwrap_or_default());
        let changes = self.schedules.turn_ended(outcome, &answer, &why);
        self.host.purses.limit_round(None);
        self.host.shared.is_alone.store(false, Ordering::Relaxed);
        self.host.shared.is_round.store(false, Ordering::Relaxed);
        self.tell(Ok(changes));
        let next = self.after_goal_round(outcome, &answer, &why);
        self.resting = Some(agent);
        self.held = outcome != TurnOutcome::Done;
        self.take_in_own();
        if let Some(words) = next {
            self.start_round(words);
            return;
        }
        match outcome {
            TurnOutcome::Done => self.start_if_needed(),
            // What was unread at the interrupt went back then. Words since are a new start.
            TurnOutcome::Interrupted if self.host.has_prompt() => self.start(),
            TurnOutcome::Interrupted => {}
            // Sending more into a limit or an error would only repeat it.
            TurnOutcome::Failed | TurnOutcome::TurnLimit | TurnOutcome::BudgetLimit => {
                let prompts = self.host.take_back_prompts();
                self.give_back(prompts);
            }
        }
    }

    /// Asks the model beside a running turn, with what the conversation holds by now.
    fn answer_beside(&mut self, question: String) {
        let host = Arc::clone(&self.host);
        let request = match &self.resting {
            Some(agent) => Some(agent.request(&agent.info(), agent.context_tokens())),
            None => lock(&host.last_request).clone(),
        };
        self.beside.spawn(async move {
            let answer = match request {
                Some(mut request) => {
                    let note = "The person asks something beside the work. Answer in a few sentences from what you \
                                know here, and call no tool. The work goes on without this.";
                    let parts = [from_program(note), question.clone()].map(|text| Part::Text { text });
                    request.messages.push(Arc::new(Message { role: Role::User, parts: parts.into() }));
                    let info = host.shared.parts.catalog.info(&request.model);
                    let size = estimate_request(&request);
                    ask_beside(&host, &info, request, (size, 0)).await
                }
                None => Err("there is no conversation yet".into()),
            };
            let (answer, is_error) = match answer {
                Ok(answer) => (answer, false),
                Err(why) => (format!("There is no answer: {why}."), true),
            };
            host.emit(EventBody::Beside { question, answer, is_error });
        });
    }

    /// A prompt whose time has come starts a turn, like one the person types.
    fn start_due(&mut self) {
        let (due, changes) = self.schedules.take_due();
        self.tell(Ok(changes));
        if let Some(Due { prompt, note, purse }) = due {
            self.host.purses.limit_round(Some(purse));
            self.host.shared.is_alone.store(true, Ordering::Relaxed);
            let parts = [prompt, from_program(&note)].map(|text| Part::Text { text });
            self.host.deliver(Input::Prompt(parts.into()));
            self.start();
        }
    }

    fn hear_goal(&mut self, words: &str) {
        let is_running = self.goal.as_ref().is_some_and(|goal| goal.is_running);
        match (goal::wish(words), &mut self.goal) {
            ("help", _) => self.say(&goal::how()),
            ("" | "stop" | "go on", None) => self.say("There is no goal. Set one: /goal all tests pass"),
            ("", Some(goal)) => {
                let goal = goal.goal.clone();
                self.host.emit(EventBody::Goal { goal, begins: false });
            }
            ("stop", Some(_)) if is_running => {
                let prompts = self.host.interrupt();
                self.give_back(prompts);
            }
            ("stop", Some(_)) => self.end_goal(GoalEnd::Stopped, "you stopped it".into(), false),
            ("go on", Some(_)) if !self.goal_rests => self.say("The work on the goal goes on already."),
            ("go on", Some(goal)) => {
                goal.go_on(self.host.shared.evidence.now());
                self.goal_rests = false;
                self.begin_round(false);
            }
            (_, Some(_)) if !self.goal_rests => {
                self.say("There is a goal already. End it first: /goal stop");
            }
            (words, _) => match Pursuit::read(words, self.host.shared.evidence.now()) {
                Err(problem) => self.say(&problem),
                Ok(goal) => {
                    (self.goal, self.goal_rests) = (Some(goal), false);
                    self.begin_round(true);
                }
            },
        }
    }

    /// Shows the goal with its limits, and starts a round unless another turn runs.
    fn begin_round(&mut self, begins: bool) {
        let Some(goal) = &self.goal else { return };
        self.host.emit(EventBody::Goal { goal: goal.goal.clone(), begins });
        if self.running.is_none() {
            let words = goal.round("");
            self.start_round(words);
        }
    }

    fn start_round(&mut self, words: String) {
        if let Some(goal) = &mut self.goal {
            goal.is_running = true;
            self.host.purses.limit_round(Some(Arc::clone(&goal.purse)));
            self.host.shared.is_round.store(true, Ordering::Relaxed);
            self.host.deliver(Input::Note(words));
            self.start();
        }
    }

    /// The words for the next round, when a turn has ended and there is a goal to work on.
    fn after_goal_round(&mut self, outcome: TurnOutcome, answer: &str, why: &str) -> Option<String> {
        let goal = self.goal.as_mut().filter(|_| !self.goal_rests)?;
        if !goal.is_running {
            // The person asked for something in between, and the goal goes on after it. When that didn't come to
            // its end, neither does the goal go on by itself.
            let (end, reason) = match outcome {
                TurnOutcome::Done => return Some(goal.round("")),
                TurnOutcome::Interrupted => (GoalEnd::Stopped, "you stopped it".into()),
                TurnOutcome::Failed => {
                    (GoalEnd::Failed, format!("the turn before its next round failed: {why}"))
                }
                TurnOutcome::BudgetLimit => {
                    (GoalEnd::Limit, format!("the turn before its next round met a limit. {why}"))
                }
                TurnOutcome::TurnLimit => {
                    (GoalEnd::Limit, "the turn before its next round reached its limit of steps".into())
                }
            };
            self.end_goal(end, reason, false);
            return None;
        }
        let now_known = self.host.shared.evidence.standing_since(goal.since);
        let after = goal.after(outcome, answer, &now_known, why);
        match after {
            After::Round { words, why } => {
                let goal = goal.goal.clone();
                if let Some(why) = why {
                    self.say(&why);
                }
                self.host.emit(EventBody::Goal { goal, begins: false });
                Some(words)
            }
            After::End { end, reason, proved } => {
                self.end_goal(end, reason, proved);
                None
            }
        }
    }

    fn end_goal(&mut self, end: GoalEnd, reason: String, proved: bool) {
        self.goal_rests = true;
        if let Some(goal) = &self.goal {
            self.host.emit(EventBody::GoalEnded { goal: goal.goal.clone(), end, reason, proved });
        }
        if matches!(end, GoalEnd::Reached | GoalEnd::Impossible) {
            self.goal = None;
        }
    }

    fn say(&self, text: &str) {
        self.host.emit(EventBody::Notice { text: text.into() });
    }

    fn end_loops(&mut self, reason: &str) {
        let changes = self.schedules.end_loops(reason);
        self.tell(Ok(changes));
    }

    fn tell(&self, changes: Result<Vec<Change>, String>) {
        let changes = match changes {
            Ok(changes) => changes,
            Err(text) => {
                self.host.emit(EventBody::Notice { text });
                return;
            }
        };
        for change in changes {
            self.host.emit(match change {
                Change::Set(schedule) => EventBody::Scheduled { schedule },
                Change::Gone { id, reason, by_person } => EventBody::Unscheduled { id, reason, by_person },
            });
        }
    }

    /// Unread words belong to the person again.
    fn give_back(&self, prompts: Vec<Vec<Part>>) {
        if !prompts.is_empty() {
            self.host.emit(EventBody::PromptsReturned { prompts, reason: None });
        }
    }

    async fn end(mut self) {
        // What comes by itself comes in the process that has the session from now on.
        if !self.host.shared.is_handing_over.load(Ordering::Relaxed) {
            self.end_loops("the session ended");
        }
        if let Some(running) = &mut self.running {
            lock(&self.host.turn).cancel();
            if let Ok(Ok((mut agent, _))) = tokio::time::timeout(SHUTDOWN, &mut running.task).await {
                agent.say_end();
            }
        }
        self.swarm.close(SHUTDOWN).await;
        self.host.shared.switches.stop_all();
        let own = async { while self.own.join_next().await.is_some() {} };
        tokio::time::timeout(SHUTDOWN, own).await.ok();
        self.host.shared.crew.end(SHUTDOWN).await;
        self.host.end_hooks("other").await;
        if let Some(servers) = &self.host.shared.parts.servers {
            servers.end().await;
        }
        self.host.shared.outbox.finish();
    }
}

async fn finished(running: &mut Option<Running>) -> (Agent, TurnOutcome) {
    match running {
        Some(running) => match (&mut running.task).await {
            Ok(done) => done,
            // The turn panicked, which only a debug build survives. Say so instead of hanging.
            Err(error) => std::panic::resume_unwind(error.into_panic()),
        },
        None => std::future::pending().await,
    }
}
