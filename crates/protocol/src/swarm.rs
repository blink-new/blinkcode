//! One large job done by several agents side by side: the plan a person says yes to, every step
//! that follows, and what the person can ask for meanwhile.
//!
//! The steps are events of the session, so [`Swarm`] can be rebuilt from the session file at any
//! time. The program that runs the swarm and the screen that shows it both read this one value.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    Event, EventBody,
    report::{Check, FileCount, Review},
};

/// How a job is split. The person sees it, can change it, and nothing starts before their yes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SwarmPlan {
    /// The person's own words.
    pub job: String,
    pub tasks: Vec<SwarmTask>,
    /// The command that proves the finished whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    /// The model that plans, reviews, and takes over what a worker could not do.
    pub lead: String,
    /// The model of the workers.
    pub worker: String,
    /// How many tasks that write, and how many that only read, run at the same time.
    pub writers: u32,
    pub readers: u32,
    /// The limit for everything together: planning, workers, retries and the review.
    pub budget_usd: f64,
    /// Nobody looks at the whole at the end. The checks still run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub without_review: bool,
    /// The parts are one change over and over, which a script could make.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alike: bool,
    /// A guess, from least to most. Absent when a price isn't known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub likely_usd: Option<(f64, f64)>,
    /// What this plan and one agent alone would take. Absent when a price isn't known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<SwarmEstimate>,
}

/// The same job done both ways, worked out from the plan before anything starts. Rough: it is there
/// to choose between the two, not to promise either.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SwarmEstimate {
    pub swarm_seconds: f64,
    pub alone_seconds: f64,
    pub swarm_usd: f64,
    pub alone_usd: f64,
}

impl SwarmEstimate {
    /// Clearly, and not by a little: at least a third of the time is saved.
    pub fn is_sooner(&self) -> bool {
        self.swarm_seconds * 3.0 <= self.alone_seconds * 2.0
    }

    /// What a person has to know to choose between a swarm and one agent.
    pub fn advice(&self) -> String {
        let (swarm, alone) = (in_words(self.swarm_seconds), in_words(self.alone_seconds));
        let price = times(self.swarm_usd / self.alone_usd.max(1e-9));
        let begin = if self.is_sooner() {
            format!("The swarm probably takes {swarm}, and one agent alone {alone}")
        } else {
            format!("One agent does this about as soon: it probably takes {alone}, and the swarm {swarm}")
        };
        format!("{begin}. The swarm costs about {price} (${:.2} and ${:.2}).", self.swarm_usd, self.alone_usd)
    }
}

fn times(share: f64) -> String {
    match share {
        share if share < 0.75 => format!("{:.0}% of the price", share * 100.0),
        share if share < 1.5 => "the same".into(),
        share => format!("{share:.0} times the price"),
    }
}

fn in_words(seconds: f64) -> String {
    match (seconds / 60.0).round() {
        minutes if minutes < 1.0 => "less than a minute".into(),
        1.0 => "about a minute".into(),
        minutes => format!("about {minutes:.0} minutes"),
    }
}

/// One part of the job, for one agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmTask {
    /// Short and unique, such as `orders`. The agent is called by it.
    pub name: String,
    pub goal: String,
    /// The files it alone may change, from the project's folder: paths, or patterns such as
    /// `src/orders/**`. Without any it only reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Files of others it has to see, such as the type it uses. They are shown to it at the start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<String>,
    /// How many lines it will write or change, as far as the lead can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    /// The command that proves it. Only a task that reads can do without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    /// Tasks that must have landed before it starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// Tools it needs beyond those every worker has, such as `mcp__github__get_issue`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    /// Removing or skipping tests is part of the task. Otherwise work that does it can't land.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub may_remove_tests: bool,
}

impl SwarmTask {
    pub fn writes(&self) -> bool {
        !self.files.is_empty()
    }
}

/// What the person sets when they ask for a plan. What is absent gets the default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwarmOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workers: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub without_review: bool,
}

/// What a person asks of a swarm. No tool of a model leads here: only a front end sends these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "order", rename_all = "snake_case")]
pub enum SwarmOrder {
    /// Read the project and propose a plan. Changes nothing.
    Plan {
        job: String,
        #[serde(default)]
        options: SwarmOptions,
    },
    /// Yes to this plan, as the person saw it and perhaps changed it.
    Start { plan: SwarmPlan },
    /// No to the plan.
    Dismiss,
    /// Words for the worker of one task, read before its next step.
    Tell { task: String, text: String },
    /// Stop one task, or all of them. What landed stays, and so do the copies.
    Stop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<String>,
    },
    /// Go on after a pause, a stop or a restart of the program, perhaps with another limit.
    GoOn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        budget_usd: Option<f64>,
    },
    /// Put the result into the person's folder.
    Apply,
    /// Throw the result away. When work would be lost and `sure` is false, it only says what.
    Discard {
        #[serde(default)]
        sure: bool,
    },
}

