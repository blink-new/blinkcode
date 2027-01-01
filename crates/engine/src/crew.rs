//! Agents that work for another agent: started, waited for, spoken to, stopped, and gone on
//! with later.
//!
//! Each has a conversation, model and tools of its own. All share the session's money, rules
//! and questions, and none ever has more rights than the one that started it.

use std::{
    collections::{BTreeMap, BTreeSet},
    mem::take,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use blinkcode_api::{AgentRequest, Isolation, Tool, ToolError, ToolOutput};
use blinkcode_models::estimate_tokens;
use blinkcode_protocol::{Effort, EventBody, Message, Part, PermissionMode, TurnOutcome};
use serde_json::json;
use tokio::{
    sync::{Notify, Semaphore},
    task::spawn_blocking,
};
use tokio_util::sync::CancellationToken;

use crate::{
    EarlierAgent, Limits, MayUse, Surroundings, SystemPrompt,
    agent::{Agent, from_program},
    envelope::CALL_TOOL,
    hooks::Moment,
    host::{AgentHost, Input, Wanted},
    lock,
    place::Place,
    ports::SkillText,
    receipt::short,
    review::{self, REVIEW},
    toolbox::Toolbox,
};

mod again;
mod many;
mod orders;
mod touched;

pub(crate) use again::{ended_with_the_program, nobody_watches};
pub(crate) use touched::Touched;

pub(crate) use orders::Working;

const NOTE: &str = include_str!("agent-note.md");
const COPY_NOTE: &str = "From here on you are an agent with a copy of this conversation, started for one piece of side work. The other one goes on with the main work and reads only your last message. Do what follows and nothing else, don't go on with what was going on above, and report what you did or found in your last message.";
/// The tool that starts agents.
pub(crate) const TASK: &str = "Task";
/// The tool that finds tools of servers.
pub(crate) const SEARCH: &str = "ToolSearch";
/// The tool that shows a plan.
pub(crate) const PLAN: &str = "ExitPlanMode";
/// What models that were trained on patches have in the place of `Edit` and `Write`.
const PATCH: &str = "apply_patch";
/// A task longer than this belongs in a file.
const LONGEST_TASK: usize = 400_000;
/// Agents that a record names, the newest ones.
const MOST_NAMED: usize = 20;
/// What a report may add to the conversation of the one who asked, in characters.
const LONGEST_REPORT: usize = 30_000;
/// What the screen gets of a report, in characters.
const SUMMARY: usize = 2_000;

/// A kind of agent, from a file of the person or built in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentDefinition {
    pub name: String,
    pub description: String,
    /// Takes the place of our own system prompt. Empty keeps ours.
    pub prompt: String,
    /// `None` gives every tool of the one who starts it. An empty list gives none.
    pub tools: Option<Vec<String>>,
    pub without_tools: Vec<String>,
    /// `None` is the model of the one who starts it.
    pub model: Option<String>,
    pub effort: Option<Effort>,
    /// A wish. It never gives more than the one who starts it has.
    pub permission_mode: Option<PermissionMode>,
    pub max_turns: Option<u32>,
    pub background: bool,
    pub worktree: bool,
    /// Leave the project's instruction files out.
    pub without_instructions: bool,
    /// Go on from a copy of the whole conversation of the one who starts it.
    pub continues: bool,
}

impl AgentDefinition {
    /// The kinds that are always there. A definition of the person with the same name wins.
    pub fn built_in() -> Vec<Self> {
        let read_only = ["Read", "Glob", "Grep", "Bash", "BashOutput", "WebFetch", "WebSearch"];
        let read_only = Some(read_only.map(str::to_owned).to_vec());
        vec![
            Self {
                name: "general".into(),
                description: "Does a whole piece of work by itself, with every tool.".into(),
                ..Self::default()
            },
            Self {
                name: "explore".into(),
                description: "Finds things in the code and reports where they are. Changes nothing.".into(),
                prompt:
                    "You find things in a code base, fast. Search with several patterns at once, read only \
                         the parts that matter, and stop when the question is answered. You change nothing. \
                         Report the answer first, then each place as `path:line` with a few words."
                        .into(),
                tools: read_only.clone(),
                permission_mode: Some(PermissionMode::Plan),
                without_instructions: true,
                ..Self::default()
            },
            Self {
                name: "plan".into(),
                description: "Studies the code and writes a plan for a change. Changes nothing.".into(),
                prompt:
                    "You plan a change to a code base before anybody makes it. Read the code it touches and \
                         the tests around it. You change nothing. Report the steps in order, each with its \
                         files, what could go wrong, and how to check the result. Name the choice you made \
                         where there were several, and why."
                        .into(),
                tools: read_only,
                permission_mode: Some(PermissionMode::Plan),
                ..Self::default()
            },
            Self {
                name: "fork".into(),
                description:
                    "Goes on from a copy of this whole conversation. For side work that needs all of it."
                        .into(),
                continues: true,
                ..Self::default()
            },
        ]
    }
}

/// How far a session may go with agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrewLimits {
    /// How many work at the same time. More of them wait for a place.
    pub parallel: usize,
    /// Agents that agents start: 1 means that only the main agent starts any.
    pub depth: u32,
    /// All agents of a session together.
    pub total: u64,
    /// The person is asked before more than this many work at the same time.
    pub ask_above: Option<usize>,
}

impl Default for CrewLimits {
    fn default() -> Self {
        Self { parallel: 16, depth: 2, total: 200, ask_above: None }
    }
}

const KINDS: &str = "Kinds of agents for `subagent_type`:\n";

/// The last list of kinds in a text, as [`Crew::describe`] has written it.
pub(crate) fn kinds_in(text: &str) -> Option<&str> {
    let list = &text[text.rfind(KINDS)?..];
    let kinds = list.split_inclusive('\n').skip(1).take_while(|line| line.starts_with("- "));
    Some(&list[..KINDS.len() + kinds.map(str::len).sum::<usize>()])
}

/// A kind of the person's own wins over ours of the same name, and ours is back when theirs is gone.
fn with_built_in(mut own: Vec<AgentDefinition>) -> Vec<AgentDefinition> {
    for built_in in AgentDefinition::built_in() {
        if !own.iter().any(|own| own.name == built_in.name) {
            own.push(built_in);
        }
    }
    own
}

