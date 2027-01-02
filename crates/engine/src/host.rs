//! What the agents of a session share, and what each tool call may ask of its session.

use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    pin::pin,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use blinkcode_api::{AgentRequest, SessionHost, ToolError, ToolOutput};
use blinkcode_protocol::{
    Access, Decision, Effort, EventBody, Masker, ModelRequest, Part, PermissionMode, PlanAnswer, Question,
    RuleScope, Todo, ToolCall, ToolSpec,
    report::{ContextKind, UsageReport},
};
use serde_json::{Value, json};
use tokio::{
    sync::{Notify, oneshot},
    task::spawn_blocking,
    time::Instant,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Compaction, Parts, PermissionCheck, RetryPolicy, ReviewOptions, SkillText, Surcharge, Verdict, Watch,
    asides::RunLimits,
    crew::{Crew, Touched, held_to},
    hooks::HookSet,
    in_use::InUse,
    lock,
    meter::{Meter, Purses, SetAside, Tell, Wish},
    outbox::Outbox,
    place::Place,
    receipt::Evidence,
    switch::Switches,
    toolbox::Toolbox,
};

/// How long the person was asked something. Two questions at once take the time only once.
#[derive(Debug, Default)]
pub(crate) struct Asking(Mutex<(usize, Option<Instant>, Duration)>);

impl Asking {
    /// Until the answer is there, or nobody waits for it any more.
    fn begin(&self) -> impl Drop + '_ {
        let mut state = lock(&self.0);
        state.0 += 1;
        state.1.get_or_insert_with(Instant::now);
        Asked(self)
    }

    pub fn so_far(&self) -> Duration {
        let (_, since, before) = *lock(&self.0);
        before + since.map_or(Duration::ZERO, |since| since.elapsed())
    }
}

struct Asked<'a>(&'a Asking);

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.0.0);
        state.0 -= 1;
        if state.0 == 0
            && let Some(since) = state.1.take()
        {
            state.2 += since.elapsed();
        }
    }
}

/// One session, seen from any of its agents.
pub(crate) struct Shared {
    pub parts: Parts,
    pub outbox: Outbox,
    pub meter: Arc<Meter>,
    pub limits: RunLimits,
    /// Who used what, for the person who asks.
    pub usage: Mutex<UsageReport>,
    pub masker: Masker,
    pub retry: RetryPolicy,
    pub hooks: Arc<HookSet>,
    /// What really ran and changed, for the receipt.
    pub evidence: Evidence,
    /// How changes are reviewed. `None` when they are not.
    pub review: Option<ReviewOptions>,
    /// The model that reviews. `None` is the one that does the work.
    pub reviewer: Option<String>,
    /// The plan the person said yes to. It outlives a summary.
    pub plan: Mutex<Option<String>>,
    pub crew: Crew,
    /// What runs now and can be stopped alone.
    pub switches: Arc<Switches>,
    /// What the conversation of an agent begins with, and the same without instruction files.
    pub opening: Option<String>,
    pub facts: Option<String>,
    /// What we add to every beginning: kinds of agents, and tools that are only named.
    pub lists: Vec<String>,
    /// The instruction files alone.
    pub instructions: Option<String>,
    /// More instructions for every agent.
    pub for_agents: Option<String>,
    pub conversation: Option<String>,
    pub compaction: Compaction,
    pub own_addresses: bool,
    /// The model for agents, when the person set one.
    pub agent_model: Option<String>,
    /// Calls the person said no to. An agent isn't asked about the same one again.
    pub refused: Mutex<HashSet<String>>,
    /// A provider asked for quiet until then. It holds for all agents together.
    pub quiet_until: Mutex<Option<SystemTime>>,
    pub cwd: PathBuf,
    /// Whether a person is there to answer questions.
    pub attended: bool,
    /// A prompt runs that came by itself, so nobody may be looking.
    pub is_alone: AtomicBool,
    /// A round of a goal runs, which the person need not wait for.
    pub is_round: AtomicBool,
    /// When the person did something last.
    pub heard_person: Mutex<Option<std::time::Instant>>,
    /// The files were told that somebody works here.
    pub is_prepared: AtomicBool,
    /// Changed only by [`set_mode`](Self::set_mode).
    pub mode: Mutex<PermissionMode>,
    /// The session was started without limits. Only then can it go back to that.
    pub may_bypass: bool,
    pub retry_now: Notify,
    pub open: Mutex<BTreeMap<u64, OpenRequest>>,
    pub asking: Asking,
    pub last_request: AtomicU64,
}

/// Whoever did nothing for so long may have gone, and then hours of work must not end for a short gap.
const STAYS: Duration = Duration::from_secs(5 * 60);

