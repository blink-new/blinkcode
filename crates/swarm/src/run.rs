//! The run of a swarm: one loop that takes orders of the person, sees agents come to rest, and
//! asks [`next`](crate::next) what may start. It is the only place that changes the state, and it
//! does so only by recording a step.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use blinkcode_api::Tool;
use blinkcode_protocol::{
    Effort, Swarm, SwarmOrder, SwarmPlan, SwarmStep, SwarmTask, TurnOutcome,
    report::{Check, FileCount, Review},
    swarm::{Attempt, PauseReason, REPAIRS, SwarmNote, SwarmOptions, SwarmPhase, TaskState},
};
use tokio::{
    sync::{Notify, mpsc},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Claim, Crew, Hire, Home, Judgement, LAST_START, Next, Place, Ran, Role, Words, attempt_after, blocked,
    crew::Done,
    guess,
    home::{name_of_home, with_room},
    judge,
    landing::{Landing, Try, listed, on_disk},
    next,
    places::{Pace, places},
    tidy,
    tools::{Findings, Land, Note, Proposal, ProposePlan, ReportFindings, Slot, forbidden},
    words,
};

/// Copies that belong to no task.
const RESULT: &str = "result";
const READERS: &str = "readers";
const REVIEW: &str = "review";
/// So many agents may fail one after the other before it looks like trouble of all of them.
const FAILURES: usize = 3;
/// Agents that are stopped end their commands within this time.
const TIME_TO_END: Duration = Duration::from_secs(10);
/// Model calls of a lead or a worker for one try.
const STEPS: u32 = 100;
/// The look at the whole. What it finds it finds by then.
const STEPS_TO_LOOK: u32 = 10;

/// What holds for every swarm of a session, unless the person says otherwise.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The folder that the homes of swarms are made in.
    pub homes: PathBuf,
    /// Begins the name of each home.
    pub session: String,
    pub cwd: PathBuf,
    pub lead: String,
    pub worker: String,
    pub writers: u32,
    pub readers: u32,
    pub budget_usd: f64,
}

impl Settings {
    /// As many that write as this computer can take, eight that read, three dollars.
    pub fn new(homes: PathBuf, session: String, cwd: PathBuf, lead: String, worker: String) -> Self {
        Self { homes, session, cwd, lead, worker, writers: places(), readers: 8, budget_usd: 3.0 }
    }
}

/// Takes orders until `orders` is closed. `earlier` is the last swarm of the session file, when a
/// session is gone on with. Ends every agent when it is dropped.
pub async fn run(
    crew: Arc<dyn Crew>,
    settings: Settings,
    earlier: Option<Swarm>,
    mut orders: mpsc::UnboundedReceiver<SwarmOrder>,
) {
    let settings_root = settings.cwd.clone();
    let (board, mut notes) = mpsc::unbounded_channel();
    let mut run = Run {
        crew,
        settings,
        state: earlier,
        home: None,
        jobs: JoinSet::new(),
        board,
        at_work: BTreeMap::new(),
        preparing: BTreeSet::new(),
        resting: BTreeMap::new(),
        workers: BTreeMap::new(),
        said: BTreeMap::new(),
        stopping: BTreeSet::new(),
        to_land: VecDeque::new(),
        alone: BTreeSet::new(),
        landing: None,
        is_closing: false,
        is_starting: false,
        proved: None,
        failures: 0,
        planning: CancellationToken::new(),
        root: settings_root,
        has_purse: false,
        heard: Arc::new(Notify::new()),
        is_warm: false,
        landed: BTreeMap::new(),
        pace: Pace::default(),
    };
    run.pick_up();
    loop {
        tokio::select! {
            order = orders.recv() => match order {
                Some(order) => run.order(order).await,
                None => return,
            },
            Some(note) = notes.recv() => run.noted(note),
            Some(job) = run.jobs.join_next() => match job {
                Ok(job) => run.ended(job).await,
                // Never in a release, where a panic ends the program and the next start picks this up.
                Err(_) => run.pause(PauseReason::Trouble, "Something broke inside Blink Code.".into()),
            },
            () = run.heard.notified(), if !run.is_warm => run.is_warm = true,
        }
        run.advance();
    }
}

struct Run {
    crew: Arc<dyn Crew>,
    settings: Settings,
    state: Option<Swarm>,
    home: Option<Arc<Home>>,
    jobs: JoinSet<Job>,
    board: mpsc::UnboundedSender<SwarmNote>,
    /// Tasks somebody works on or lands now, each with what stops it.
    at_work: BTreeMap<String, CancellationToken>,
    /// Tasks whose copy is being made.
    preparing: BTreeSet<String>,
    /// Workers that were interrupted and can go on.
    resting: BTreeMap<String, String>,
    /// The last worker of each task in this process.
    workers: BTreeMap<String, String>,
    /// Words of the person for a task nobody works on yet.
    said: BTreeMap<String, Vec<String>>,
    /// Tasks the person stopped, until their work has come to rest.
    stopping: BTreeSet<String>,
    to_land: VecDeque<(String, String)>,
    /// Those of them whose check needs a port that was taken. They land when nobody else is at work.
    alone: BTreeSet<String>,
    landing: Option<String>,
    /// The review or the last check runs.
    is_closing: bool,
    /// The home is being made.
    is_starting: bool,
    /// How the check of the whole came out on the result as it is now.
    proved: Option<Check>,
    failures: usize,
    planning: CancellationToken,
    /// The root of the project, once somebody planned.
    root: PathBuf,
    /// This process has opened a purse for the swarm.
    has_purse: bool,
    heard: Arc<Notify>,
    /// The first worker's answer has begun, so the beginning they share is in the cache.
    is_warm: bool,
    /// Where the last worker of each task says that its part is done.
    landed: BTreeMap<String, Slot<String>>,
    /// Fewer places than the plan has, when a provider can't take so many.
    pace: Pace,
}

/// What ran beside the loop, once it has ended.
enum Job {
    Planned {
        done: Done,
        slot: Slot<Proposal>,
    },
    Made {
        plan: Box<SwarmPlan>,
        made: Result<crate::Made, String>,
    },
    Copied {
        task: String,
        attempt: Attempt,
        begun: bool,
        /// With the files its worker is shown.
        made: Result<Vec<PathBuf>, String>,
    },
    Worked {
        task: String,
        done: Done,
    },
    Tried {
        task: String,
        report: String,
        end: Landing,
    },
    /// The check of the whole ran, and the whole change was read from the disk.
    Looked {
        ran: Option<Result<Ran, String>>,
        patch: Result<String, String>,
    },
    Reviewed {
        ran: Option<Ran>,
        done: Done,
        slot: Slot<Findings>,
    },
    Proved {
        ran: Result<Ran, String>,
    },
}

impl Run {
    fn record(&mut self, step: SwarmStep) {
        let event = self.crew.record(step);
        Swarm::follow(&mut self.state, &event);
    }