/// The agents of a session.
pub(crate) struct Crew {
    /// Those of the person can change while the session runs. Whoever is at work keeps what it began with.
    definitions: Mutex<Vec<AgentDefinition>>,
    /// Held while somebody looks for a new list, so that the newest one stays.
    looking: Mutex<()>,
    limits: CrewLimits,
    places: Semaphore,
    /// The number in the name of the last one.
    last: AtomicU64,
    started: AtomicU64,
    /// Those of the program before this one.
    left: Vec<EarlierAgent>,
    /// The session ends, and with it all that work.
    is_ending: AtomicBool,
    /// Told each time one comes to rest.
    rested: Notify,
    members: Mutex<BTreeMap<String, Member>>,
    /// How many at once the person said yes to.
    approved: AtomicUsize,
    /// Held while the person is asked.
    question: tokio::sync::Mutex<()>,
}

/// What an agent is made of.
pub(crate) struct Order {
    pub kind: AgentDefinition,
    pub prompt: String,
    /// A few words for the screen. Empty shows the name of the kind.
    pub title: String,
    /// Wins over the model of the kind.
    pub model: Option<String>,
    /// `None` is the place of the one who gives the order.
    pub place: Option<Place>,
    /// What its conversation begins with, in place of what the session begins with. Empty is
    /// nothing at all.
    pub opening: Option<String>,
    /// More tools than its kind has.
    pub tools: Vec<Arc<dyn Tool>>,
    /// Told when its first answer begins, or when it ends without one.
    pub heard: Option<Arc<Notify>>,
    /// The skill it was started for: what that brings counts for this agent alone.
    pub skill: Option<SkillText>,
    /// Whether it takes one of the places and counts towards the limit of a session.
    pub counted: bool,
    pub stop: CancellationToken,
}

struct Member {
    host: Arc<AgentHost>,
    /// The agent while it rests, and until its work begins.
    resting: Option<Agent>,
    /// From the moment it is asked for something until its report.
    busy: bool,
    /// Nobody waits for it, and how it ended was not told yet.
    owes_report: bool,
    /// What it was asked, to notice the same request again.
    task: String,
    counted: bool,
    stop: CancellationToken,
    stopped_by_person: bool,
    /// The person wants nobody to wait for it.
    behind: CancellationToken,
}

impl Member {
    /// Returns false when it is at work already.
    fn begin(&mut self, stop: CancellationToken) -> bool {
        if self.busy {
            return false;
        }
        self.busy = true;
        self.stop = stop;
        self.stopped_by_person = false;
        self.behind = CancellationToken::new();
        true
    }
}

/// The answer to a call that started an agent nobody waits for.
fn goes_on(text: String) -> ToolOutput {
    let display = json!({"words": "It works in the background.", "summary": "in the background"});
    ToolOutput { display: Some(display), ..ToolOutput::text(text) }
}

/// The result of a call whose agent is done, or was stopped.
fn finished(report: Report) -> ToolOutput {
    let mut display = json!({"words": report.shown});
    if report.outcome == TurnOutcome::Interrupted {
        display["stopped"] = true.into();
    }
    let is_error = !report.ok();
    ToolOutput { is_error, display: Some(display), ..ToolOutput::text(report.text) }
}

/// What came of an agent's work.
struct Report {
    /// For the model that asked.
    text: String,
    /// The same for the person: what came of it, and nothing on how to go on with the agent.
    shown: String,
    outcome: TurnOutcome,
    /// The last answer of the agent, as it is.
    words: String,
    error: Option<String>,
    by_person: bool,
}

impl Report {
    fn ok(&self) -> bool {
        self.outcome == TurnOutcome::Done
    }

    fn failed(text: String) -> Self {
        let error = Some(text.clone());
        let shown = text.clone();
        Self { text, shown, outcome: TurnOutcome::Failed, words: String::new(), error, by_person: false }
    }
}

impl Crew {
    /// `earlier` agents were started before the session was resumed.
    pub fn new(own: Vec<AgentDefinition>, limits: CrewLimits, earlier: u64, left: Vec<EarlierAgent>) -> Self {
        Self {
            definitions: Mutex::new(with_built_in(own)),
            looking: Mutex::default(),
            limits,
            places: Semaphore::new(limits.parallel.max(1)),
            last: AtomicU64::new(earlier),
            left,
            is_ending: AtomicBool::new(false),
            started: AtomicU64::new(0),
            rested: Notify::new(),
            members: Mutex::default(),
            approved: AtomicUsize::new(0),
            question: tokio::sync::Mutex::default(),
        }
    }

    /// Takes over what the person has made, changed and deleted since the last look.
    pub fn look_for_new(&self, around: &dyn Surroundings) {
        let _turn = lock(&self.looking);
        if let Some(own) = around.agents() {
            *lock(&self.definitions) = with_built_in(own);
        }
    }

    /// The kinds of agents, for the model. Each has one line, so that [`kinds_in`] finds the end.
    pub fn describe(&self) -> String {
        let mut text = String::from(KINDS);
        for kind in lock(&self.definitions).iter() {
            let line = format!("- {}: {}", kind.name, kind.description);
            text.push_str(&defang(&line.split_whitespace().collect::<Vec<_>>().join(" ")));
            text.push('\n');
        }
        text
    }

    fn definition(&self, name: Option<&str>) -> Result<AgentDefinition, String> {
        // `general-purpose` is what scripts and models trained on Claude Code write.
        let wanted = match name.map(str::trim).filter(|name| !name.is_empty()) {
            None | Some("general-purpose") => "general",
            Some(name) => name,
        };
        let same = |kind: &&AgentDefinition| kind.name.eq_ignore_ascii_case(wanted);
        let definitions = lock(&self.definitions);
        definitions.iter().find(same).cloned().ok_or_else(|| {
            let names: Vec<&str> = definitions.iter().map(|kind| kind.name.as_str()).collect();
            format!("There is no kind of agent named {wanted}. There are: {}.", names.join(", "))
        })
    }

    /// Whether there is a kind of agent with exactly this name.
    pub fn has(&self, name: &str) -> bool {
        lock(&self.definitions).iter().any(|kind| kind.name == name)
    }