/// A question on the screen that nobody has answered yet.
pub(crate) enum OpenRequest {
    Permission {
        tool: String,
        input: Value,
        access: Access,
        /// Whose call it is: its mode can be stricter than the session's.
        host: Arc<AgentHost>,
        answer: oneshot::Sender<Answered>,
    },
    Question {
        answer: oneshot::Sender<Vec<String>>,
    },
    Plan {
        answer: oneshot::Sender<PlanAnswer>,
    },
}

/// The answer to a permission question and who gave it.
pub(crate) struct Answered {
    pub decision: Decision,
    pub by: String,
}

impl Shared {
    /// A provider asked for quiet, and that is not over yet.
    pub fn is_quiet(&self) -> bool {
        lock(&self.quiet_until).is_some_and(|until| until > SystemTime::now())
    }

    /// Whether a question would reach somebody now.
    pub fn is_attended(&self) -> bool {
        self.attended && !self.is_alone.load(Ordering::Relaxed)
    }

    /// Whether somebody sits there and waits for this turn, as far as anybody can know.
    pub fn is_watched(&self) -> bool {
        let is_there = lock(&self.heard_person).is_some_and(|at| at.elapsed() < STAYS);
        is_there && self.is_attended() && !self.is_round.load(Ordering::Relaxed)
    }

    /// Ends every wait for a provider.
    pub fn try_now(&self) {
        *lock(&self.quiet_until) = None;
        self.retry_now.notify_waiters();
    }

    /// Reads a skill away from the threads that answer the person.
    pub async fn skill(
        &self,
        name: &str,
        arguments: &str,
        by_person: bool,
    ) -> Option<Result<SkillText, String>> {
        let around = Arc::clone(&self.parts.surroundings);
        let (name, arguments) = (name.to_owned(), arguments.to_owned());
        spawn_blocking(move || around.skill(&name, &arguments, by_person)).await.ok().flatten()
    }

    fn open_request(&self, request: OpenRequest) -> u64 {
        let id = self.last_request.fetch_add(1, Ordering::Relaxed) + 1;
        lock(&self.open).insert(id, request);
        id
    }

    /// Shows a permission question and waits. `None` when the turn was interrupted.
    pub async fn ask_permission(
        &self,
        host: &Arc<AgentHost>,
        question: PermissionQuestion<'_>,
        cancel: &CancellationToken,
    ) -> Option<Answered> {
        let (answer, answered) = oneshot::channel();
        let id = self.open_request(OpenRequest::Permission {
            tool: question.call.name.clone(),
            input: question.input.clone(),
            access: question.access.clone(),
            host: Arc::clone(host),
            answer,
        });
        let agent_id = host.id.as_deref();
        let asking = self.asking.begin();
        self.outbox.emit(
            agent_id,
            EventBody::PermissionRequested {
                request_id: id.to_string(),
                call: question.call.clone(),
                access: question.access.clone(),
                reason: question.reason,
                suggested_rule: question.suggested_rule,
                destructive: question.destructive,
                by_mode: question.by_mode,
            },
        );
        let answered = tokio::select! {
            biased;
            () = cancel.cancelled() => None,
            answered = answered => answered.ok(),
        };
        drop(asking);
        lock(&self.open).remove(&id);
        let (allowed, by) = match &answered {
            Some(Answered { decision, by }) => (!matches!(decision, Decision::Deny { .. }), by.clone()),
            None => (false, "interrupt".into()),
        };
        self.outbox.emit(agent_id, EventBody::PermissionResolved { request_id: id.to_string(), allowed, by });
        answered
    }

    /// The person answered a permission question. An answer to one that is gone is ignored,
    /// and one answer never opens two doors.
    pub fn answer_permission(&self, request_id: &str, decision: Decision) {
        let is_permission = |open: &OpenRequest| matches!(open, OpenRequest::Permission { .. });
        let Some(OpenRequest::Permission { answer, .. }) = self.take_request(request_id, is_permission)
        else {
            return;
        };
        let rule = match &decision {
            Decision::AllowAlways { rule, scope } => Some((rule.clone(), *scope)),
            _ => None,
        };
        answer.send(Answered { decision, by: "person".into() }).ok();
        if let Some((rule, scope)) = rule {
            self.remember(&rule, scope);
        }
    }

    pub fn answer_question(&self, request_id: &str, answers: Vec<String>) {
        let is_question = |open: &OpenRequest| matches!(open, OpenRequest::Question { .. });
        if let Some(OpenRequest::Question { answer }) = self.take_request(request_id, is_question) {
            answer.send(answers).ok();
        }
    }

    pub fn answer_plan(&self, request_id: &str, given: PlanAnswer) {
        let is_plan = |open: &OpenRequest| matches!(open, OpenRequest::Plan { .. });
        if let Some(OpenRequest::Plan { answer }) = self.take_request(request_id, is_plan) {
            answer.send(given).ok();
        }
    }