    fn phase(&self) -> Option<SwarmPhase> {
        self.state.as_ref().map(|state| state.phase)
    }

    /// Whatever ran when the program ended rests now, until the person says to go on. Work that
    /// was finished and waited for its check needs no worker any more.
    fn pick_up(&mut self) {
        let Some(state) = &self.state else { return };
        let in_state = |wanted: TaskState| -> Vec<String> {
            state.tasks().filter(|(_, now)| now.state == wanted).map(|(task, _)| task.name.clone()).collect()
        };
        let (working, checking) = (in_state(TaskState::Working), in_state(TaskState::Checking));
        match state.phase {
            SwarmPhase::Planning => {
                self.record(SwarmStep::NoPlan {
                    reason: "The program ended before there was a plan.".into(),
                });
            }
            SwarmPhase::Running | SwarmPhase::Reviewing => {
                self.pause(PauseReason::Trouble, "The program ended while it ran. Nothing is lost.".into());
            }
            _ => {}
        }
        for task in working {
            self.record(SwarmStep::TaskRested { task });
        }
        self.to_land.extend(checking.into_iter().map(|task| (task, String::new())));
    }

    async fn order(&mut self, order: SwarmOrder) {
        match order {
            SwarmOrder::Plan { job, options } => self.plan(job, options).await,
            SwarmOrder::Start { plan } => self.start(plan),
            SwarmOrder::Dismiss => self.dismiss(),
            SwarmOrder::Tell { task, text } => self.tell(&task, &text),
            SwarmOrder::Stop { task: Some(task) } => self.stop(&task),
            SwarmOrder::Stop { task: None } => self.stop_all(),
            SwarmOrder::GoOn { budget_usd } => self.go_on(budget_usd).await,
            SwarmOrder::Apply => self.apply().await,
            SwarmOrder::Discard { sure } => self.discard(sure).await,
        }
    }

    async fn plan(&mut self, job: String, options: SwarmOptions) {
        match self.phase() {
            Some(SwarmPhase::Planning) => return self.refuse("The lead is still working on the last plan."),
            Some(SwarmPhase::Proposed) if self.is_starting => return self.refuse("The swarm is starting."),
            Some(SwarmPhase::Proposed) => self.record(SwarmStep::Dismissed),
            Some(SwarmPhase::Gone | SwarmPhase::Applied) | None => {}
            Some(_) => {
                return self.refuse("There is a swarm already. Take its result or throw it away first.");
            }
        }
        if job.trim().is_empty() {
            return self.refuse("Say what the swarm should do.");
        }
        // Every part is proved by a command. Without one there is nothing to plan or to pay for.
        if let Some(why) = self.crew.forbids("true") {
            return self.crew.refuse(format!(
                "A swarm proves each part with a command, and this session can't run any: {why}"
            ));
        }
        let wanted = |name: Option<String>, usual: &str| match name {
            Some(name) => self.crew.model(&name),
            None => Ok(usual.to_owned()),
        };
        let models = wanted(options.lead, &self.settings.lead)
            .and_then(|lead| Ok((lead, wanted(options.worker, &self.settings.worker)?)));
        let (lead, worker) = match models {
            Ok(models) => models,
            Err(why) => return self.crew.refuse(why),
        };
        if let Some(name) = [&lead, &worker].into_iter().find(|name| self.crew.price(name).is_none()) {
            return self.crew.refuse(format!(
                "The price of {name} isn't known, so the limit of a swarm can't be kept. Choose a model with a price."
            ));
        }
        let frame = SwarmPlan {
            job: job.trim().to_owned(),
            check: options.check,
            lead,
            worker,
            writers: options.workers.unwrap_or(self.settings.writers),
            readers: self.settings.readers,
            budget_usd: options.budget_usd.unwrap_or(self.settings.budget_usd),
            without_review: options.without_review,
            ..SwarmPlan::default()
        };
        if !(frame.budget_usd.is_finite() && frame.budget_usd > 0.0) {
            return self.refuse("The limit in dollars must be above zero.");
        }
        let cwd = self.settings.cwd.clone();
        let root = tokio::task::spawn_blocking(move || Home::root_of(&cwd)).await;
        let root = match root.unwrap_or_else(|_| Err("The project could not be read.".into())) {
            Ok(root) => root,
            Err(why) => return self.crew.refuse(why),
        };
        self.home = None;
        self.crew.open_purse(frame.budget_usd, 0.0);
        self.has_purse = true;
        let (slot, stop) = (Slot::new(), CancellationToken::new());
        let crew = Arc::clone(&self.crew);
        let tool = ProposePlan::new(
            frame.clone(),
            root.clone(),
            Box::new(move |command| crew.forbids(command)),
            slot.clone(),
            stop.clone(),
        );
        let hired = self.crew.hire(Hire {
            role: Role::Lead,
            title: "lead".into(),
            words: words::for_lead(&frame.job, frame.check.as_deref(), &root, frame.writers),
            shows: Vec::new(),
            model: frame.lead.clone(),
            effort: None,
            steps: STEPS,
            last_word: None,
            place: None,
            tools: vec![Arc::new(tool)],
            more: Vec::new(),
            heard: None,
            stop: stop.clone(),
        });
        let (agent, work) = match hired {
            Ok(hired) => hired,
            Err(why) => return self.crew.refuse(format!("There is no plan: {why}")),
        };
        self.planning = stop;
        self.root = root;
        let id = self.next_id();
        self.record(SwarmStep::Planning { id, job: frame.job, agent });
        self.jobs.spawn(async move { Job::Planned { done: work.await, slot } });
    }

    /// `s1`, `s2` and so on, for the swarms of a session.
    fn next_id(&self) -> String {
        let last = self.state.as_ref().and_then(|state| state.id.strip_prefix('s')?.parse::<u64>().ok());
        format!("s{}", last.unwrap_or_default() + 1)
    }

    fn planned(&mut self, done: Done, slot: Slot<Proposal>) {
        if self.phase() != Some(SwarmPhase::Planning) {
            return;
        }
        let reason = match slot.take() {
            Some(Proposal::Plan(mut plan)) => {
                guess::guess(&mut plan, |model| self.crew.price(model));
                return self.record(SwarmStep::Proposed { plan });
            }
            Some(Proposal::OneAgent(reason)) => reason,
            None if done.outcome == TurnOutcome::Interrupted => {
                "It was stopped before there was a plan.".into()
            }
            None if done.outcome == TurnOutcome::BudgetLimit => {
                format!("{} There is no plan yet.", no_money(done.error))
            }
            None => match done.error {
                Some(error) => format!("The lead failed: {error}"),
                None => "The lead ended without a plan.".into(),
            },
        };
        self.record(SwarmStep::NoPlan { reason });
    }