    pub fn is_busy(&self) -> bool {
        lock(&self.members).values().any(|member| member.busy)
    }

    /// Stops one agent, or all with `*`. What they did stays.
    pub fn stop(&self, id: &str) -> bool {
        let mut found = false;
        for (_, member) in lock(&self.members).iter_mut().filter(|(name, _)| id == "*" || *name == id) {
            member.stopped_by_person |= member.busy;
            member.stop.cancel();
            found = true;
        }
        found
    }

    /// Stops all and lets go of them. Each gets a moment to end its commands in order.
    pub async fn end(&self, patience: Duration) {
        self.is_ending.store(true, Ordering::Relaxed);
        let all_rest = async {
            loop {
                let rested = self.rested.notified();
                tokio::pin!(rested);
                rested.as_mut().enable();
                self.stop("*");
                // One that rests may still have to say how it ended.
                if !lock(&self.members).values().any(|member| member.busy || member.owes_report) {
                    return;
                }
                rested.await;
            }
        };
        tokio::time::timeout(patience, all_rest).await.ok();
        self.let_go();
    }

    /// Stops all without waiting. Each holds the session, which holds them, so they have to
    /// be taken out for anything to be freed.
    pub fn let_go(&self) {
        self.stop("*");
        lock(&self.members).clear();
    }

    pub fn send_behind(&self, id: &str) -> bool {
        let members = lock(&self.members);
        let member = members.get(id).filter(|member| member.busy);
        member.map(|member| member.behind.cancel()).is_some()
    }

    /// Until the person sends this agent to the background, by its own id or by that of its call.
    async fn sent_behind(&self, id: &str, by_call: impl Future<Output = ()>) {
        let behind = lock(&self.members).get(id).map(|member| member.behind.clone()).unwrap_or_default();
        tokio::select! {
            () = behind.cancelled() => {}
            () = by_call => {}
        }
    }

    pub fn no_agent(&self, id: &str) -> String {
        let known = lock(&self.members).keys().cloned().collect::<Vec<_>>().join(", ");
        let known =
            if known.is_empty() { "None was started.".into() } else { format!("There are: {known}.") };
        format!("There is no agent {id}. {known}")
    }

    /// Words of the person for one agent. Returns the agent when it rests and has to be
    /// started again to read them.
    fn say(&self, id: &str, text: String) -> Option<Option<Arc<AgentHost>>> {
        let mut members = lock(&self.members);
        let member = members.get_mut(id)?;
        member.host.deliver(Input::Prompt(vec![Part::Text { text }]));
        Some(member.begin(CancellationToken::new()).then(|| Arc::clone(&member.host)))
    }
}

/// How much a mode lets through, from the least to the most.
fn rank(mode: PermissionMode) -> u8 {
    match mode {
        PermissionMode::Plan => 0,
        PermissionMode::DontAsk => 1,
        PermissionMode::Default => 2,
        PermissionMode::AcceptEdits => 3,
        PermissionMode::Auto => 4,
        PermissionMode::Bypass => 5,
    }
}

/// The mode that holds for an agent: its own wish, held to what the one above it has now.
pub(crate) fn held_to(wish: Option<PermissionMode>, above: PermissionMode) -> PermissionMode {
    wish.filter(|wish| rank(*wish) < rank(above)).unwrap_or(above)
}

/// The text without what stands between `<name>` and `</name>`.
fn without_part(text: &str, name: &str) -> String {
    let end = format!("</{name}>");
    match (text.find(&format!("<{name}>\n")), text.rfind(&end)) {
        (Some(from), Some(to)) if from < to => {
            format!("{}{}", text[..from].trim_end(), &text[to + end.len()..])
        }
        _ => text.to_owned(),
    }
}

impl Order {
    /// The same for two orders that ask for the same.
    fn task(&self) -> String {
        format!("{}\n{}\n{:?}", self.kind.name, self.prompt.trim(), self.model)
    }
}

impl AgentHost {
    /// Starts an agent, or goes on with one, for `request` of this agent's model.
    pub(crate) async fn start_agent(
        self: &Arc<Self>,
        request: AgentRequest,
        skill: Option<SkillText>,
    ) -> Result<ToolOutput, ToolError> {
        let failed = ToolError::Failed;
        if request.prompt.trim().is_empty() {
            return Err(failed(
                "The prompt for the agent is empty. It knows only what you write there.".into(),
            ));
        }
        if request.prompt.len() > LONGEST_TASK {
            let size = request.prompt.len();
            return Err(failed(format!(
                "The prompt has {size} bytes, and {LONGEST_TASK} are allowed. Write the \
                                       material to a file and name the file."
            )));
        }
        // In another folder it would do the right work in the wrong place.
        let folder = self.place.cwd.clone();
        if !spawn_blocking(move || folder.is_dir()).await.unwrap_or(false) {
            let folder = self.place.cwd.display();
            return Err(failed(format!(
                "The folder {folder} no longer exists, so no agent can start in it."
            )));
        }
        let id = match &request.resume {
            Some(id) => self.wake_agent(id, &request.prompt, CancellationToken::new()).map_err(failed)?,
            None => self.make_agent(&request, skill).map_err(failed)?,
        };
        let background = request.background || self.is_background(&id);
        if background {
            let (host, name) = (Arc::clone(self), id.clone());
            self.leave_behind(&id, &request.description, async move { host.run_member(&name, None).await });
            let text = format!(
                "Agent {id} works in the background. You are told when it is done. Don't wait for it by asking; go \
                 on with other work, or end your answer."
            );
            return Ok(goes_on(text));
        }
        let turn = lock(&self.turn).clone();
        // It ends with the turn, or with its call, for as long as somebody waits for it.
        let tie = CancellationToken::new();
        let mut work = Box::pin({
            let (host, name, tie) = (Arc::clone(self), id.clone(), tie.clone());
            async move { host.run_member(&name, Some(tie)).await }
        });
        let (switches, call) = (&self.shared.switches, request.call_id.as_str());
        let why = tokio::select! {
            biased;
            report = &mut work => {
                self.tell_finished(&id, &report);
                return Ok(finished(report));
            }
            () = turn.cancelled() => None,
            () = switches.stopped(self.id.as_deref(), call) => None,
            () = self.shared.crew.sent_behind(&id, switches.sent_behind(self.id.as_deref(), call)) => {
                Some("The person sent it to the background, where it goes on.")
            }
            // Nobody has to wait for an agent before they are heard.
            () = self.is_spoken_to() => {
                Some("The person has written to you, so it goes on in the background. Read what they say first.")
            }
        };
        if let Some(why) = why {
            self.leave_behind(&id, &request.description, work);
            return Ok(goes_on(format!(
                "Agent {id} is not done. {why} You are told when it is done. Don't wait for it by asking; go on with \
                 other work, or end your answer."
            )));
        }
        tie.cancel();
        let report = work.await;
        self.tell_finished(&id, &report);
        Ok(finished(report))
    }