    /// What the person writes while a plan waits for an answer is what they think of the plan.
    pub fn object_to_plan(&self, parts: &[Part]) -> bool {
        let words: Vec<&str> = parts
            .iter()
            .filter_map(|part| if let Part::Text { text } = part { Some(text.as_str()) } else { None })
            .collect();
        let is_plan = |open: &OpenRequest| matches!(open, OpenRequest::Plan { .. });
        let open = lock(&self.open).iter().find(|(_, open)| is_plan(open)).map(|(id, _)| id.to_string());
        // A picture can't go along in an answer, so such a prompt waits for its turn.
        let Some(id) = open.filter(|_| words.len() == parts.len()) else { return false };
        self.answer_plan(&id, PlanAnswer::Revise { feedback: Some(words.join("\n")) });
        true
    }

    fn take_request(&self, request_id: &str, fits: impl Fn(&OpenRequest) -> bool) -> Option<OpenRequest> {
        let id: u64 = request_id.parse().ok()?;
        let mut open = lock(&self.open);
        if fits(open.get(&id)?) { open.remove(&id) } else { None }
    }

    fn remember(&self, rule: &str, scope: RuleScope) {
        if let Err(error) = self.parts.permissions.remember(rule, scope) {
            let text = format!("Allowed once. The rule {rule} could not be kept: {error}");
            self.outbox.emit(None, EventBody::Notice { text });
        }
        self.check_open_requests();
    }

    /// The one way into another mode while the session runs, whoever asks. False when it isn't
    /// allowed: the mode stays as it was, and a notice says who forbids it.
    pub fn set_mode(&self, mode: PermissionMode) -> bool {
        let allowed = match self.parts.permissions.may_use(mode) {
            Ok(()) if mode == PermissionMode::Bypass && !self.may_bypass => {
                Err("Only a session that was started without limits can go back to that.".to_owned())
            }
            allowed => allowed,
        };
        if let Err(reason) = allowed {
            let text = format!("The permission mode stays as it was. {reason}");
            self.outbox.emit(None, EventBody::Notice { text });
            return false;
        }
        if std::mem::replace(&mut *lock(&self.mode), mode) == mode {
            return true;
        }
        self.outbox.emit(None, EventBody::PermissionModeChanged { mode });
        self.parts.permissions.has_switched(mode);
        self.check_open_requests();
        true
    }

    /// Asks first from now on, if `from` is still the mode.
    pub fn fall_back(&self, from: PermissionMode, why: String) {
        {
            let mut mode = lock(&self.mode);
            if *mode != from {
                return;
            }
            *mode = PermissionMode::Default;
        }
        self.outbox.emit(None, EventBody::Notice { text: why });
        self.outbox.emit(None, EventBody::PermissionModeChanged { mode: PermissionMode::Default });
    }

    /// Answers the questions a new rule or mode has settled, so nobody is asked twice.
    fn check_open_requests(&self) {
        let mut open = lock(&self.open);
        let settled: Vec<(u64, Answered)> = open
            .iter()
            .filter_map(|(id, request)| {
                let OpenRequest::Permission { tool, input, access, host, .. } = request else { return None };
                match host.verdict(&host.check(tool, input, access)) {
                    Verdict::Allow { by, .. } => Some((*id, Answered { decision: Decision::Allow, by })),
                    Verdict::Ask { .. } | Verdict::Deny { .. } => None,
                }
            })
            .collect();
        for (id, answered) in settled {
            if let Some(OpenRequest::Permission { answer, .. }) = open.remove(&id) {
                answer.send(answered).ok();
            }
        }
    }
}

pub(crate) struct PermissionQuestion<'a> {
    pub call: &'a ToolCall,
    pub input: &'a Value,
    pub access: &'a Access,
    pub reason: String,
    pub suggested_rule: Option<String>,
    pub destructive: bool,
    pub by_mode: bool,
}

/// Something that waits for an agent's next look at its inbox.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Input {
    /// Words of the person.
    Prompt(Vec<Part>),
    /// A notice from the program itself, such as a background command that ended.
    Note(String),
    /// A notice that wakes nobody. It goes with the next message.
    Aside(String),
    /// A command the person ran, and what it printed. It wakes nobody either.
    Own(String),
    /// Make the conversation smaller, with what the summary must keep.
    Compact(Option<String>),
    /// The person wants to know what fills the context.
    Look,
}

impl Input {
    /// Whether it is a reason to start working.
    pub fn wakes(&self) -> bool {
        !matches!(self, Self::Aside(_) | Self::Own(_) | Self::Look)
    }

    fn prompt(&self) -> Option<&Vec<Part>> {
        if let Self::Prompt(parts) = self { Some(parts) } else { None }
    }

    /// Whether it is a reason to ask a model.
    pub fn is_to_be_answered(&self) -> bool {
        matches!(self, Self::Prompt(_) | Self::Note(_))
    }
}