/// Who tries a task. Each gets one try, in this order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attempt {
    #[default]
    First,
    /// The same worker, with what went wrong.
    SentBack,
    /// Another worker that starts over, with a copy as the result is now.
    Fresh,
    /// The same on the lead's model.
    Lead,
}

/// Something a worker found out that saves the others time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmNote {
    /// The task whose worker wrote it.
    pub task: String,
    pub kind: NoteKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    /// Such as "the tests need `REDIS_URL`".
    Fact,
    /// Such as "a fake clock breaks the retries".
    DeadEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    /// The limit in dollars is reached.
    Budget,
    /// The person stopped it.
    Person,
    /// Something outside is missing, such as space on the disk.
    Trouble,
}

/// What happened, one step at a time. A step is recorded once it is true, never before.
///
/// It is one line together with its [`Event`], so no field here may be called `seq`, `at`,
/// `agent_id` or `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum SwarmStep {
    /// The lead reads the project.
    Planning {
        id: String,
        job: String,
        agent: String,
    },
    /// Waits for the person's yes.
    Proposed {
        plan: SwarmPlan,
    },
    /// It can't be split into two parts that can be checked apart, or no plan came of it. One
    /// agent can do the job instead.
    NoPlan {
        reason: String,
    },
    /// The person said no to the plan.
    Dismissed,
    Started {
        plan: SwarmPlan,
        /// The folder that holds the copies. Outside the project.
        home: String,
        /// The project as it was, uncommitted changes included, as a commit in `home`.
        base: String,
        /// Files of the project that the copies don't have, and why.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        left_out: Vec<String>,
    },
    TaskStarted {
        task: String,
        agent: String,
        model: String,
        attempt: Attempt,
    },
    /// The worker is done. Its work is brought onto the result and checked there.
    TaskChecking {
        task: String,
    },
    /// It did not land. The next in line tries.
    TaskReturned {
        task: String,
        reason: String,
        output: String,
    },
    TaskLanded {
        task: String,
        /// The commit in `home`. Absent when nothing had to change, or it only read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
        files: FileCount,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        check: Option<Check>,
        /// The worker's last words.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        report: String,
        /// Files it changed that decide what its own check runs. That check proves nothing then, and
        /// only the one of the whole counts.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        steers: Vec<String>,
    },
    TaskFailed {
        task: String,
        reason: String,
    },
    TaskStopped {
        task: String,
    },
    /// Its worker rests before the end: the limit, a pause, or the program ended. It goes on in
    /// the same copy, and this counts as no try.
    TaskRested {
        task: String,
    },
    Noted {
        note: SwarmNote,
    },
    Paused {
        reason: PauseReason,
        detail: String,
    },
    WentOn {
        budget_usd: f64,
    },
    /// Everything that could land has landed. A fresh agent reads the whole change.
    Reviewing {
        agent: String,
    },
    Reviewed {
        review: Review,
        /// What has to be repaired. Empty as well when nobody could review it, which
        /// `review.passed` tells.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        findings: Vec<String>,
    },
    /// Repairs what the review or the last check found.
    TaskAdded {
        task: SwarmTask,
    },
    /// Nothing is left to do. The result waits for the person.
    Finished {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        check: Option<Check>,
    },
    /// Discarding now would lose this.
    WouldLose {
        what: Vec<String>,
    },
    /// The result is about to be written into the person's folder. An undo goes back to here.
    Applying,
    /// The result is in the person's folder.
    Applied {
        files: Vec<String>,
    },
    /// It is not, because these files changed there since the start. Nothing was written.
    NotApplied {
        reason: String,
        files: Vec<String>,
    },
    Discarded,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwarmPhase {
    #[default]
    Planning,
    Proposed,
    Running,
    Paused,
    Reviewing,
    /// The result waits for `Apply` or `Discard`.
    Finished,
    Applied,
    /// There was no plan, the person said no to it, or the result was thrown away.
    Gone,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// For a place, or for tasks it comes after.
    #[default]
    Waiting,
    Working,
    Checking,
    Landed,
    Failed,
    Stopped,
}