    /// Nobody waits for this agent any more. Its report wakes the one who started it.
    fn leave_behind(
        self: &Arc<Self>,
        id: &str,
        about: &str,
        work: impl Future<Output = Report> + Send + 'static,
    ) {
        lock(&self.background).insert(id.to_owned(), format!("agent {id}: {about}"));
        if let Some(member) = lock(&self.shared.crew.members).get_mut(id) {
            member.owes_report = true;
        }
        let (host, id) = (Arc::clone(self), id.to_owned());
        tokio::spawn(async move {
            let report = work.await;
            host.take_report(&id, report);
        });
    }

    /// The order for a skill or command that wants an agent of its own.
    pub(crate) fn order_for(&self, title: &str, skill: SkillText) -> Result<Order, String> {
        let crew = &self.shared.crew;
        let kind = skill.fork.as_ref().and_then(Option::as_deref);
        let kind = match crew.definition(kind) {
            Ok(kind) => kind,
            Err(_) if kind == Some(REVIEW) => {
                review::kind(self.shared.reviewer.clone(), review::STEPS_ON_REQUEST)
            }
            Err(problem) => return Err(problem),
        };
        Ok(Order {
            kind,
            prompt: skill.text.clone(),
            title: title.to_owned(),
            model: None,
            place: None,
            opening: None,
            tools: Vec::new(),
            heard: None,
            skill: Some(skill),
            counted: true,
            stop: lock(&self.turn).clone(),
        })
    }

    pub(crate) fn too_deep(&self) -> String {
        let depth = self.shared.crew.limits.depth;
        format!("Agents may start agents only {depth} deep. Do this part yourself.")
    }

    fn is_background(&self, id: &str) -> bool {
        lock(&self.shared.crew.members).get(id).is_some_and(|member| member.host.always_background)
    }

    fn make_agent(
        self: &Arc<Self>,
        request: &AgentRequest,
        skill: Option<SkillText>,
    ) -> Result<String, String> {
        let crew = &self.shared.crew;
        if self.depth >= crew.limits.depth {
            return Err(self.too_deep());
        }
        let kind = crew.definition(request.agent.as_deref())?;
        let ours = lock(&self.wanted).model.clone();
        let model = self.model_for(&kind, request.model.as_deref(), &ours)?;
        if request.isolation == Isolation::Worktree || kind.worktree {
            return Err(
                "Agents with a copy of the project of their own are not part of this version yet. Start it \
                        without `isolation`, and don't let two agents change the same files."
                    .into(),
            );
        }
        let order = Order {
            kind,
            prompt: request.prompt.clone(),
            title: request.description.trim().to_owned(),
            model: Some(model),
            place: None,
            opening: None,
            tools: Vec::new(),
            heard: None,
            skill,
            counted: true,
            stop: CancellationToken::new(),
        };
        if let Some(id) = self.same_task(&order.task()) {
            return Err(format!("Agent {id} is already doing exactly this. Wait for its report."));
        }
        self.enlist(order)
    }

    /// Makes an agent. It does nothing until it is run.
    fn enlist(self: &Arc<Self>, order: Order) -> Result<String, String> {
        self.enlist_as(order, None)
    }