    fn dismiss(&mut self) {
        match self.phase() {
            Some(SwarmPhase::Planning) => self.planning.cancel(),
            Some(SwarmPhase::Proposed) if !self.is_starting => self.record(SwarmStep::Dismissed),
            _ => self.refuse("There is no plan to leave."),
        }
    }

    fn start(&mut self, mut plan: SwarmPlan) {
        if self.phase() != Some(SwarmPhase::Proposed) || self.is_starting {
            return self.refuse("There is no plan that waits for a start. Ask for one first.");
        }
        tidy(&mut plan, &self.root);
        let mut faults = match judge(&plan) {
            Judgement::Good => Vec::new(),
            Judgement::OneAgent(reason) => vec![reason],
            Judgement::Faults(faults) => faults,
        };
        faults.extend(forbidden(&plan, &|command| self.crew.forbids(command)));
        for name in [&mut plan.lead, &mut plan.worker] {
            match self.crew.model(name) {
                Ok(full) => *name = full,
                Err(why) => faults.push(why),
            }
        }
        if !faults.is_empty() {
            return self.crew.refuse(format!("The plan can't start like this:\n- {}", faults.join("\n- ")));
        }
        self.limit_to(plan.budget_usd);
        self.is_starting = true;
        let id = self.state.as_ref().map(|state| state.id.clone()).unwrap_or_default();
        let folder = self.settings.homes.join(name_of_home(&self.settings.session, &id));
        let cwd = self.settings.cwd.clone();
        self.jobs.spawn(async move {
            let make = move || Home::make(&folder, &cwd).map_err(|why| with_room(&folder, why));
            let made = tokio::task::spawn_blocking(make).await;
            Job::Made {
                plan: Box::new(plan),
                made: made.unwrap_or_else(|_| Err("The copies could not be made.".into())),
            }
        });
    }

    fn made(&mut self, plan: SwarmPlan, made: Result<crate::Made, String>) {
        self.is_starting = false;
        match made {
            Ok(made) => {
                let home = made.home.folder().display().to_string();
                self.home = Some(Arc::new(made.home));
                self.forget_the_last();
                self.record(SwarmStep::Started { plan, home, base: made.base, left_out: made.left_out });
            }
            Err(why) => {
                self.crew.refuse(format!("The swarm could not start, and nothing was changed: {why}"))
            }
        }
    }

    fn forget_the_last(&mut self) {
        self.workers.clear();
        self.resting.clear();
        self.said.clear();
        self.stopping.clear();
        self.to_land.clear();
        self.alone.clear();
        self.proved = None;
        self.failures = 0;
        self.is_warm = false;
        self.landed.clear();
    }

    /// Starts whatever can start now. Called after everything that happens.
    fn advance(&mut self) {
        let Some(state) = &mut self.state else { return };
        state.usd = self.crew.spent().max(state.usd);
        // Landing costs nothing, so finished work lands also when the money is used up.
        let may_land = match state.phase {
            SwarmPhase::Running => true,
            SwarmPhase::Paused => matches!(state.paused, Some((PauseReason::Budget, _))),
            _ => false,
        };
        if may_land {
            self.land_next();
        }
        let lands_alone = self.landing.as_ref().is_some_and(|task| self.alone.contains(task));
        if self.phase() != Some(SwarmPhase::Running) || self.is_closing || lands_alone || self.home.is_none()
        {
            return;
        }
        let Some(mut state) = self.state.clone() else { return };
        for name in &self.preparing {
            if let Some(at) = state.position(name) {
                state.progress[at].state = TaskState::Working;
            }
        }
        self.pace.heard(self.crew.refusals(), state.count(TaskState::Working) as u32);
        for places in [&mut state.plan.writers, &mut state.plan.readers] {
            *places = self.pace.hold(*places);
        }
        match next(&state) {
            Next::Work(starts) => {
                for start in starts {
                    // The first one goes ahead alone, until what all of them share is known to
                    // the provider and costs the others less.
                    if !self.is_warm && !(self.at_work.is_empty() && self.preparing.is_empty()) {
                        break;
                    }
                    self.prepare(&state, start.task, start.attempt);
                }
            }
            Next::TooLittleMoney { waiting } => {
                let detail = format!(
                    "${:.2} of ${:.2} is spent. From {:.0}% on nothing new starts, and {} not begun.",
                    state.usd,
                    state.plan.budget_usd,
                    LAST_START * 100.0,
                    if waiting == 1 { "1 task is".into() } else { format!("{waiting} tasks are") }
                );
                self.pause(PauseReason::Budget, detail);
            }
            Next::Done => self.close(&state),
        }
    }

    /// Which copy a try works in. No task has a dot in its name.
    fn copy_of(task: &SwarmTask, attempt: Attempt) -> String {
        match attempt {
            _ if !task.writes() && task.after.is_empty() => READERS.into(),
            Attempt::First | Attempt::SentBack => task.name.clone(),
            Attempt::Fresh => format!("{}.2", task.name),
            Attempt::Lead => format!("{}.3", task.name),
        }
    }

    /// Makes sure that the copy is there. The worker starts once it is.
    fn prepare(&mut self, state: &Swarm, at: usize, attempt: Attempt) {
        let Some(home) = self.home.clone() else { return };
        let task = state.plan.tasks[at].clone();
        let copy = Self::copy_of(&task, attempt);
        let base = state.base.clone();
        self.preparing.insert(task.name.clone());
        self.jobs.spawn(async move {
            let is_shared = copy == READERS;
            let name = task.name.clone();
            let made = on_disk(&home, move |home| {
                let was_there = home.has_copy(&copy);
                if !was_there {
                    let from = if is_shared { base } else { home.result()? };
                    home.copy(&copy, &from)?;
                }
                // Whoever repairs may change all that landed, and needs what the findings name.
                let own: &[String] = if task.name == REPAIRS { &[] } else { &task.files };
                Ok((was_there, home.to_show(&copy, own, &task.reads)?))
            })
            .await;
            let begun = made.as_ref().is_ok_and(|(was_there, _)| *was_there) && !is_shared;
            Job::Copied { task: name, attempt, begun, made: made.map(|(_, shows)| shows) }
        });
    }