/// Where one task stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TaskProgress {
    pub state: TaskState,
    /// Who works on it, or did last.
    pub agent: Option<String>,
    pub model: String,
    pub attempt: Attempt,
    /// Tries that did not land.
    pub returned: u32,
    /// Why the last one didn't, with what the check printed.
    pub problem: Option<(String, String)>,
    pub files: FileCount,
    pub commit: Option<String>,
    pub check: Option<Check>,
    pub report: String,
    /// Files it changed that decide what its own check runs.
    pub steers: Vec<String>,
    /// Everybody who worked on it, together.
    pub usd: f64,
}

/// A swarm as its steps tell it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Swarm {
    pub id: String,
    pub phase: SwarmPhase,
    pub plan: SwarmPlan,
    pub home: String,
    pub base: String,
    pub left_out: Vec<String>,
    /// One for each task of the plan, in its order.
    pub progress: Vec<TaskProgress>,
    pub notes: Vec<SwarmNote>,
    pub paused: Option<(PauseReason, String)>,
    pub review: Option<Review>,
    /// What the review wants repaired.
    pub findings: Vec<String>,
    /// The check of the finished whole.
    pub check: Option<Check>,
    /// What every call of it cost. Calls without a known price are counted in `unpriced`.
    pub usd: f64,
    pub unpriced: u64,
    /// The agents of this swarm. The lead and the reviewer have no task.
    agents: BTreeMap<String, Option<usize>>,
}

/// The one task that is not part of the plan: it repairs what the review found.
pub const REPAIRS: &str = "repairs";

impl Swarm {
    /// What the look or the check of the whole found and nobody could repair. Empty while somebody
    /// may still do it.
    pub fn unrepaired(&self) -> &[String] {
        let is_over = |now: &TaskProgress| matches!(now.state, TaskState::Failed | TaskState::Stopped);
        if self.progress_of(REPAIRS).is_some_and(is_over) { &self.findings } else { &[] }
    }