/// One agent, as its tools and the session see it while it works.
pub(crate) struct AgentHost {
    /// `None` for the main agent.
    pub id: Option<String>,
    pub shared: Arc<Shared>,
    pub tools: Toolbox,
    pub place: Place,
    /// What its model calls are paid from.
    pub purses: Purses,
    pub inbox: Mutex<VecDeque<Input>>,
    pub woken: Notify,
    /// Told when the person says something, for everybody who waits in the place of this agent.
    pub spoken: Notify,
    pub todos: Mutex<Vec<Todo>>,
    /// Taken over at the next model call, never in the middle of one.
    pub wanted: Mutex<Wanted>,
    /// What the skills in use change until the turn is over.
    pub in_use: Mutex<InUse>,
    /// Takes the place of the model in `wanted` while the mode is plan.
    pub plan_model: Mutex<Option<String>>,
    /// Commands that go on after their call returned: id and title.
    pub background: Mutex<BTreeMap<String, String>>,
    /// What they change is watched until they end.
    pub behind: Mutex<BTreeMap<String, Box<dyn Watch>>>,
    /// The turn that runs now.
    pub turn: Mutex<CancellationToken>,
    /// The answer that is waited for now, with every pause before it. It ends with the turn, or alone when the person
    /// wants to be read.
    pub answering: Mutex<CancellationToken>,
    /// The person wants to be read before anything new begins. Until the next look at the inbox.
    pub is_hurried: AtomicBool,
    /// A call of the answer that is carried out now was waited for, and then no longer. What comes after it in that
    /// answer may have counted on its end.
    pub has_left_one: AtomicBool,
    /// What another agent, or the program, wants from it, as long as that is in the inbox. It is no word of the person,
    /// so they neither see nor change it there.
    new_tasks: Mutex<Vec<Vec<Part>>>,
    /// A hook wants the turn to end, with its words for the person.
    pub stopped: Mutex<Option<String>>,
    /// The agent that started this one.
    pub parent: Option<Arc<AgentHost>>,
    pub depth: u32,
    pub own_mode: Option<PermissionMode>,
    pub always_background: bool,
    /// Told when its first answer begins.
    pub heard: Mutex<Option<Arc<Notify>>>,
    /// What the next request holds because of a skill or a server, in tokens.
    pub extras: Mutex<BTreeMap<(ContextKind, String), u64>>,
    /// What was sent last, to go on from in another place.
    pub last_request: Mutex<Option<ModelRequest>>,
    /// The last answer is there, and only the end of the turn is left.
    pub is_ending: AtomicBool,
    /// Calls that really ran.
    pub tool_calls: AtomicU64,
    /// How long its own calls have waited for the person. That is no time of theirs.
    pub waited: Asking,
    /// What became of its changes to files, since its last report.
    pub touched: Mutex<Touched>,
    me: Weak<AgentHost>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wanted {
    pub model: String,
    pub effort: Option<Effort>,
}

impl AgentHost {
    /// Makes the main agent's host, or another one with what `set` changes.
    pub fn make(shared: Arc<Shared>, set: impl FnOnce(&mut Self)) -> Arc<Self> {
        Arc::new_cyclic(|me| {
            let place = Place {
                cwd: shared.cwd.clone(),
                files: shared.parts.files.for_agent(None),
                permissions: Arc::clone(&shared.parts.permissions),
                purse: None,
            };
            let mut host = Self {
                id: None,
                tools: Toolbox::default(),
                place,
                purses: Purses::of_session(&shared.meter, shared.parts.till.clone()),
                shared,
                inbox: Mutex::default(),
                woken: Notify::new(),
                spoken: Notify::new(),
                todos: Mutex::default(),
                wanted: Mutex::new(Wanted { model: String::new(), effort: None }),
                in_use: Mutex::default(),
                plan_model: Mutex::default(),
                background: Mutex::default(),
                behind: Mutex::default(),
                turn: Mutex::new(CancellationToken::new()),
                answering: Mutex::default(),
                is_hurried: AtomicBool::new(false),
                has_left_one: AtomicBool::new(false),
                new_tasks: Mutex::default(),
                stopped: Mutex::default(),
                parent: None,
                depth: 0,
                own_mode: None,
                always_background: false,
                heard: Mutex::default(),
                extras: Mutex::default(),
                last_request: Mutex::default(),
                is_ending: AtomicBool::new(false),
                tool_calls: AtomicU64::new(0),
                waited: Asking::default(),
                touched: Mutex::default(),
                me: me.clone(),
            };
            set(&mut host);
            host
        })
    }

    /// The permission mode that holds for this agent now.
    pub fn mode(&self) -> PermissionMode {
        let above = self.parent.as_ref().map_or_else(|| *lock(&self.shared.mode), |parent| parent.mode());
        held_to(self.own_mode, above)
    }