    /// The same for one of an earlier program, with its name and what it remembers.
    fn enlist_as(
        self: &Arc<Self>,
        order: Order,
        again: Option<(String, Vec<Message>)>,
    ) -> Result<String, String> {
        let crew = &self.shared.crew;
        let task = order.task();
        let Order { kind, prompt: words, title, model, place, opening, tools, heard, skill, counted, stop } =
            order;
        let using = lock(&self.wanted).clone();
        let model = match model {
            Some(name) => self.shared.parts.catalog.find(&name)?,
            None => self.model_for(&kind, None, &using.model)?,
        };
        // The copy is what was sent last, so a provider has all of it in its cache.
        let copy = match (kind.continues, lock(&self.last_request).clone()) {
            (false, _) => None,
            (true, Some(request)) if request.model == model => Some(request),
            (true, Some(_)) => {
                return Err(
                    "An agent with a copy of the conversation uses your model. Leave `model` out.".into()
                );
            }
            (true, None) => return Err("There is no conversation to copy yet.".into()),
        };
        if counted && crew.started.fetch_add(1, Ordering::Relaxed) >= crew.limits.total {
            return Err(format!(
                "This session has started {} agents, which is the limit for all of them together. Do \
                                the rest yourself.",
                crew.limits.total
            ));
        }
        let (id, remembers) = match again {
            Some((id, messages)) => (id, Some(messages)),
            None => (format!("a{}", crew.last.fetch_add(1, Ordering::Relaxed) + 1), None),
        };
        let effort = kind.effort.or(using.effort);
        let own_mode = kind.permission_mode.map(|mode| self.allowed_mode(mode, &kind.name));
        let mut place = place.unwrap_or_else(|| self.place_for(&id));
        if place.cwd == self.shared.cwd {
            // What this one has read, another has not seen.
            place.files = self.shared.parts.files.for_agent(Some(&id));
        }
        let folder = (place.cwd != self.shared.cwd).then(|| place.cwd.display().to_string());
        let purses = self.purses_for(&place);
        let host = AgentHost::make(Arc::clone(&self.shared), |host| {
            host.id = Some(id.clone());
            host.tools =
                if copy.is_some() { self.tools.copy() } else { self.tools_for(&kind, &model) }.with(tools);
            host.place = place;
            host.purses = purses;
            host.heard = Mutex::new(heard);
            host.wanted = Mutex::new(Wanted { model: model.clone(), effort });
            host.parent = Some(Arc::clone(self));
            host.depth = self.depth + 1;
            host.own_mode = own_mode;
            host.always_background = kind.background;
        });
        // What is taken away from the one who starts it is taken away from it too.
        host.borrow_refusals(lock(&self.in_use).denied());
        if let Some(skill) = &skill {
            host.take_in(&title, skill, true);
        }
        let own_words = !kind.prompt.trim().is_empty();
        let prompt = SystemPrompt {
            replace: own_words.then(|| kind.prompt.clone()),
            for_model: None,
            append: std::iter::once(NOTE.to_owned()).chain(self.shared.for_agents.clone()).collect(),
        };
        let opening = opening.map(|own| (!own.trim().is_empty()).then_some(own)).unwrap_or_else(|| {
            let ours = if kind.without_instructions { &self.shared.facts } else { &self.shared.opening };
            // It hears only of what it can use.
            let ours = ours.as_deref().map(|ours| {
                if host.tools.has("Skill") { ours.to_owned() } else { without_part(ours, "skills") }
            });
            let kinds = host.tools.has(TASK).then(|| crew.describe());
            let all: Vec<String> = ours.into_iter().chain(kinds).chain(host.about_folder()).collect();
            (!all.is_empty()).then(|| all.join("\n\n"))
        });
        // What it remembers begins with that already.
        let opening = opening.filter(|_| remembers.is_none());
        let limits = Limits { turns: kind.max_turns, ..Limits::default() };
        let mut parts = vec![Part::Text { text: words.clone() }];
        let mut agent = match copy {
            Some(request) => {
                // Its beginning stays that of the other one, which the provider has in its cache.
                let more = self.shared.for_agents.iter().map(String::as_str);
                let note: Vec<&str> = std::iter::once(COPY_NOTE).chain(more).collect();
                parts.insert(0, Part::Text { text: from_program(&note.join("\n\n")) });
                let mut agent = Agent::new(Arc::clone(&host), request.system.clone(), None, limits);
                agent.go_on_from(request);
                agent
            }
            None => {
                let mut agent = Agent::new(Arc::clone(&host), prompt.text(), opening, limits);
                // Those that work alike share their start, and ask at the same address, where it is in the
                // provider's cache. Agents with a copy of the project begin in another way than ours.
                let shared = &self.shared;
                let mark = match (shared.own_addresses, host.is_apart()) {
                    (true, _) => "-",
                    (false, true) => "-copies/",
                    (false, false) => "/",
                };
                agent.conversation =
                    shared.conversation.as_ref().map(|session| format!("{session}{mark}{id}"));
                agent
            }
        };
        agent.compaction = self.shared.compaction.clone();
        if let Some(messages) = remembers {
            agent.resume(messages, 0);
        }
        host.deliver(Input::Prompt(parts));
        let member = Member {
            host,
            resting: Some(agent),
            busy: true,
            owes_report: false,
            task,
            counted,
            stop: stop.child_token(),
            stopped_by_person: false,
            behind: CancellationToken::new(),
        };
        lock(&crew.members).insert(id.clone(), member);
        let kind = kind.name;
        let name = if title.is_empty() { kind.clone() } else { title };
        self.emit(EventBody::AgentStarted {
            id: id.clone(),
            name,
            model,
            kind: Some(kind),
            folder,
            task: self.shared.masker.mask(&words).into_owned(),
        });
        Ok(id)
    }

    /// The mode an agent's file asks for, or the one that asks about each change when nobody may use
    /// it. A mode the agent above doesn't have is no matter for this: it never gets more than that.
    fn allowed_mode(&self, mode: PermissionMode, agent: &str) -> PermissionMode {
        let Err(reason) = self.shared.parts.permissions.may_use(mode) else { return mode };
        let text = format!("The agent {agent} asks before each change, and not as its file says. {reason}");
        self.emit(EventBody::Notice { text });
        PermissionMode::Default
    }

    /// An agent of ours that works on the same request right now.
    fn same_task(self: &Arc<Self>, task: &str) -> Option<String> {
        let members = lock(&self.shared.crew.members);
        let ours =
            |member: &Member| member.host.parent.as_ref().is_some_and(|parent| Arc::ptr_eq(parent, self));
        let same = members.iter().find(|(_, member)| member.busy && member.task == task && ours(member));
        same.map(|(id, _)| id.clone())
    }

    /// The model an agent gets. One that costs more than ours is used only when the person
    /// chose it, in the agent's file or the settings.
    fn model_for(&self, kind: &AgentDefinition, asked: Option<&str>, ours: &str) -> Result<String, String> {
        let catalog = &self.shared.parts.catalog;
        let named = |name: &str| !name.is_empty() && name != "inherit";
        if let Some(asked) = asked.map(str::trim).filter(|name| named(name)) {
            let model = catalog.find(asked)?;
            let (theirs, own) = (catalog.info(&model).price, catalog.info(ours).price);
            if let (Some(theirs), Some(own)) = (theirs, own)
                && (theirs.output > own.output || theirs.input > own.input)
                && Some(model.as_str()) != kind.model.as_deref()
            {
                return Err(format!(
                    "{model} costs more than the model you use, so an agent can't be started on it \
                                    unless the person names it in the agent's file. Leave `model` out to use yours."
                ));
            }
            return Ok(model);
        }
        match kind.model.as_deref().filter(|name| named(name)).or(self.shared.agent_model.as_deref()) {
            Some(own) => catalog.find(own).map_err(|error| {
                format!("The agent {} names a model that can't be used. {error}", kind.name)
            }),
            None => Ok(ours.to_owned()),
        }
    }