    fn copied(&mut self, name: &str, attempt: Attempt, begun: bool, made: Result<Vec<PathBuf>, String>) {
        self.preparing.remove(name);
        if self.phase() != Some(SwarmPhase::Running) {
            return;
        }
        let shows = match made {
            Ok(shows) => shows,
            Err(why) => {
                return self.pause(PauseReason::Trouble, format!("There is no copy for {name}: {why}"));
            }
        };
        let Some((state, home)) = self.state.clone().zip(self.home.clone()) else { return };
        let Some(at) = state.position(name) else { return };
        let (task, now) = (&state.plan.tasks[at], &state.progress[at]);
        if now.state != TaskState::Waiting {
            // It was stopped while its copy was being made.
            return;
        }
        let stop = CancellationToken::new();
        let said = self.said.remove(name).unwrap_or_default();
        let place = Self::place(&home, &Self::copy_of(task, attempt), &task.files);
        let is_lead = attempt == Attempt::Lead || name == REPAIRS;
        let model = if is_lead { &state.plan.lead } else { &state.plan.worker };

        // Whoever knows the work goes on with it, if they are still there.
        let words = match self.resting.remove(name) {
            Some(agent) => Some((agent, words::GO_ON.to_owned())),
            None if attempt == Attempt::SentBack => self.workers.get(name).cloned().map(|agent| {
                let (reason, output) = now.problem.clone().unwrap_or_default();
                (agent, words::sent_back(&reason, &output))
            }),
            None => None,
        };
        let known = words.and_then(|(agent, mut words)| {
            said.iter().for_each(|said| words.push_str(&format!("\n\nThe person says: {said}")));
            Some((agent.clone(), self.crew.go_on(&agent, &words, &stop).ok()?))
        });
        let hired = match known {
            Some(known) => Ok(known),
            None => {
                let problem = now.problem.as_ref();
                let is_shown = !shows.is_empty();
                let hire = Hire {
                    role: if task.writes() { Role::Worker } else { Role::Reader },
                    title: name.to_owned(),
                    words: words::for_worker(&state, task, &place, begun, is_shown, problem, &said),
                    shows,
                    model: model.clone(),
                    // The plan did the thinking. Where that wasn't enough, the lead's model thinks.
                    effort: (!is_lead).then_some(Effort::Low),
                    steps: STEPS,
                    last_word: None,
                    tools: self.tools_of(&home, task, attempt, &place),
                    place: Some(place),
                    more: task.tools.clone(),
                    heard: (!self.is_warm).then(|| Arc::clone(&self.heard)),
                    stop: stop.clone(),
                };
                self.crew.hire(hire)
            }
        };
        let (agent, work) = match hired {
            Ok(hired) => hired,
            Err(why) => return self.pause(PauseReason::Trouble, format!("{name} could not start: {why}")),
        };
        self.workers.insert(name.to_owned(), agent.clone());
        self.at_work.insert(name.to_owned(), stop);
        let task = name.to_owned();
        self.record(SwarmStep::TaskStarted { task: task.clone(), agent, model: model.clone(), attempt });
        self.jobs.spawn(async move { Job::Worked { task, done: work.await } });
    }

    /// What a worker has beyond reading and writing.
    fn tools_of(
        &mut self,
        home: &Arc<Home>,
        task: &SwarmTask,
        attempt: Attempt,
        place: &Place,
    ) -> Vec<Arc<dyn Tool>> {
        let mut tools: Vec<Arc<dyn Tool>> = vec![Arc::new(Note::new(task.name.clone(), self.board.clone()))];
        if let Some(check) = task.check.clone().filter(|_| task.writes()) {
            let slot = Slot::new();
            self.landed.insert(task.name.clone(), slot.clone());
            let (crew, home, copy) = (Arc::clone(&self.crew), Arc::clone(home), Self::copy_of(task, attempt));
            tools.push(Arc::new(Land::new(crew, home, copy, place.clone(), check, slot)));
        }
        tools
    }

    fn place(home: &Home, copy: &str, files: &[String]) -> Place {
        let (root, cwd) = home.place(copy);
        Place { root, cwd, claims: files.iter().filter_map(|file| Claim::parse(file).ok()).collect() }
    }

    fn worked(&mut self, task: String, done: Done) {
        self.at_work.remove(&task);
        if matches!(done.outcome, TurnOutcome::Done | TurnOutcome::TurnLimit) && self.stopping.remove(&task) {
            // It was done at the same moment. The person's word counts.
            return self.stopped(task);
        }
        // Whoever comes to rest was heard, or never will be.
        self.is_warm = true;
        self.pace.went_well(self.crew.refusals());
        let landed = self.landed.get(&task).and_then(Slot::take);
        match done.outcome {
            // A worker at its limit of steps may have done enough. The check knows.
            TurnOutcome::Done | TurnOutcome::TurnLimit => {
                self.failures = 0;
                self.record(SwarmStep::TaskChecking { task: task.clone() });
                // Whoever landed gives a line at most. What it said before was for itself.
                self.to_land.push_back((task, landed.unwrap_or(done.words)));
            }
            TurnOutcome::BudgetLimit => {
                self.rest(task);
                if self.phase() == Some(SwarmPhase::Running) {
                    let detail = format!("{} Everything is kept.", no_money(done.error));
                    self.pause(PauseReason::Budget, detail);
                }
            }
            TurnOutcome::Interrupted if self.stopping.remove(&task) || done.by_person => self.stopped(task),
            // For a pause.
            TurnOutcome::Interrupted => self.rest(task),
            TurnOutcome::Failed if done.needs_person => {
                self.rest(task);
                self.pause(PauseReason::Trouble, for_the_person(done.error));
            }
            TurnOutcome::Failed => {
                self.failures += 1;
                let error = done.error.unwrap_or_else(|| "nobody knows why".into());
                if self.failures >= FAILURES {
                    self.rest(task);
                    self.failures = 0;
                    self.pause(
                        PauseReason::Trouble,
                        format!("{FAILURES} agents failed one after the other: {error}"),
                    );
                } else {
                    self.give_back(task, format!("its agent failed ({error})"), String::new());
                }
            }
        }
    }

    fn rest(&mut self, task: String) {
        self.may_go_on(&task);
        self.record(SwarmStep::TaskRested { task });
    }

    /// By the person. It rests until they say to go on.
    fn stopped(&mut self, task: String) {
        self.may_go_on(&task);
        self.record(SwarmStep::TaskStopped { task });
    }

    /// The same worker takes it up again, with everything it knows.
    fn may_go_on(&mut self, task: &str) {
        if let Some(agent) = self.workers.get(task) {
            self.resting.insert(task.to_owned(), agent.clone());
        }
    }

    /// The next in line tries, or nobody is left.
    fn give_back(&mut self, task: String, reason: String, output: String) {
        self.record(SwarmStep::TaskReturned { task: task.clone(), reason: reason.clone(), output });
        let returned =
            self.state.as_ref().and_then(|state| state.progress_of(&task)).map_or(0, |now| now.returned);
        if attempt_after(returned).is_none() {
            let reason = format!("{returned} tries did not land. At the last one {reason}.");
            self.record(SwarmStep::TaskFailed { task, reason });
        }
    }