    /// A call of this agent, as the rules want to see it.
    pub fn check<'a>(&'a self, tool: &'a str, input: &'a Value, access: &'a Access) -> PermissionCheck<'a> {
        PermissionCheck {
            tool,
            input,
            access,
            mode: self.mode(),
            cwd: &self.place.cwd,
            agent_id: self.id.as_deref(),
        }
    }

    /// Tells the one who waits for its first answer. Only once.
    pub fn was_heard(&self) {
        if let Some(waiting) = lock(&self.heard).take() {
            waiting.notify_one();
        }
    }

    pub fn emit(&self, body: EventBody) {
        self.record(body);
    }

    /// Like `emit`, and returns the number of the event.
    pub fn record(&self, body: EventBody) -> u64 {
        lock(&self.shared.usage).take(self.id.as_deref(), &body);
        self.shared.outbox.emit(self.id.as_deref(), body)
    }

    /// What a call would like to do, at the dearest price that can apply.
    pub fn wish(&self, model: &str, (input, cached): (u64, u64), output: u64) -> Wish {
        let price = self.shared.parts.catalog.dearest(model, input);
        Wish { price, input, cached, output, stands_in: false, surcharge: Surcharge::default() }
    }

    /// Sets money aside for a call, with what who pays takes on top, and says so when that has to wait.
    pub async fn set_aside(&self, model: &str, wish: Wish) -> Result<SetAside, String> {
        self.set_aside_and_tell(model, wish, &|reason| self.emit(EventBody::WaitsForMoney { reason })).await
    }

    /// The same for something nobody waits for. A limit that has no room for it is not reached by that.
    pub async fn set_aside_for_a_guess(&self, model: &str, wish: Wish) -> Result<SetAside, String> {
        self.set_aside_and_tell(model, Wish { stands_in: true, ..wish }, &|_| {}).await
    }

    async fn set_aside_and_tell(&self, model: &str, wish: Wish, tell: Tell<'_>) -> Result<SetAside, String> {
        let claim = self.shared.parts.catalog.claim(model, wish.at_price());
        let wish = Wish { surcharge: claim.surcharge, ..wish };
        Ok(self.purses.reserve(wish, tell).await?.held_by(claim))
    }

    pub fn deliver(&self, input: Input) {
        let is_spoken = matches!(input, Input::Prompt(_));
        lock(&self.inbox).push_back(input);
        self.woken.notify_one();
        if is_spoken {
            self.spoken.notify_waiters();
        }
    }

    /// Returns when there are words of the person that this agent hasn't read yet.
    pub async fn is_spoken_to(&self) {
        loop {
            let mut spoken = pin!(self.spoken.notified());
            // From here on none is missed.
            spoken.as_mut().enable();
            if lock(&self.inbox).iter().any(|input| matches!(input, Input::Prompt(_))) {
                return;
            }
            spoken.await;
        }
    }

    /// Tells what a background command did, as `kind`: with a note that wakes the model, or not. `ended` has its exit
    /// code, when it ended by itself.
    pub fn hear_background(
        &self,
        id: &str,
        note: String,
        ended: Option<Option<i32>>,
        kind: fn(String) -> Input,
    ) {
        let note = self.shared.masker.mask(&note).into_owned();
        let was_running = ended.is_some() && lock(&self.background).remove(id).is_some();
        if ended.is_some() {
            self.end_watch(id);
        }
        if !note.is_empty() {
            self.deliver(kind(format!("Background command {id}: {note}")));
        }
        // Last, so that a script that waits for it finds the note already there.
        if was_running {
            self.emit(EventBody::BackgroundFinished { id: id.into(), note, code: ended.flatten() });
        }
    }

    /// What the person ran since the last message.
    pub fn take_own(&self) -> Vec<String> {
        let mut inbox = lock(&self.inbox);
        let (own, rest) =
            std::mem::take(&mut *inbox).into_iter().partition(|input| matches!(input, Input::Own(_)));
        *inbox = rest;
        let own: VecDeque<Input> = own;
        own.into_iter()
            .filter_map(|input| if let Input::Own(text) = input { Some(text) } else { None })
            .collect()
    }

    /// Everything that waits, or `None` when the turn was interrupted: words that came after
    /// an interrupt belong to the next turn.
    pub fn take_inbox(&self, turn: &CancellationToken) -> Option<Vec<Input>> {
        let mut inbox = lock(&self.inbox);
        if turn.is_cancelled() {
            return None;
        }
        // Whoever was in a hurry is read now.
        *lock(&self.answering) = turn.child_token();
        self.is_hurried.store(false, Ordering::SeqCst);
        lock(&self.new_tasks).clear();
        Some(inbox.drain(..).collect())
    }