    /// The last swarm of a session.
    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a Event>) -> Option<Self> {
        let mut swarm = None;
        for event in events {
            Self::follow(&mut swarm, event);
        }
        swarm
    }

    /// Takes in the next event of the session. A new plan takes the place of the last swarm.
    pub fn follow(swarm: &mut Option<Self>, event: &Event) {
        if let EventBody::Swarm(SwarmStep::Planning { .. }) = event.body {
            *swarm = Some(Self::default());
        }
        if let Some(swarm) = swarm {
            swarm.event(event);
        }
    }

    fn event(&mut self, event: &Event) {
        match &event.body {
            EventBody::Swarm(step) => self.step(step),
            EventBody::UsageUpdated { cost, .. } => {
                let Some(task) = event.agent_id.as_ref().and_then(|id| self.agents.get(id)) else { return };
                let Some(cost) = cost else {
                    self.unpriced += 1;
                    return;
                };
                self.usd += cost.usd;
                if let Some(progress) = task.and_then(|task| self.progress.get_mut(task)) {
                    progress.usd += cost.usd;
                }
            }
            _ => {}
        }
    }

    fn step(&mut self, step: &SwarmStep) {
        match step {
            SwarmStep::Planning { id, job, agent } => {
                self.id.clone_from(id);
                self.plan.job.clone_from(job);
                self.agents.insert(agent.clone(), None);
            }
            SwarmStep::Proposed { plan } => {
                self.plan.clone_from(plan);
                self.phase = SwarmPhase::Proposed;
            }
            SwarmStep::NoPlan { .. } | SwarmStep::Dismissed | SwarmStep::Discarded => {
                self.phase = SwarmPhase::Gone;
            }
            SwarmStep::Started { plan, home, base, left_out } => {
                self.plan.clone_from(plan);
                self.progress = vec![TaskProgress::default(); plan.tasks.len()];
                self.home.clone_from(home);
                self.base.clone_from(base);
                self.left_out.clone_from(left_out);
                self.phase = SwarmPhase::Running;
            }
            SwarmStep::Paused { reason, detail } => {
                self.paused = Some((*reason, detail.clone()));
                self.phase = SwarmPhase::Paused;
            }
            SwarmStep::WentOn { budget_usd } => {
                self.plan.budget_usd = *budget_usd;
                self.paused = None;
                self.phase = SwarmPhase::Running;
            }
            SwarmStep::Noted { note } => self.notes.push(note.clone()),
            SwarmStep::Reviewing { agent } => {
                self.agents.insert(agent.clone(), None);
                self.phase = SwarmPhase::Reviewing;
            }
            SwarmStep::Reviewed { review, findings } => {
                self.review = Some(review.clone());
                self.findings.clone_from(findings);
                self.phase = SwarmPhase::Running;
            }
            SwarmStep::TaskAdded { task } => {
                self.plan.tasks.push(task.clone());
                self.progress.push(TaskProgress::default());
            }
            SwarmStep::Finished { check } => {
                self.check.clone_from(check);
                self.phase = SwarmPhase::Finished;
            }
            SwarmStep::Applied { .. } => self.phase = SwarmPhase::Applied,
            SwarmStep::Applying | SwarmStep::WouldLose { .. } | SwarmStep::NotApplied { .. } => {}
            SwarmStep::TaskStarted { task, .. }
            | SwarmStep::TaskChecking { task }
            | SwarmStep::TaskReturned { task, .. }
            | SwarmStep::TaskLanded { task, .. }
            | SwarmStep::TaskFailed { task, .. }
            | SwarmStep::TaskStopped { task }
            | SwarmStep::TaskRested { task } => {
                if let Some(at) = self.position(task) {
                    self.task_step(at, step);
                }
            }
        }
    }

    fn task_step(&mut self, at: usize, step: &SwarmStep) {
        let progress = &mut self.progress[at];
        match step {
            SwarmStep::TaskStarted { agent, model, attempt, .. } => {
                progress.state = TaskState::Working;
                progress.agent = Some(agent.clone());
                progress.model.clone_from(model);
                progress.attempt = *attempt;
                self.agents.insert(agent.clone(), Some(at));
            }
            SwarmStep::TaskChecking { .. } => progress.state = TaskState::Checking,
            SwarmStep::TaskReturned { reason, output, .. } => {
                progress.state = TaskState::Waiting;
                progress.returned += 1;
                progress.problem = Some((reason.clone(), output.clone()));
            }
            SwarmStep::TaskLanded { commit, files, check, report, steers, .. } => {
                progress.state = TaskState::Landed;
                progress.commit.clone_from(commit);
                progress.files = *files;
                progress.check.clone_from(check);
                progress.report.clone_from(report);
                progress.steers.clone_from(steers);
            }
            SwarmStep::TaskFailed { reason, .. } => {
                progress.state = TaskState::Failed;
                let output = progress.problem.take().map(|(_, output)| output).unwrap_or_default();
                progress.problem = Some((reason.clone(), output));
            }
            SwarmStep::TaskStopped { .. } => progress.state = TaskState::Stopped,
            SwarmStep::TaskRested { .. } => progress.state = TaskState::Waiting,
            _ => {}
        }
    }

    /// Where the task with this name stands.
    pub fn progress_of(&self, task: &str) -> Option<&TaskProgress> {
        self.progress.get(self.position(task)?)
    }

    pub fn position(&self, task: &str) -> Option<usize> {
        self.plan.tasks.iter().position(|known| known.name == task)
    }

    /// The tasks with where each stands, in the order of the plan.
    pub fn tasks(&self) -> impl Iterator<Item = (&SwarmTask, &TaskProgress)> {
        self.plan.tasks.iter().zip(&self.progress)
    }

    /// The task an agent works on, or worked on.
    pub fn task_of(&self, agent_id: &str) -> Option<&SwarmTask> {
        self.plan.tasks.get((*self.agents.get(agent_id)?)?)
    }

    pub fn count(&self, state: TaskState) -> usize {
        self.progress.iter().filter(|progress| progress.state == state).count()
    }

    /// Tasks before this one that haven't landed.
    pub fn waits_for<'a>(&self, task: &'a SwarmTask) -> Vec<&'a str> {
        let landed = |name: &str| {
            self.position(name)
                .and_then(|at| self.progress.get(at))
                .is_some_and(|progress| progress.state == TaskState::Landed)
        };
        task.after.iter().map(String::as_str).filter(|name| !landed(name)).collect()
    }

    /// Whether something of it still runs or waits for the person.
    pub fn is_open(&self) -> bool {
        !matches!(self.phase, SwarmPhase::Applied | SwarmPhase::Gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cost, Usage};

    fn task(name: &str, after: &[&str]) -> SwarmTask {
        SwarmTask {
            name: name.into(),
            files: vec![format!("{name}/**")],
            check: Some(format!("test {name}")),
            after: after.iter().map(|name| (*name).to_owned()).collect(),
            ..SwarmTask::default()
        }
    }

    fn event(agent: Option<&str>, body: EventBody) -> Event {
        Event { seq: 1, at: 1, agent_id: agent.map(str::to_owned), body }
    }

    fn cost(agent: &str, usd: f64) -> Event {
        let cost = Some(Cost::reported(usd));
        event(
            Some(agent),
            EventBody::UsageUpdated {
                model: "m".into(),
                provider: None,
                usage: Usage::default(),
                cost,
                context_window: 1,
            },
        )
    }

    fn step(step: SwarmStep) -> Event {
        event(None, EventBody::Swarm(step))
    }

    fn started(task: &str, agent: &str, attempt: Attempt) -> Event {
        step(SwarmStep::TaskStarted {
            task: task.into(),
            agent: agent.into(),
            model: "small".into(),
            attempt,
        })
    }

    fn landed(task: &str) -> Event {
        step(SwarmStep::TaskLanded {
            task: task.into(),
            commit: Some("c1".into()),
            files: FileCount::default(),
            check: None,
            report: String::new(),
            steers: vec![],
        })
    }

    fn a_run() -> Vec<Event> {
        let plan = SwarmPlan {
            tasks: vec![task("a", &[]), task("b", &[]), task("c", &["a", "b"])],
            budget_usd: 3.0,
            ..SwarmPlan::default()
        };
        vec![
            step(SwarmStep::Planning { id: "s1".into(), job: "all".into(), agent: "a1".into() }),
            cost("a1", 0.05),
            step(SwarmStep::Proposed { plan: plan.clone() }),
            step(SwarmStep::Started { plan, home: "/h".into(), base: "b0".into(), left_out: vec![] }),
            started("a", "a2", Attempt::First),
            started("b", "a3", Attempt::First),
            cost("a2", 0.10),
            cost("a3", 0.20),
            cost("a9", 9.0),
            landed("a"),
            step(SwarmStep::TaskReturned {
                task: "b".into(),
                reason: "failed".into(),
                output: "1 != 2".into(),
            }),
            started("b", "a4", Attempt::Fresh),
            cost("a4", 0.40),
        ]
    }

    #[test]
    fn a_step_survives_the_session_file() {
        for event in a_run() {
            let line = serde_json::to_string(&event).unwrap();
            assert!(!line.contains('\n'));
            assert_eq!(serde_json::from_str::<Event>(&line).unwrap(), event);
        }
        let json = serde_json::to_value(landed("a")).unwrap();
        assert_eq!((json["type"].as_str(), json["step"].as_str()), (Some("swarm"), Some("task_landed")));
    }

    #[test]
    fn the_state_follows_from_the_events() {
        let swarm = Swarm::from_events(&a_run()).unwrap();
        assert_eq!(swarm.count(TaskState::Landed), 1);
        assert_eq!(swarm.waits_for(&swarm.plan.tasks[2]), ["b"]);
        let b = &swarm.progress[1];
        assert_eq!((b.state, b.attempt, b.returned), (TaskState::Working, Attempt::Fresh, 1));
        assert_eq!(b.problem.as_ref().unwrap().1, "1 != 2");
        assert_eq!(swarm.task_of("a3").unwrap().name, "b");
        assert!(swarm.task_of("a1").is_none() && swarm.is_open());
    }

    #[test]
    fn money_is_the_sum_of_its_own_agents() {
        let swarm = Swarm::from_events(&a_run()).unwrap();
        assert!((swarm.usd - 0.75).abs() < 1e-9, "the lead counts, and an agent of nobody here doesn't");
        assert!((swarm.progress[1].usd - 0.60).abs() < 1e-9, "both who worked on it");
    }

    #[test]
    fn a_worker_that_rests_uses_up_no_try() {
        let mut events = a_run();
        events.push(step(SwarmStep::Paused { reason: PauseReason::Budget, detail: "spent".into() }));
        events.push(step(SwarmStep::TaskRested { task: "b".into() }));
        events.push(step(SwarmStep::WentOn { budget_usd: 5.0 }));
        let swarm = Swarm::from_events(&events).unwrap();
        let b = &swarm.progress[1];
        assert_eq!((b.state, b.returned, b.agent.as_deref()), (TaskState::Waiting, 1, Some("a4")));
        assert_eq!((swarm.phase, swarm.plan.budget_usd), (SwarmPhase::Running, 5.0));
    }

    #[test]
    fn a_new_plan_takes_the_place_of_the_last() {
        let mut events = a_run();
        events.push(step(SwarmStep::Planning { id: "s2".into(), job: "more".into(), agent: "a7".into() }));
        let swarm = Swarm::from_events(&events).unwrap();
        assert_eq!((swarm.id.as_str(), swarm.usd, swarm.progress.len()), ("s2", 0.0, 0));
    }
}