    fn land_next(&mut self) {
        if self.landing.is_some() {
            return;
        }
        let Some((state, home)) = self.state.as_ref().zip(self.home.clone()) else { return };
        let is_quiet = self.at_work.is_empty() && self.preparing.is_empty();
        let next = self.to_land.iter().position(|(task, _)| !self.alone.contains(task));
        let next = next.or((is_quiet && !self.to_land.is_empty()).then_some(0));
        let Some((name, report)) = next.and_then(|at| self.to_land.remove(at)) else { return };
        let is_alone = self.alone.contains(&name);
        let Some(at) = state.position(&name) else { return };
        let task = state.plan.tasks[at].clone();
        let copy = Self::copy_of(&task, state.progress[at].attempt);
        let result = Self::place(&home, RESULT, &[]);
        let (crew, stop) = (Arc::clone(&self.crew), CancellationToken::new());
        let has_whole = state.plan.check.is_some();
        self.at_work.insert(name.clone(), stop.clone());
        self.landing = Some(name.clone());
        self.proved = None;
        self.jobs.spawn(async move {
            let attempt = Try {
                home: &home,
                crew: &*crew,
                task: &task,
                copy,
                result,
                has_whole,
                is_alone,
                stop: &stop,
            };
            Job::Tried { end: attempt.land().await, task: name, report }
        });
    }

    fn tried(&mut self, task: String, report: String, end: Landing) {
        self.at_work.remove(&task);
        self.landing = None;
        self.alone.remove(&task);
        match end {
            Landing::Landed { commit, files, check, steers } => {
                if let Some(said) = self.said.remove(&task) {
                    self.crew
                        .say(format!("{task} landed before it could read your words: {}", said.join(" ")));
                }
                self.record(SwarmStep::TaskLanded { task, commit, files, check, report, steers });
            }
            Landing::Returned { reason, output } => self.give_back(task, reason, output),
            Landing::Stopped if self.stopping.remove(&task) => self.stopped(task),
            Landing::PortTaken => {
                self.crew.say(format!(
                    "The check of {task} wanted a port that was taken. It runs once more when nobody else is at \
                     work."
                ));
                self.alone.insert(task.clone());
                self.to_land.push_back((task, report));
            }
            // The work is in its copy, and lands when the swarm goes on.
            Landing::Stopped => self.to_land.push_front((task, report)),
            Landing::Trouble(why) => {
                self.to_land.push_front((task, report));
                self.pause(PauseReason::Trouble, why);
            }
        }
    }

    /// Everything that could land has landed: check the whole, have it reviewed once, repair what
    /// was found, and check again.
    fn close(&mut self, state: &Swarm) {
        if !state.progress.iter().any(|now| now.commit.is_some()) {
            return self.record(SwarmStep::Finished { check: None });
        }
        if state.review.is_none() {
            return self.look(state);
        }
        if !state.findings.is_empty() && state.position(REPAIRS).is_none() {
            self.record(SwarmStep::TaskAdded { task: Self::repairs(state) });
            return self.advance();
        }
        match (state.plan.check.clone(), self.proved.take()) {
            (Some(command), None) => {
                let Some(home) = self.home.clone() else { return };
                let (crew, stop) = (Arc::clone(&self.crew), self.begin_closing());
                self.jobs.spawn(async move {
                    Job::Proved { ran: check_whole(&*crew, &home, &command, &stop).await }
                });
            }
            (_, check) => self.record(SwarmStep::Finished { check }),
        }
    }

    /// What stops the review or the check of the whole.
    fn begin_closing(&mut self) -> CancellationToken {
        self.is_closing = true;
        let stop = CancellationToken::new();
        self.at_work.insert(REVIEW.into(), stop.clone());
        stop
    }

    fn end_closing(&mut self) {
        self.is_closing = false;
        self.at_work.remove(REVIEW);
    }

    /// A task for the lead's model. It may change any file: nobody else is at work by then, and what the
    /// look finds is often what belonged to no part.
    fn repairs(state: &Swarm) -> SwarmTask {
        let landed = state.tasks().filter(|(_, now)| now.commit.is_some()).map(|(task, _)| task);
        let checks: BTreeSet<&str> = landed.filter_map(|task| task.check.as_deref()).collect();
        let all = checks.iter().map(|check| format!("({check})")).collect::<Vec<_>>().join(" && ");
        SwarmTask {
            name: REPAIRS.into(),
            goal: words::repairs(&state.findings),
            files: vec!["**".into()],
            // A finding begins with its place, such as `src/a.rs:7`.
            reads: state.findings.iter().filter_map(|found| Some(found.split_once(':')?.0.into())).collect(),
            check: Some(state.plan.check.clone().unwrap_or(all)),
            ..SwarmTask::default()
        }
    }

    fn look(&mut self, state: &Swarm) {
        let Some(home) = self.home.clone() else { return };
        let (crew, stop) = (Arc::clone(&self.crew), self.begin_closing());
        let (command, base) = (state.plan.check.clone(), state.base.clone());
        self.jobs.spawn(async move {
            let ran = match command {
                Some(command) => Some(check_whole(&*crew, &home, &command, &stop).await),
                None => None,
            };
            let patch = on_disk(&home, move |home| home.patch(&base, &home.result()?)).await;
            Job::Looked { ran, patch }
        });
    }

    fn looked(&mut self, ran: Option<Result<Ran, String>>, patch: Result<String, String>) {
        self.end_closing();
        if self.phase() != Some(SwarmPhase::Running) {
            return;
        }
        let (ran, patch) = match (ran.transpose(), patch) {
            (Ok(ran), Ok(patch)) => (ran, patch),
            (Err(why), _) | (_, Err(why)) => return self.pause(PauseReason::Trouble, why),
        };
        let Some((state, home)) = self.state.clone().zip(self.home.clone()) else { return };
        if state.plan.without_review {
            let summary = "Nobody has looked at the whole, as you wanted.".into();
            return self.conclude(ran, false, Findings { summary, list: Vec::new() });
        }
        let stop = self.begin_closing();
        let slot = Slot::new();
        let check = state.plan.check.clone().zip(ran.clone());
        let check = check.map(|(command, ran)| (command, ran.exit_code, ran.output));
        let hired = self.crew.hire(Hire {
            role: Role::Reviewer,
            title: REVIEW.into(),
            words: words::for_reviewer(&state, &patch, check.as_ref()),
            shows: Vec::new(),
            model: state.plan.lead.clone(),
            effort: None,
            steps: STEPS_TO_LOOK,
            last_word: Some(words::LAST_LOOK.into()),
            place: Some(Self::place(&home, RESULT, &[])),
            tools: vec![Arc::new(ReportFindings::new(slot.clone(), stop.clone()))],
            more: Vec::new(),
            heard: None,
            stop,
        });
        match hired {
            Ok((agent, work)) => {
                self.record(SwarmStep::Reviewing { agent });
                self.jobs.spawn(async move { Job::Reviewed { ran, done: work.await, slot } });
            }
            Err(why) => {
                self.end_closing();
                self.pause(PauseReason::Trouble, format!("The review could not start: {why}"));
            }
        }
    }