    /// The person doesn't want to wait until what they wrote is read: what runs goes on without us, nothing new
    /// begins, and an answer ends where it is. Nothing happens when all of it was read.
    pub fn hurry(&self) {
        // Nobody takes the words out meanwhile, so none is hurried for that was read.
        let inbox = lock(&self.inbox);
        if !inbox.iter().any(|input| matches!(input, Input::Prompt(_))) {
            return;
        }
        // First this: a call that begins now either sees it, or has its switch already.
        self.is_hurried.store(true, Ordering::SeqCst);
        self.shared.switches.send_all_behind(self.id.as_deref());
        lock(&self.answering).cancel();
    }

    /// Nobody waits any longer for this command, which only waits itself. What stands behind it in the same answer
    /// counted on that, so it doesn't begin before the words were read. False when the person has taken them back.
    pub fn let_go(&self, call_id: &str) -> bool {
        // As in `hurry`, nobody takes the words out meanwhile.
        let inbox = lock(&self.inbox);
        let is_spoken_to = inbox.iter().any(|input| matches!(input, Input::Prompt(_)));
        if is_spoken_to {
            self.is_hurried.store(true, Ordering::SeqCst);
            self.shared.switches.send_one_behind(self.id.as_deref(), call_id);
        }
        is_spoken_to
    }

    /// The wishes to make room that wait. Everything else stays for the next turn: a prompt that
    /// was taken here would never be answered.
    pub fn take_wishes(&self) -> Vec<Option<String>> {
        let mut inbox = lock(&self.inbox);
        let (wishes, others): (Vec<Input>, Vec<Input>) =
            inbox.drain(..).partition(|input| matches!(input, Input::Compact(_)));
        inbox.extend(others);
        wishes
            .into_iter()
            .filter_map(|input| if let Input::Compact(wish) = input { Some(wish) } else { None })
            .collect()
    }

    /// Stops the turn and gives back the prompts it had not read. Both happen in one step, so
    /// no prompt is read and given back. Notices stay for the next turn.
    pub fn interrupt(&self) -> Vec<Vec<Part>> {
        let mut inbox = lock(&self.inbox);
        lock(&self.turn).cancel();
        take_prompts(&mut inbox)
    }

    /// What was taken and not used: prompts go back to the person, notices wait.
    pub fn put_back(&self, unread: impl Iterator<Item = Input>) {
        let (prompts, notices): (Vec<_>, Vec<_>) =
            unread.partition(|input| matches!(input, Input::Prompt(_)));
        let mut inbox = lock(&self.inbox);
        for notice in notices.into_iter().rev() {
            inbox.push_front(notice);
        }
        drop(inbox);
        let prompts = take_prompts(&mut prompts.into());
        self.emit(EventBody::PromptsReturned { prompts, reason: None });
    }

    pub fn take_back_prompts(&self) -> Vec<Vec<Part>> {
        take_prompts(&mut lock(&self.inbox))
    }

    /// Puts `now` in the place of the prompts nobody has read, if those are still `was`, and says what waits after
    /// that. Everything else in the inbox keeps its place. True when there is something to read by that.
    pub fn change_unread(&self, request_id: String, was: &[Vec<Part>], now: Vec<Vec<Part>>) -> bool {
        let mut inbox = lock(&self.inbox);
        let tasks = lock(&self.new_tasks).clone();
        let is_theirs = |input: &Input| input.prompt().is_some_and(|parts| !tasks.contains(parts));
        let unread = || inbox.iter().filter(|input| is_theirs(input)).filter_map(Input::prompt);
        let changed = unread().eq(was);
        let prompts = if changed {
            let mut next = now.iter().cloned().map(Input::Prompt);
            let keep = |input: Input| if is_theirs(&input) { next.next() } else { Some(input) };
            let kept: Vec<Input> = inbox.drain(..).filter_map(keep).collect();
            inbox.extend(kept);
            inbox.extend(next);
            now
        } else {
            unread().cloned().collect()
        };
        let is_news = changed && !prompts.is_empty();
        // Before the inbox is free: else the words could be told as read first, and as waiting after that.
        self.emit(EventBody::Unread { request_id, changed, prompts });
        is_news
    }

    /// What another agent, or the program, wants this one to do.
    pub fn give_task(&self, parts: Vec<Part>) {
        let mut inbox = lock(&self.inbox);
        lock(&self.new_tasks).push(parts.clone());
        inbox.push_back(Input::Prompt(parts));
        drop(inbox);
        self.woken.notify_one();
        self.spoken.notify_waiters();
    }

    /// Whether something waits that should start a turn.
    pub fn has_work(&self) -> bool {
        lock(&self.inbox).iter().any(Input::wakes)
    }