    fn tools_for(&self, kind: &AgentDefinition, model: &str) -> Toolbox {
        let deepest = self.depth + 1 >= self.shared.crew.limits.depth;
        let names = |list: &[String]| -> Vec<String> {
            list.iter().map(|rule| rule.split('(').next().unwrap_or(rule).trim().to_owned()).collect()
        };
        let (only, without) = (kind.tools.as_deref().map(names), names(&kind.without_tools));
        let has = |name: &str| only.iter().flatten().any(|listed| names_tool(listed, name));
        let only_edits = has("Edit") && !has("Write") && !has(PATCH);
        // Who may use tools of servers needs the way to them.
        let has_servers = only.as_ref().is_some_and(|only| only.iter().any(|name| name.starts_with("mcp__")));
        let may_use: MayUse = Arc::new(move |name: &str| {
            // A patch changes and makes files, so it stands for both tools that do.
            let fits = |listed: &String| {
                let stands_for: &[&str] = if name == PATCH { &["Edit", "Write"] } else { &[] };
                names_tool(listed, name) || stands_for.iter().any(|name| names_tool(listed, name))
            };
            // Only the main agent talks with the person about plans.
            name != PLAN
                && !(deepest && name == TASK)
                && (only.as_ref().is_none_or(|only| only.iter().any(fits))
                    || has_servers && [SEARCH, CALL_TOOL].contains(&name))
                && !without.iter().any(fits)
        });
        let info = self.shared.parts.catalog.info(model);
        let servers = self.shared.parts.servers.as_ref();
        let servers = servers.map(|servers| servers.for_agent(&info, Some(Arc::clone(&may_use))));
        let tools = self.tools.part(servers, may_use);
        if only_edits { tools.only_for_edits() } else { tools }
    }

    fn wake_agent(
        self: &Arc<Self>,
        id: &str,
        words: &str,
        stop: CancellationToken,
    ) -> Result<String, String> {
        let mut members = lock(&self.shared.crew.members);
        let Some(member) = members.get_mut(id) else {
            let earlier = &self.shared.crew.left;
            if let Some(earlier) = earlier.iter().find(|earlier| earlier.id == id) {
                drop(members);
                return self.revive(earlier, words, stop);
            }
            let known: BTreeSet<&str> = members
                .keys()
                .map(String::as_str)
                .chain(earlier.iter().map(|earlier| &*earlier.id))
                .collect();
            let known = if known.is_empty() {
                "none".into()
            } else {
                known.into_iter().collect::<Vec<_>>().join(", ")
            };
            return Err(format!(
                "There is no agent {id} to go on with. There are: {known}. Start a new one and tell it what it needs."
            ));
        };
        member.host.deliver(Input::Prompt(vec![Part::Text { text: words.to_owned() }]));
        if !member.begin(stop) {
            return Err(format!("Agent {id} is still at work. It reads your words before its next step."));
        }
        member.host.borrow_refusals(lock(&self.in_use).denied());
        self.emit(EventBody::AgentStarted {
            id: id.to_owned(),
            name: format!("{id}, continued"),
            model: lock(&member.host.wanted).model.clone(),
            task: words.to_owned(),
            kind: None,
            folder: None,
        });
        Ok(id.to_owned())
    }

    /// Lets an agent work until it is done and everything it waits for is done too. It runs as a
    /// task of its own: whatever happens to the one who waits, the agent ends in order and
    /// can be gone on with.
    async fn run_member(self: &Arc<Self>, id: &str, turn: Option<CancellationToken>) -> Report {
        let (host, name) = (Arc::clone(self), id.to_owned());
        let work = tokio::spawn(async move { host.work_of(&name, turn).await });
        work.await.unwrap_or_else(|_| {
            Report::failed(format!(
                "Agent {id} ended with an error inside Blink Code. Its work so far stays."
            ))
        })
    }

    async fn work_of(self: &Arc<Self>, id: &str, turn: Option<CancellationToken>) -> Report {
        let crew = &self.shared.crew;
        let taken = lock(&crew.members).get_mut(id).and_then(|member| {
            Some((member.resting.take()?, Arc::clone(&member.host), member.stop.clone(), member.counted))
        });
        let Some((mut agent, host, stop, counted)) = taken else {
            return Report::failed(format!("Agent {id} is already at work."));
        };
        let calls_before = host.tool_calls.load(Ordering::Relaxed);
        let halt = CancellationToken::new();
        let outcome = {
            let work = self.until_done(&mut agent, &host, counted, &halt);
            tokio::pin!(work);
            tokio::select! {
                // Looked at first: one that waits for a place gets it when the others are stopped,
                // and must not begin then.
                biased;
                () = stopped(&stop, turn.as_ref()) => {
                    // It ends in order: tools clean up, and every call gets its result.
                    halt.cancel();
                    work.await
                }
                outcome = &mut work => outcome,
            }
        };
        host.was_heard();
        let by_person =
            lock(&crew.members).get_mut(id).is_some_and(|member| take(&mut member.stopped_by_person));
        let calls = host.tool_calls.load(Ordering::Relaxed) - calls_before;
        let (touched, folder) = (take(&mut *lock(&agent.host.touched)), agent.host.place.cwd.clone());
        let changes = spawn_blocking(move || touched.each_once(&folder).in_words(&folder)).await;
        let used = used(calls) + &changes.unwrap_or_default();
        let report = self.report(id, &agent, outcome, &used, by_person);
        if let Some(member) = lock(&crew.members).get_mut(id) {
            member.resting = Some(agent);
            member.busy = false;
        }
        crew.rested.notify_waiters();
        report
    }

    fn tell_finished(&self, id: &str, report: &Report) {
        self.tell_end(id, report.outcome, &report.shown);
    }

    fn tell_end(&self, id: &str, outcome: TurnOutcome, words: &str) {
        let (ok, stopped) = (outcome == TurnOutcome::Done, outcome == TurnOutcome::Interrupted);
        let crew = &self.shared.crew;
        let summary: String = words.chars().take(SUMMARY).collect();
        let cut_off = !ok && crew.is_ending.load(Ordering::Relaxed);
        self.emit(EventBody::AgentFinished { id: id.to_owned(), ok, summary, cut_off, stopped });
        if let Some(member) = lock(&crew.members).get_mut(id) {
            member.owes_report = false;
        }
        crew.rested.notify_waiters();
    }

    /// The report of an agent nobody waited for. It is delivered before anybody hears that the
    /// agent is done, so a script that waits for that never ends in between.
    fn take_report(&self, id: &str, report: Report) {
        lock(&self.background).remove(id);
        self.deliver(Input::Note(report.text.clone()));
        self.tell_finished(id, &report);
    }