    fn reviewed(&mut self, ran: Option<Ran>, done: Done, slot: Slot<Findings>) {
        self.end_closing();
        if self.phase() != Some(SwarmPhase::Reviewing) {
            // Stopped in the middle. When the swarm goes on, the review starts again.
            return;
        }
        let found = slot.take();
        if found.is_none() && done.outcome == TurnOutcome::BudgetLimit {
            let detail = format!("{} The review isn't done.", no_money(done.error));
            return self.pause(PauseReason::Budget, detail);
        }
        if found.is_none() && done.needs_person {
            return self.pause(PauseReason::Trouble, for_the_person(done.error));
        }
        // One that looked for so long and has nothing to show found nothing.
        let is_over = done.outcome == TurnOutcome::TurnLimit;
        let is_reviewed = found.is_some() || is_over;
        let found = found.unwrap_or_else(|| {
            if is_over {
                let summary = format!("Nothing found in {STEPS_TO_LOOK} steps.");
                return Findings { summary, list: Vec::new() };
            }
            let why = done.error.unwrap_or_else(|| "the reviewer ended without a result".into());
            Findings { summary: format!("Nobody has reviewed it: {why}."), list: Vec::new() }
        });
        self.conclude(ran, is_reviewed, found);
    }

    /// What was found becomes work, and so does a check of the whole that fails.
    fn conclude(&mut self, ran: Option<Ran>, is_reviewed: bool, found: Findings) {
        let Findings { summary, mut list } = found;
        let command = self.state.as_ref().and_then(|state| state.plan.check.clone()).unwrap_or_default();
        self.proved = ran.map(|ran| Self::check_of(&command, &ran));
        if let Some(check) = self.proved.as_ref().filter(|check| check.exit_code != 0) {
            list.push(format!(
                "The check of the whole, `{command}`, ends with exit code {}.",
                check.exit_code
            ));
        }
        let review = Review { passed: is_reviewed && list.is_empty(), summary };
        self.record(SwarmStep::Reviewed { review, findings: list });
    }

    fn proved(&mut self, ran: Result<Ran, String>) {
        self.end_closing();
        if self.phase() != Some(SwarmPhase::Running) {
            return;
        }
        match ran {
            Ok(ran) => {
                let command =
                    self.state.as_ref().and_then(|state| state.plan.check.clone()).unwrap_or_default();
                self.record(SwarmStep::Finished { check: Some(Self::check_of(&command, &ran)) });
            }
            Err(why) => self.pause(PauseReason::Trouble, why),
        }
    }

    /// One that was stopped has no exit code of its own, and never counts as passed.
    fn check_of(command: &str, ran: &Ran) -> Check {
        Check {
            command: command.to_owned(),
            exit_code: ran.exit_code.unwrap_or(-1),
            summary: None,
            duration_ms: None,
        }
    }

    async fn ended(&mut self, job: Job) {
        match job {
            Job::Planned { done, slot } => self.planned(done, slot),
            Job::Made { plan, made } => self.made(*plan, made),
            Job::Copied { task, attempt, begun, made } => self.copied(&task, attempt, begun, made),
            Job::Worked { task, done } => self.worked(task, done),
            Job::Tried { task, report, end } => self.tried(task, report, end),
            Job::Looked { ran, patch } => self.looked(ran, patch),
            Job::Reviewed { ran, done, slot } => self.reviewed(ran, done, slot),
            Job::Proved { ran } => self.proved(ran),
        }
    }

    /// Something for the board. Those at work read it before their next step.
    fn noted(&mut self, note: SwarmNote) {
        let Some(state) = &self.state else { return };
        if !state.is_open() || state.notes.iter().any(|known| known.text == note.text) {
            return;
        }
        let words = words::new_note(&note);
        for name in
            self.at_work.keys().filter(|name| **name != note.task && self.landing.as_ref() != Some(*name))
        {
            if let Some(agent) = self.workers.get(name) {
                self.crew.tell(agent, Words::Note(words.clone()));
            }
        }
        self.record(SwarmStep::Noted { note });
    }

    fn tell(&mut self, name: &str, text: &str) {
        let Some(state) = self.state.as_ref().filter(|state| state.is_open() && !state.progress.is_empty())
        else {
            return self.refuse("There is no swarm to speak to.");
        };
        let names: Vec<String> = match name {
            "all" => state.plan.tasks.iter().map(|task| task.name.clone()).collect(),
            name => vec![name.to_owned()],
        };
        for name in names {
            let Some(now) = self.state.as_ref().and_then(|state| state.progress_of(&name)) else {
                let all: Vec<&str> = self
                    .state
                    .iter()
                    .flat_map(|state| &state.plan.tasks)
                    .map(|task| task.name.as_str())
                    .collect();
                return self.crew.refuse(format!("No task is named {name}. There are: {}.", all.join(", ")));
            };
            match now.state {
                TaskState::Working if self.at_work.contains_key(&name) => {
                    if let Some(agent) = self.workers.get(&name) {
                        self.crew.tell(agent, Words::Person(text.to_owned()));
                    }
                }
                TaskState::Landed => {
                    self.crew.refuse(format!("{name} has landed already, so nobody works on it any more."));
                }
                // Whoever starts on it, or goes on with it, reads them first.
                _ => self.said.entry(name).or_default().push(text.to_owned()),
            }
        }
    }

    fn stop(&mut self, name: &str) {
        let Some(now) = self.state.as_ref().and_then(|state| state.progress_of(name)) else {
            return self.crew.refuse(format!("There is no task {name} to stop."));
        };
        let is_over = matches!(now.state, TaskState::Landed | TaskState::Failed | TaskState::Stopped);
        if is_over {
            return self.crew.refuse(format!("{name} doesn't run any more."));
        }
        if let Some(stop) = self.at_work.get(name) {
            self.stopping.insert(name.to_owned());
            stop.cancel();
            return;
        }
        self.to_land.retain(|(task, _)| task != name);
        self.alone.remove(name);
        self.record(SwarmStep::TaskStopped { task: name.to_owned() });
    }

    fn stop_all(&mut self) {
        match self.phase() {
            Some(SwarmPhase::Planning) => self.planning.cancel(),
            Some(SwarmPhase::Running | SwarmPhase::Reviewing) => {
                self.pause(PauseReason::Person, "You stopped it. Everything is kept.".into());
                self.at_work.values().for_each(CancellationToken::cancel);
            }
            // The money ran out and some still finish a step, or it is paused already.
            Some(SwarmPhase::Paused) if !self.at_work.is_empty() => {
                self.at_work.values().for_each(CancellationToken::cancel);
            }
            _ => self.refuse("No swarm is running."),
        }
    }

    fn pause(&mut self, reason: PauseReason, detail: String) {
        if matches!(self.phase(), Some(SwarmPhase::Running | SwarmPhase::Reviewing)) {
            self.record(SwarmStep::Paused { reason, detail });
        }
    }