    /// Takes out the wish to see what fills the context. True when there was one.
    pub fn has_look(&self) -> bool {
        let mut inbox = lock(&self.inbox);
        let before = inbox.len();
        inbox.retain(|input| *input != Input::Look);
        inbox.len() < before
    }

    /// Until the person has said something new.
    pub async fn until_prompt(&self) {
        loop {
            let woken = self.woken.notified();
            if self.has_prompt() {
                return;
            }
            woken.await;
        }
    }

    pub fn has_prompt(&self) -> bool {
        lock(&self.inbox).iter().any(|input| matches!(input, Input::Prompt(_)))
    }
}

fn take_prompts(inbox: &mut VecDeque<Input>) -> Vec<Vec<Part>> {
    let mut prompts = Vec::new();
    for input in std::mem::take(inbox) {
        match input {
            Input::Prompt(parts) => prompts.push(parts),
            other => inbox.push_back(other),
        }
    }
    prompts
}

/// A question of the agent that somebody sees. However the wait for its answer ends, also when the call is dropped in
/// the middle of it, whoever shows it hears that it waits for nobody any more.
struct OpenQuestion<'a> {
    host: &'a AgentHost,
    id: u64,
    /// Empty when nobody answered.
    answers: Vec<String>,
}

impl Drop for OpenQuestion<'_> {
    fn drop(&mut self) {
        lock(&self.host.shared.open).remove(&self.id);
        let answers = std::mem::take(&mut self.answers);
        self.host.emit(EventBody::QuestionAnswered { request_id: self.id.to_string(), answers });
    }
}

#[async_trait::async_trait]
impl SessionHost for AgentHost {
    fn lost_outside(&self) -> Vec<String> {
        lock(&self.shared.hooks.exported).inside.iter().map(|(name, _)| name.clone()).collect()
    }

    fn permission_mode(&self) -> PermissionMode {
        self.mode()
    }

    async fn ask(&self, questions: Vec<Question>) -> Result<Vec<String>, ToolError> {
        let refused = self.shared.parts.permissions.refuses_questions();
        let why = refused.map(|why| format!("Nothing can be asked, because {why}."));
        if let Some(why) =
            why.or_else(|| (!self.shared.is_attended()).then(|| "Nobody is here to answer.".into()))
        {
            return Err(ToolError::Failed(format!(
                "{why} Decide by yourself, and say in your answer what you assumed."
            )));
        }
        let cancel = lock(&self.turn).clone();
        let (answer, answered) = oneshot::channel();
        let id = self.shared.open_request(OpenRequest::Question { answer });
        let asking = (self.shared.asking.begin(), self.waited.begin());
        self.emit(EventBody::QuestionAsked { request_id: id.to_string(), questions });
        let mut question = OpenQuestion { host: self, id, answers: Vec::new() };
        let answers = tokio::select! {
            biased;
            () = cancel.cancelled() => None,
            answers = answered => answers.ok(),
        };
        drop(asking);
        question.answers = answers.clone().unwrap_or_default();
        drop(question);
        // Only shown, so it can't have partly run.
        let ended = "The turn was ended before the person answered. Nothing was run.";
        answers.ok_or_else(|| ToolError::Failed(ended.into()))
    }

    fn set_todos(&self, todos: Vec<Todo>) {
        *lock(&self.todos) = todos.clone();
        self.emit(EventBody::TodosChanged { todos });
    }