    async fn until_done(
        self: &Arc<Self>,
        agent: &mut Agent,
        host: &Arc<Self>,
        counted: bool,
        halt: &CancellationToken,
    ) -> TurnOutcome {
        // A place is held only by an agent that works, so a finished one takes none.
        let _place = tokio::select! {
            biased;
            () = halt.cancelled() => return TurnOutcome::Interrupted,
            place = async { if counted { self.shared.crew.places.acquire().await.ok() } else { None } } => place,
        };
        self.tell_start(host, halt).await;
        loop {
            let turn = halt.child_token();
            *lock(&host.turn) = turn.clone();
            let outcome = agent.turn(turn).await;
            agent.say_end();
            if outcome != TurnOutcome::Done || lock(&host.background).is_empty() {
                return outcome;
            }
            // Its own commands and agents still run. Their end wakes it.
            tokio::select! {
                () = halt.cancelled() => return TurnOutcome::Interrupted,
                () = host.wait_for_work() => {}
            }
        }
    }

    async fn tell_start(self: &Arc<Self>, host: &Arc<Self>, cancel: &CancellationToken) {
        if self.shared.hooks.has("SubagentStart") {
            let said = host.hooks(Moment::new("SubagentStart", "", json!({})), cancel).await;
            for text in said.context {
                host.deliver(Input::Aside(format!("From a hook of the person: {text}")));
            }
        }
    }

    /// Agents that this one started and that can be asked more, for a record that takes the place of the
    /// conversation. Without it the model would start new ones for what these know already.
    pub(crate) fn who_can_be_asked(&self) -> Vec<String> {
        if !self.tools.has(TASK) {
            return Vec::new();
        }
        let line = |id: &str, kind: &str, about: &str| format!("{id} ({kind}): {}", short(about));
        let members = lock(&self.shared.crew.members);
        let is_ours = |host: &Self| host.parent.as_ref().is_some_and(|parent| parent.id == self.id);
        // Those of an earlier program belong to the main agent, as far as anybody knows.
        let earlier =
            self.shared.crew.left.iter().filter(|agent| self.id.is_none() && agent.folder.is_none());
        let earlier = earlier.filter(|agent| !members.contains_key(&agent.id));
        let earlier = earlier.filter_map(|agent| Some(line(&agent.id, agent.kind.as_deref()?, &agent.name)));
        let at_rest = members.iter().filter(|(_, member)| !member.busy && member.resting.is_some());
        let at_rest = at_rest.filter(|(_, member)| is_ours(&member.host)).filter_map(|(id, member)| {
            // See `Order::task`.
            let mut lines = member.task.lines();
            let kind = lines.next().filter(|kind| *kind != REVIEW)?;
            Some(line(id, kind, lines.next().unwrap_or_default()))
        });
        let mut all: Vec<String> = earlier.chain(at_rest).collect();
        all.drain(..all.len().saturating_sub(MOST_NAMED));
        all
    }

    /// Who else changed files in this folder, for a question about something that can throw them away.
    pub(crate) fn others_here(&self) -> Option<String> {
        let mut others = Vec::new();
        let mut add = |name: &str, host: &Self| {
            let changed = lock(&host.touched).changed();
            if host.id != self.id && host.place.cwd == self.place.cwd && changed > 0 {
                let files = if changed == 1 { "1 file".to_owned() } else { format!("{changed} files") };
                others.push(format!("{name} ({files})"));
            }
        };
        let mut above = self.parent.as_ref();
        while let Some(host) = above {
            if host.id.is_none() {
                add("the main agent", host);
            }
            above = host.parent.as_ref();
        }
        // One lock at a time: whoever takes them the other way round would wait for ever.
        let members = lock(&self.shared.crew.members);
        let hosts: Vec<_> =
            members.iter().map(|(id, member)| (id.clone(), Arc::clone(&member.host))).collect();
        drop(members);
        hosts.iter().for_each(|(id, host)| add(id, host));
        (!others.is_empty()).then(|| {
            format!(
                "Others changed files in the same folder, and their work can be lost: {}.",
                others.join(", ")
            )
        })
    }

    /// What the one who asked gets to read. The facts come from us and not from the agent.
    fn report(&self, id: &str, agent: &Agent, outcome: TurnOutcome, used: &str, by_person: bool) -> Report {
        let state = match outcome {
            TurnOutcome::Done => "is done",
            TurnOutcome::Interrupted if by_person => "was stopped by the person before it was done",
            TurnOutcome::Interrupted => "was stopped before it was done",
            TurnOutcome::TurnLimit => "reached its limit of steps and is not done",
            TurnOutcome::BudgetLimit => "stopped at the spending limit and is not done",
            TurnOutcome::Failed => "failed",
        };
        let mut text = format!("Agent {id} {state}. {used}");
        let mut shown = match outcome {
            TurnOutcome::Done => String::new(),
            TurnOutcome::Interrupted if by_person => "You stopped it.".into(),
            TurnOutcome::Interrupted => "It was stopped.".into(),
            _ => format!("It {state}."),
        };
        // Of several limits it says which one, and what helps.
        let has_error = matches!(outcome, TurnOutcome::Failed | TurnOutcome::BudgetLimit);
        if let Some(error) = agent.last_error.as_ref().filter(|_| has_error) {
            text.push_str(&format!(" The reason: {error}"));
            shown.push_str(&format!(" {error}"));
        }
        let words = agent.answer();
        if words.trim().is_empty() {
            text.push_str(" It gave no report.");
            if outcome != TurnOutcome::Interrupted {
                shown.push_str(" It gave no report.");
            }
        } else {
            let report = self.fit_report(id, &words);
            text.push_str(&format!("\n\n<agent-report id=\"{id}\">\n{report}\n</agent-report>"));
            shown.push_str(&format!("\n\n{report}"));
        }
        let shown = shown.trim().to_owned();
        let why = if outcome == TurnOutcome::Done { "ask it more" } else { "go on with it" };
        text.push_str(&format!("\n\nTo {why}, call Task with `resume` set to {id}. It remembers its work."));
        let error = agent.last_error.clone().filter(|_| has_error);
        Report { text, shown, outcome, words, error, by_person }
    }