    async fn go_on(&mut self, budget_usd: Option<f64>) {
        let Some(state) = self.state.clone() else { return self.refuse("There is no swarm to go on with.") };
        let stopped: Vec<String> = state
            .tasks()
            .filter(|(_, now)| now.state == TaskState::Stopped)
            .map(|(task, _)| task.name.clone())
            .collect();
        let may = match state.phase {
            SwarmPhase::Paused => true,
            SwarmPhase::Finished => !stopped.is_empty(),
            _ => false,
        };
        if !may {
            return self.refuse("There is nothing to go on with.");
        }
        let limit = budget_usd.unwrap_or(state.plan.budget_usd);
        let spent = self.crew.spent().max(state.usd);
        // Another limit, of the session or the day, may have room again without more for this one.
        let is_full = self.crew.is_at_limit() || spent >= LAST_START * state.plan.budget_usd;
        let needs_more = is_full && matches!(state.paused, Some((PauseReason::Budget, _)));
        if !limit.is_finite() || limit <= spent || needs_more && limit <= state.plan.budget_usd {
            return self.crew.refuse(format!(
                "${spent:.2} of ${:.2} is spent. Name a higher limit to go on: {}",
                state.plan.budget_usd,
                self.in_shell(&format!("--go-on --budget {:.0}", (state.plan.budget_usd * 2.0).ceil()))
            ));
        }
        if let Err(why) = self.open_home(&state).await {
            return self.crew.refuse(format!("The swarm can't go on: {why}"));
        }
        self.limit_to(limit);
        for task in stopped {
            self.record(SwarmStep::TaskRested { task });
        }
        self.record(SwarmStep::WentOn { budget_usd: limit });
    }

    /// From now on nothing is paid above this. After a new start of the program there is no purse
    /// yet, and what the swarm has cost before counts.
    fn limit_to(&mut self, limit_usd: f64) {
        if self.has_purse {
            return self.crew.raise_limit(limit_usd);
        }
        self.crew.open_purse(limit_usd, self.state.as_ref().map_or(0.0, |state| state.usd));
        self.has_purse = true;
    }

    /// Opens the copies again after the program was started anew. What had landed but wasn't
    /// written down any more is written down now, so that nobody does it again.
    async fn open_home(&mut self, state: &Swarm) -> Result<(), String> {
        if self.home.is_some() {
            return Ok(());
        }
        let (folder, cwd, base) = (PathBuf::from(&state.home), self.settings.cwd.clone(), state.base.clone());
        let opened = tokio::task::spawn_blocking(move || {
            let home = Home::open(&folder, &cwd)?;
            let landed = home.landed(&base)?;
            let landed = landed.into_iter().map(|(copy, commit)| {
                let files = home.count(&format!("{commit}^"), &commit)?;
                Ok((copy, commit, files))
            });
            let landed = landed.collect::<Result<Vec<(String, String, FileCount)>, String>>()?;
            Ok::<_, String>((home, landed))
        });
        let (home, landed) = opened.await.unwrap_or_else(|_| Err("its folder could not be read".into()))?;
        self.home = Some(Arc::new(home));
        for (copy, commit, files) in landed {
            let task = copy.split('.').next().unwrap_or_default().to_owned();
            let Some(at) = state.position(&task) else { continue };
            if state.progress[at].state == TaskState::Landed {
                continue;
            }
            self.to_land.retain(|(waiting, _)| *waiting != task);
            let command = state.plan.tasks[at].check.clone();
            let check =
                command.map(|command| Check { command, exit_code: 0, summary: None, duration_ms: None });
            let report = String::new();
            let steers = Vec::new();
            self.record(SwarmStep::TaskLanded { task, commit: Some(commit), files, check, report, steers });
        }
        Ok(())
    }

    async fn apply(&mut self) {
        let Some(state) = self.state.clone() else { return self.refuse("There is no result to take.") };
        if !matches!(state.phase, SwarmPhase::Finished | SwarmPhase::Paused) {
            return self.refuse(match state.phase {
                SwarmPhase::Applied => "The result is in your folder already.",
                SwarmPhase::Running | SwarmPhase::Reviewing => {
                    "The swarm is still running. Wait for its end, or stop it first."
                }
                _ => "There is no result to take.",
            });
        }
        if !self.at_work.is_empty() || !self.preparing.is_empty() {
            return self.refuse("Some workers still finish a step. Try again in a moment.");
        }
        if let Err(why) = self.open_home(&state).await {
            return self.crew.refuse(format!("The result can't be read: {why}"));
        }
        let Some(home) = self.home.clone() else { return };
        let look = || {
            let base = state.base.clone();
            on_disk(&home, move |home| home.delivery(&base))
        };
        let delivery = match look().await {
            Ok(delivery) => delivery,
            Err(why) => return self.crew.refuse(format!("The result can't be read: {why}")),
        };
        let place = home.place(RESULT).0.display().to_string();
        if !delivery.conflicts.is_empty() {
            let reason = format!(
                "These files changed in your folder since the swarm started, so nothing was written. Put yours aside and try again, or join them by hand: the result is in {place}."
            );
            return self.record(SwarmStep::NotApplied { reason, files: delivery.conflicts });
        }
        if !delivery.links.is_empty() {
            let reason = format!(
                "The result makes or changes links, which can't be undone, so nothing was written. It is in {place}."
            );
            return self.record(SwarmStep::NotApplied { reason, files: delivery.links });
        }
        if let Err(kept) = self.crew.may_deliver(&delivery.files).await {
            let reason = format!("{} Nothing was written. The result is in {place}.", kept.reason);
            return self.record(SwarmStep::NotApplied { reason, files: kept.files });
        }
        // Somebody may have thought about that for a while, with the folder open in an editor.
        if look().await.as_ref() != Ok(&delivery) {
            let reason = "Your folder changed meanwhile, so nothing was written. Try again.".into();
            return self.record(SwarmStep::NotApplied { reason, files: Vec::new() });
        }
        let written = delivery.files.iter().map(|file| file.name.clone());
        let files: Vec<String> = written.chain(delivery.there).collect();
        self.record(SwarmStep::Applying);
        if let Err(why) = self.crew.deliver(delivery.files).await {
            return self.record(SwarmStep::NotApplied { reason: why, files: Vec::new() });
        }
        self.record(SwarmStep::Applied { files });
        let (left, ignored) = (self.unlanded(&home).await, self.ignored(&home).await);
        if left.is_empty() && ignored.is_empty() {
            return self.remove(home).await;
        }
        home.mark_applied();
        let folder = home.folder().join("copies").display().to_string();
        if !left.is_empty() {
            let left = left.join(", ");
            self.crew.say(format!(
                "Work that didn't land is kept in {folder}: {left}. This deletes it: {}",
                self.in_shell("--discard")
            ));
        }
        if !ignored.is_empty() {
            self.crew.say(format!(
                "Workers made files that Git ignores, so they didn't come along: {}. They are kept in {folder}. \
                 This deletes them: {}",
                listed(&ignored),
                self.in_shell("--discard")
            ));
        }
    }