    async fn propose_plan(&self, plan: String) -> Result<ToolOutput, ToolError> {
        let failed = |text: &str| Err(ToolError::Failed(text.into()));
        if plan.trim().is_empty() {
            return failed("The plan is empty. Write it as Markdown.");
        }
        if self.mode() != PermissionMode::Plan {
            return failed(
                "Plan mode is off, so no plan was shown and none was approved. You have the same rights as before.",
            );
        }
        let refused = self.shared.parts.permissions.refuses_questions();
        let why = refused.map(|why| format!("It can't be approved here, because {why}."));
        if let Some(why) =
            why.or_else(|| (!self.shared.is_attended()).then(|| "Nobody is here to approve it.".into()))
        {
            return Ok(ToolOutput::text(format!(
                "{why} Don't change anything. End now, with the whole plan as your answer."
            )));
        }
        let cancel = lock(&self.turn).clone();
        let (answer, answered) = oneshot::channel();
        let request_id = self.shared.open_request(OpenRequest::Plan { answer });
        let asking = (self.shared.asking.begin(), self.waited.begin());
        self.emit(EventBody::PlanProposed { request_id: request_id.to_string(), plan: plan.clone() });
        let answer = tokio::select! {
            biased;
            () = cancel.cancelled() => None,
            answer = answered => answer.ok(),
        };
        drop(asking);
        lock(&self.shared.open).remove(&request_id);
        let approved = matches!(answer, Some(PlanAnswer::Approve { .. }));
        let changed = match &answer {
            Some(PlanAnswer::Approve { plan: Some(text), .. }) => {
                Some(text.trim()).filter(|text| !text.is_empty() && *text != plan.trim()).map(str::to_owned)
            }
            _ => None,
        };
        self.emit(EventBody::PlanAnswered {
            request_id: request_id.to_string(),
            approved,
            plan: changed.clone(),
        });
        match answer {
            None => failed(
                "The person ended the turn and did not approve the plan. It was only shown, so nothing was changed.",
            ),
            Some(PlanAnswer::Approve { mode, .. }) => {
                let said = match &changed {
                    Some(text) => format!(
                        "The person changed the plan and approved it. This is the plan now. Carry it out step by step:\n\n{text}"
                    ),
                    None => "The person approved the plan. Carry it out now, step by step.".into(),
                };
                *lock(&self.shared.plan) = Some(changed.unwrap_or(plan));
                // A yes to a plan that left us planning would mean nothing.
                let mode = if mode == PermissionMode::Plan { PermissionMode::Default } else { mode };
                if !self.shared.set_mode(mode) {
                    // The yes holds. In a mode nobody may use, each change is asked about instead.
                    self.shared.set_mode(PermissionMode::Default);
                }
                Ok(ToolOutput::text(said))
            }
            Some(PlanAnswer::Revise { feedback }) => {
                let said = feedback.filter(|text| !text.trim().is_empty());
                let said = said.map(|text| format!(" They said: {text}")).unwrap_or_default();
                failed(&format!("The person did not approve the plan. Change it and show it again.{said}"))
            }
        }
    }

    async fn run_agent(&self, request: AgentRequest) -> Result<ToolOutput, ToolError> {
        match self.me.upgrade() {
            Some(host) => host.start_agent(request, None).await,
            None => Err(ToolError::Interrupted("the session has ended".into())),
        }
    }

    async fn load_skill(&self, name: &str, args: &str) -> Result<ToolOutput, ToolError> {
        let skill = match self.shared.skill(name, args, false).await {
            // It looked for one and hears what there is, so nothing went wrong.
            None => {
                let (around, name) = (Arc::clone(&self.shared.parts.surroundings), name.to_owned());
                let text = spawn_blocking(move || around.no_skill(&name)).await.unwrap_or_default();
                let display = Some(json!({"summary": "not found"}));
                return Ok(ToolOutput { display, ..ToolOutput::text(text) });
            }
            Some(Err(problem)) => return Err(ToolError::Failed(problem)),
            Some(Ok(skill)) => skill,
        };
        let (Some(agent), Some(host)) = (&skill.fork, self.me.upgrade()) else {
            self.take_in(name, &skill, false);
            let mut text = skill.text;
            if !skill.files.is_empty() {
                text.push_str(&format!(
                    "\nIt names these files. Read them first: {}",
                    skill.files.join(", ")
                ));
            }
            return Ok(ToolOutput::text(text));
        };
        let request = AgentRequest {
            description: name.into(),
            prompt: skill.text.clone(),
            agent: agent.clone(),
            ..AgentRequest::default()
        };
        host.start_agent(request, Some(skill)).await
    }

    async fn wait_for_tools(&self) -> bool {
        if let Some(text) = self.tools.arrive().await {
            self.deliver(Input::Aside(text));
        }
        self.tools.is_starting()
    }

    fn find_tools(&self, query: &str) -> Vec<ToolSpec> {
        self.tools.find(query)
    }

    fn is_listed(&self, name: &str) -> bool {
        self.tools.specs().iter().any(|spec| spec.name == name)
    }

    fn folder_changed(&self, folder: &Path) {
        // An agent has a shell of its own, which is nobody else's business.
        if self.id.is_none() {
            self.emit(EventBody::FolderChanged { folder: folder.display().to_string() });
        }
    }

    fn background_started(&self, id: &str, title: &str) {
        lock(&self.background).insert(id.to_owned(), title.to_owned());
        self.emit(EventBody::BackgroundStarted { id: id.into(), title: title.into(), late: false });
    }

    fn background_left(&self, id: &str, title: &str) {
        lock(&self.background).insert(id.to_owned(), title.to_owned());
        self.emit(EventBody::BackgroundStarted { id: id.into(), title: title.into(), late: true });
    }

    fn outlives_the_answer(&self) -> bool {
        self.shared.attended
    }

    fn background_event(&self, id: &str, note: String, ended: bool) {
        self.hear_background(id, note, ended.then_some(None), Input::Note);
    }

    fn background_ended(&self, id: &str, note: String, code: Option<i32>) {
        self.hear_background(id, note, Some(code), Input::Note);
    }

    async fn sent_to_background(&self, call_id: &str) {
        self.shared.switches.sent_behind(self.id.as_deref(), call_id).await;
    }
}