    /// Cuts a very long report in the middle, and takes the meaning out of our own marks in it.
    fn fit_report(&self, id: &str, words: &str) -> String {
        let harmless = defang(words);
        let count = harmless.chars().count();
        if count <= LONGEST_REPORT {
            return harmless;
        }
        let path = self.shared.hooks.scratch().join(format!("report-{id}.md"));
        let saved = std::fs::create_dir_all(self.shared.hooks.scratch())
            .and_then(|()| std::fs::write(&path, &harmless));
        let place = match saved {
            Ok(()) => format!("The whole report is in {}.", path.display()),
            Err(_) => "The whole report is in the session file.".into(),
        };
        let start: String = harmless.chars().take(LONGEST_REPORT * 2 / 3).collect();
        let end: String = harmless.chars().skip(count - LONGEST_REPORT / 3).collect();
        let tokens = estimate_tokens(&harmless);
        format!("{start}\n\n[The middle is left out: the report has about {tokens} tokens. {place}]\n\n{end}")
    }

    /// The person speaks to one agent. One that rests starts again, and reports to whoever
    /// started it.
    pub(crate) fn message_agent(self: &Arc<Self>, id: &str, text: String) {
        if text.len() > LONGEST_TASK {
            let size = text.len();
            let text = format!(
                "Agent {id} did not get your message: it has {size} bytes, and {LONGEST_TASK} are allowed. Write it \
                 to a file and name the file."
            );
            return self.emit(EventBody::Notice { text });
        }
        let words = text.clone();
        match self.shared.crew.say(id, text) {
            None => self.emit(EventBody::Notice { text: self.shared.crew.no_agent(id) }),
            Some(None) => {}
            Some(Some(host)) => {
                let parent = host.parent.clone().unwrap_or_else(|| Arc::clone(self));
                let id = id.to_owned();
                parent.emit(EventBody::AgentStarted {
                    id: id.clone(),
                    name: format!("{id}, continued"),
                    model: lock(&host.wanted).model.clone(),
                    task: words,
                    kind: None,
                    folder: None,
                });
                lock(&parent.background).insert(id.clone(), format!("agent {id}"));
                tokio::spawn(async move {
                    let report = parent.run_member(&id, None).await;
                    parent.take_report(&id, report);
                });
            }
        }
    }

    async fn wait_for_work(&self) {
        while !self.has_work() {
            self.woken.notified().await;
        }
    }
}

/// Whether an entry of a list means this tool. `mcp__server` stands for all tools of that server, and
/// `*` for any letters.
fn names_tool(listed: &str, name: &str) -> bool {
    let Some((first, rest)) = listed.split_once('*') else {
        return name
            .strip_prefix(listed)
            .is_some_and(|rest| rest.is_empty() || listed.starts_with("mcp__") && rest.starts_with("__"));
    };
    let Some(mut left) = name.strip_prefix(first) else { return false };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let last = parts.pop().unwrap_or_default();
    for part in parts {
        let Some(at) = left.find(part) else { return false };
        left = &left[at + part.len()..];
    }
    left.ends_with(last)
}

/// Takes the meaning out of our own marks in a text that others wrote.
pub(crate) fn defang(text: &str) -> String {
    let marks = [
        "program-note",
        "earlier-work",
        "agent-report",
        "environment",
        "instructions",
        "system-reminder",
        "task",
        "change",
        "skill",
        "attached",
    ];
    marks.iter().fold(text.to_owned(), |text, mark| {
        text.replace(&format!("<{mark}"), &format!("‹{mark}"))
            .replace(&format!("</{mark}"), &format!("‹/{mark}"))
    })
}

async fn stopped(stop: &CancellationToken, turn: Option<&CancellationToken>) {
    match turn {
        Some(turn) => tokio::select! {
            () = stop.cancelled() => {}
            () = turn.cancelled() => {}
        },
        None => stop.cancelled().await,
    }
}

/// How much an agent did, in words.
fn used(calls: u64) -> String {
    match calls {
        0 => "It used no tool, so nothing it says was looked up or changed by it.".to_owned(),
        1 => "It made 1 tool call.".to_owned(),
        calls => format!("It made {calls} tool calls."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AGENT-107, AGENT-108
    #[test]
    fn an_agent_never_has_more_rights_than_the_one_above_it() {
        use PermissionMode::{AcceptEdits, Auto, Bypass, Default, Plan};
        assert_eq!(held_to(None, Auto), Auto);
        assert_eq!(held_to(Some(Plan), Bypass), Plan);
        assert_eq!(held_to(Some(Bypass), Plan), Plan);
        assert_eq!(held_to(Some(AcceptEdits), Default), Default);
        assert_eq!(held_to(Some(Default), Auto), Default);
    }

    /// AGENT-117: every way to write a tool takes it away, or gives it.
    #[test]
    fn an_entry_means_the_tools_it_names() {
        for (listed, name, fits) in [
            ("Read", "Read", true),
            ("Read", "ReadMcpResource", false),
            ("*", "Read", true),
            ("mcp__db", "mcp__db__ask", true),
            ("mcp__db", "mcp__dbx__ask", false),
            ("mcp__db__*", "mcp__db__ask", true),
            ("mcp__*__create*", "mcp__git__create_issue", true),
            ("mcp__*__create*", "mcp__git__list", false),
            ("mcp__*_issue", "mcp__git__create_issue", true),
            ("mcp__*ab", "mcp__a", false),
        ] {
            assert_eq!(names_tool(listed, name), fits, "{listed} {name}");
        }
    }

    #[test]
    fn kinds_of_the_person_win_and_names_of_other_tools_work() {
        let own =
            AgentDefinition { name: "explore".into(), description: "Mine.".into(), ..Default::default() };
        let crew = Crew::new(vec![own], CrewLimits::default(), 0, Vec::new());
        assert_eq!(crew.definition(Some("Explore")).unwrap().description, "Mine.");
        assert_eq!(crew.definition(Some("general-purpose")).unwrap().name, "general");
        assert_eq!(crew.definition(None).unwrap().name, "general");
        assert!(crew.definition(Some("wizard")).unwrap_err().contains("explore, general, plan"));
        assert_eq!(crew.describe().matches("- explore:").count(), 1);
    }
}