    /// Files in the copies that Git ignores and that nothing makes again, such as `a/results/report.db`.
    async fn ignored(&self, home: &Arc<Home>) -> Vec<String> {
        let copies = self.copies();
        let look = move |home: &Home| {
            let of = |copy: &String| {
                let found =
                    if home.has_copy(copy) { home.ignored(copy).unwrap_or_default() } else { Vec::new() };
                found.into_iter().map(|name| format!("{copy}/{name}")).collect::<Vec<_>>()
            };
            Ok(copies.iter().flat_map(of).collect())
        };
        on_disk(home, look).await.unwrap_or_default()
    }

    /// The copies that a worker may have worked in, whatever became of the work.
    fn copies(&self) -> Vec<String> {
        let tasks = self.state.iter().flat_map(|state| state.tasks()).filter(|(task, _)| task.writes());
        let tries = [Attempt::First, Attempt::Fresh, Attempt::Lead];
        tasks.flat_map(|(task, _)| tries.map(|attempt| Self::copy_of(task, attempt))).collect()
    }

    /// Work in the copies of tasks that didn't land, such as `orders (3 files)`.
    async fn unlanded(&self, home: &Arc<Home>) -> Vec<String> {
        let Some(state) = &self.state else { return Vec::new() };
        let copies: Vec<String> = state
            .tasks()
            .filter(|(task, now)| task.writes() && now.state != TaskState::Landed)
            .flat_map(|(task, _)| {
                [Attempt::First, Attempt::Fresh, Attempt::Lead].map(|attempt| Self::copy_of(task, attempt))
            })
            .collect();
        let found = on_disk(home, move |home| Ok(home.unlanded(copies))).await.unwrap_or_default();
        found
            .into_iter()
            .map(|(copy, files)| format!("{copy} ({files} {})", if files == 1 { "file" } else { "files" }))
            .collect()
    }

    async fn discard(&mut self, sure: bool) {
        let Some(state) = self.state.clone() else { return self.refuse("There is no swarm to throw away.") };
        match state.phase {
            SwarmPhase::Planning | SwarmPhase::Proposed => return self.dismiss(),
            SwarmPhase::Gone => return self.refuse("There is no swarm to throw away."),
            _ => {}
        }
        if self.home.is_none() && !PathBuf::from(&state.home).exists() {
            return self.record(SwarmStep::Discarded);
        }
        if let Err(why) = self.open_home(&state).await {
            return self.crew.refuse(format!("Its folder {} can't be read: {why}", state.home));
        }
        let Some(home) = self.home.clone() else { return };
        if !sure {
            let mut what = Vec::new();
            let landed: u64 = state
                .progress
                .iter()
                .filter(|now| now.commit.is_some())
                .map(|now| now.files.changed + now.files.created + now.files.deleted)
                .sum();
            if landed > 0 && state.phase != SwarmPhase::Applied {
                what.push(format!("the result ({landed} changes to files)"));
            }
            what.extend(self.unlanded(&home).await);
            let ignored = self.ignored(&home).await;
            if !ignored.is_empty() {
                what.push(format!("files that Git ignores: {}", listed(&ignored)));
            }
            if !what.is_empty() {
                return self.record(SwarmStep::WouldLose { what });
            }
        }
        self.at_work.values().for_each(CancellationToken::cancel);
        // Each ends in order and takes its commands along, so none writes into a copy that is being deleted.
        let all_end = async { while self.jobs.join_next().await.is_some() {} };
        tokio::time::timeout(TIME_TO_END, all_end).await.ok();
        // Dropping their work ends the agents.
        self.jobs.shutdown().await;
        self.at_work.clear();
        self.preparing.clear();
        self.landing = None;
        self.end_closing();
        self.forget_the_last();
        // In this order a program that ends in between can be asked again.
        self.remove(home).await;
        self.record(SwarmStep::Discarded);
    }

    async fn remove(&mut self, home: Arc<Home>) {
        self.home = None;
        if let Err(why) = on_disk(&home, Home::remove).await {
            self.crew.say(why);
        }
    }

    fn in_shell(&self, order: &str) -> String {
        in_shell(order, &self.settings.session)
    }

    fn refuse(&self, why: &str) {
        self.crew.refuse(why.to_owned());
    }
}

/// How a person gives an order from their shell, which is the one way that works for everybody. The screen has none yet.
pub fn in_shell(order: &str, session: &str) -> String {
    format!("blinkcode swarm {order} --resume {session}")
}

/// Runs the check of the whole on the result, and leaves nothing of it behind.
async fn check_whole(
    crew: &dyn Crew,
    home: &Arc<Home>,
    command: &str,
    stop: &CancellationToken,
) -> Result<Ran, String> {
    let ran = crew.run(command, &Run::place(home, RESULT, &[]), stop).await;
    on_disk(home, Home::undo).await?;
    ran.map_err(|why| format!("The check of the whole, `{command}`, can't run: {why}"))
}

/// What became of a swarm, in one line: what landed, what didn't and why, and what it cost.
pub fn summary(state: &Swarm) -> String {
    let landed = state.count(TaskState::Landed);
    let mut text = format!("{landed} of {} landed", state.plan.tasks.len());
    if !state.unrepaired().is_empty() {
        text.insert_str(0, "Not finished: ");
    }
    let named = |wanted: TaskState| -> Vec<String> {
        state.tasks().filter(|(_, now)| now.state == wanted).map(|(task, _)| task.name.clone()).collect()
    };
    for (names, what) in [(named(TaskState::Failed), "failed"), (named(TaskState::Stopped), "stopped")] {
        if !names.is_empty() {
            text.push_str(&format!(", {what}: {}", listed(&names)));
        }
    }
    let blocked: Vec<String> = blocked(state).iter().map(|(task, _)| task.name.clone()).collect();
    if !blocked.is_empty() {
        text.push_str(&format!(", never started: {}", listed(&blocked)));
    }
    if let Some(check) = &state.check {
        let how = if check.exit_code == 0 { "passes".into() } else { format!("fails ({})", check.exit_code) };
        text.push_str(&format!(" · `{}` {how}", check.command));
    }
    text.push_str(&format!(" · ${:.2}", state.usd));
    text
}

/// What went wrong is nobody's fault, so nobody loses a try by it.
fn for_the_person(error: Option<String>) -> String {
    let error = error.unwrap_or_else(|| "Your provider wants you to do something first.".into());
    format!("{error} Everything is kept.")
}

/// Which limit an agent met. More than one can hold: the swarm's, the session's, one for the day.
fn no_money(said: Option<String>) -> String {
    said.unwrap_or_else(|| "A limit on spending is reached.".into())
}
