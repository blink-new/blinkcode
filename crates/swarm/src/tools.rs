//! The four tools that only agents of a swarm have. Each hands over data: a plan, a note, what a
//! review found, or that a part is done. None of them starts, stops or waits for another agent.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_api::{Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{
    Access, SwarmPlan, SwarmTask, ToolSpec,
    swarm::{NoteKind, SwarmNote},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::{Crew, Home, Judgement, Place, Ran, judge, landing::on_disk, tidy, words};

/// A lead that can't write a plan in this many tries never will.
const TRIES: usize = 5;
/// A note is a sentence or two. More belongs in the report.
const NOTE: usize = 600;

/// Holds what an agent handed over, for whoever waits for it.
pub(crate) struct Slot<T>(Arc<Mutex<Option<T>>>);

impl<T> Slot<T> {
    pub fn new() -> Self {
        Self(Arc::default())
    }

    fn put(&self, value: T) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
    }

    pub fn take(&self) -> Option<T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// What the lead came to.
pub(crate) enum Proposal {
    Plan(SwarmPlan),
    OneAgent(String),
}

type Forbids = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// The plan of the lead. It is looked at by the program right away, so the lead can put right
/// what is wrong before a person sees it.
pub(crate) struct ProposePlan {
    spec: ToolSpec,
    /// Everything of the plan that the lead doesn't decide.
    frame: SwarmPlan,
    project: std::path::PathBuf,
    forbids: Forbids,
    slot: Slot<Proposal>,
    faulty: Mutex<usize>,
    /// Ends the lead's work once the plan is good, which saves a call.
    done: CancellationToken,
}

#[derive(Deserialize)]
struct Proposed {
    #[serde(default)]
    one_agent: Option<String>,
    #[serde(default)]
    check: Option<String>,
    #[serde(default)]
    alike: bool,
    #[serde(default)]
    tasks: Vec<SwarmTask>,
}

impl ProposePlan {
    pub fn new(
        frame: SwarmPlan,
        project: std::path::PathBuf,
        forbids: Forbids,
        slot: Slot<Proposal>,
        done: CancellationToken,
    ) -> Self {
        let names = json!({"type": "array", "items": {"type": "string"}});
        let task = json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "Short and unique: small letters, digits, dashes. Such as `orders`."},
                "goal": {"type": "string", "description": "What must be true at the end, and everything the worker needs to know."},
                "files": {"type": "array", "items": {"type": "string"}, "description": "Every file it may change, from the root of the project: `src/orders/**`, `docs/orders.md`. Empty when it only reads."},
                "reads": {"type": "array", "items": {"type": "string"}, "description": "The few other files its worker has to see. They are shown to it at the start."},
                "lines": {"type": "integer", "description": "About how many lines will be written or changed, tests included."},
                "check": {"type": "string", "description": "The command that proves this part."},
                "after": {"type": "array", "items": {"type": "string"}, "description": "Names of parts that must have landed first."},
                "tools": names,
                "may_remove_tests": {"type": "boolean", "description": "Only when removing tests is part of the job."},
            },
            "required": ["name", "goal"],
        });
        let schema = json!({
            "type": "object",
            "properties": {
                "tasks": {"type": "array", "items": task},
                "check": {"type": "string", "description": "The command that proves the whole."},
                "alike": {"type": "boolean", "description": "True when the parts are the same change over and over, so that a script could make it."},
                "one_agent": {"type": "string", "description": "In place of tasks: why one agent should do this job alone."},
            },
        });
        let spec = ToolSpec {
            name: "ProposePlan".into(),
            description:
                "Hand over the plan: the parts of the job, or the reason why one agent should do it.".into(),
            input_schema: schema,
        };
        Self { spec, frame, project, forbids, slot, faulty: Mutex::new(0), done }
    }

    async fn finish(&self, proposal: Proposal, context: &ToolContext) -> ToolOutput {
        self.slot.put(proposal);
        last_call(&self.done, context).await;
        ToolOutput::text("The person sees it now. Your work is done.")
    }
}

#[async_trait::async_trait]
impl Tool for ProposePlan {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn prepare(&self, input: Value) -> Result<Value, ToolError> {
        Ok(unwrap_text(input, &["tasks"]))
    }

    fn access(&self, _: &Value, _: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        match input["tasks"].as_array().map_or(0, Vec::len) {
            0 => "one agent".into(),
            count => format!("{count} parts"),
        }
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let proposed: Proposed = read(
            input,
            "tasks (each with name, goal, files, reads, lines, check, after), check, alike, one_agent",
        )?;
        let reason =
            proposed.one_agent.map(|reason| reason.trim().to_owned()).filter(|reason| !reason.is_empty());
        if proposed.tasks.is_empty() {
            let reason = reason.unwrap_or_else(|| "It has no parts that can be done apart.".into());
            return Ok(self.finish(Proposal::OneAgent(reason), &context).await);
        }
        let check = self.frame.check.clone().or(proposed.check);
        let (tasks, alike) = (proposed.tasks, proposed.alike);
        let mut plan = SwarmPlan { tasks, check, alike, ..self.frame.clone() };
        tidy(&mut plan, &self.project);
        let mut faults = match judge(&plan) {
            Judgement::OneAgent(reason) => {
                return Ok(self.finish(Proposal::OneAgent(reason), &context).await);
            }
            Judgement::Faults(faults) => faults,
            Judgement::Good => Vec::new(),
        };
        faults.extend(forbidden(&plan, &self.forbids));
        if faults.is_empty() {
            return Ok(self.finish(Proposal::Plan(plan), &context).await);
        }
        let tries = {
            let mut faulty = self.faulty.lock().unwrap_or_else(PoisonError::into_inner);
            *faulty += 1;
            *faulty
        };
        if tries >= TRIES {
            let last = faults.join(" ");
            let reason = format!("No good plan came of {TRIES} tries. {last}");
            return Ok(self.finish(Proposal::OneAgent(reason), &context).await);
        }
        Err(ToolError::Failed(format!(
            "The plan can't start like this:\n- {}\nCorrect it and call ProposePlan again with the whole plan.",
            faults.join("\n- ")
        )))
    }
}

/// Commands of a plan that a rule of the person forbids.
pub(crate) fn forbidden(plan: &SwarmPlan, forbids: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let of_tasks = plan.tasks.iter().filter_map(|task| Some((task.name.as_str(), task.check.as_deref()?)));
    let of_all = plan.check.as_deref().map(|check| ("the whole", check));
    of_tasks
        .chain(of_all)
        .filter_map(|(name, check)| {
            Some(format!("The check of {name}, `{check}`, can't run: {}", forbids(check)?))
        })
        .collect()
}

/// Puts something on the board.
pub(crate) struct Note {
    spec: ToolSpec,
    task: String,
    board: UnboundedSender<SwarmNote>,
}

#[derive(Deserialize)]
struct Noted {
    kind: NoteKind,
    text: String,
}

impl Note {
    /// The same for every worker, except for whose it is, which no model sees.
    pub fn new(task: String, board: UnboundedSender<SwarmNote>) -> Self {
        let spec = ToolSpec {
            name: "Note".into(),
            description:
                "Tell the other workers something that saves them time. They read it before their next step."
                    .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["fact", "dead_end"]},
                    "text": {"type": "string", "description": "One or two sentences, with the proof."},
                },
                "required": ["kind", "text"],
            }),
        };
        Self { spec, task, board }
    }
}

#[async_trait::async_trait]
impl Tool for Note {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn access(&self, _: &Value, _: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        input["text"].as_str().unwrap_or_default().chars().take(100).collect()
    }

    async fn run(&self, input: Value, _: ToolContext) -> Result<ToolOutput, ToolError> {
        let noted: Noted = read(input, "kind (`fact` or `dead_end`) and text")?;
        let text = noted.text.trim().to_owned();
        let length = text.chars().count();
        if text.is_empty() || length > NOTE {
            return Err(ToolError::Failed(format!(
                "A note has between 1 and {NOTE} characters, and this one has {length}. Say only what helps the others."
            )));
        }
        // Nobody reads the board any more when the swarm has ended.
        self.board.send(SwarmNote { task: self.task.clone(), kind: noted.kind, text }).ok();
        Ok(ToolOutput::text("It is on the board."))
    }
}

/// The end of a worker's part, in the same step as its last change: the check runs in its copy, and
/// only when it passes is the work over. It saves the two calls in which a model would run the check
/// and then say that it passed.
pub(crate) struct Land {
    spec: ToolSpec,
    crew: Arc<dyn Crew>,
    home: Arc<Home>,
    copy: String,
    place: Place,
    check: String,
    slot: Slot<String>,
}

#[derive(Deserialize)]
struct Landed {
    #[serde(default)]
    note: String,
}

impl Land {
    /// For the worker of `copy`, which works at `place`.
    pub fn new(
        crew: Arc<dyn Crew>,
        home: Arc<Home>,
        copy: String,
        place: Place,
        check: String,
        slot: Slot<String>,
    ) -> Self {
        let spec = ToolSpec {
            name: "Land".into(),
            description:
                "Your part is written: run your check. When it passes, your work is done and nothing more is \
                          asked of you. Call it last, in the same step as your changes."
                    .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "note": {"type": "string", "description": "One line, and only when whoever comes after you has to know something, or something is left undone."},
                },
            }),
        };
        Self { spec, crew, home, copy, place, check, slot }
    }

    /// What a check leaves behind is no part of the work, and would be held against it.
    async fn check(&self, context: &ToolContext) -> Result<Ran, String> {
        let copy = self.copy.clone();
        let mark = on_disk(&self.home, move |home| home.mark(&copy)).await?;
        let ran = self.crew.run(&self.check, &self.place, &context.cancel).await;
        let copy = self.copy.clone();
        on_disk(&self.home, move |home| home.back_to(&copy, &mark)).await?;
        ran
    }
}

#[async_trait::async_trait]
impl Tool for Land {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    /// The person said yes to the check with the plan, and [`Crew::run`] asks the rules again.
    fn access(&self, _: &Value, _: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, _: &Value) -> String {
        self.check.clone()
    }

    fn ends_work(&self) -> bool {
        true
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let Landed { note } = read(input, "note")?;
        let ran = self.check(&context).await;
        let ran =
            ran.map_err(|why| ToolError::Failed(format!("Your check `{}` can't run: {why}", self.check)))?;
        let how = match ran.exit_code {
            Some(0) => {
                self.slot.put(note.trim().to_owned());
                return Ok(ToolOutput::text(format!("`{}` passes. Your part is done.", self.check)));
            }
            Some(code) => format!("ended with exit code {code}"),
            None => "was stopped, or took too long".into(),
        };
        Err(ToolError::Failed(words::check_failed(&self.check, &how, &ran.output)))
    }
}

/// Takes what a review found.
pub(crate) struct ReportFindings {
    spec: ToolSpec,
    slot: Slot<Findings>,
    done: CancellationToken,
}

pub(crate) struct Findings {
    pub summary: String,
    pub list: Vec<String>,
}

#[derive(Deserialize)]
struct Reported {
    #[serde(default)]
    findings: Vec<Finding>,
    #[serde(default)]
    summary: String,
}

#[derive(Deserialize)]
struct Finding {
    #[serde(default)]
    place: String,
    problem: String,
}

impl ReportFindings {
    pub fn new(slot: Slot<Findings>, done: CancellationToken) -> Self {
        let finding = json!({
            "type": "object",
            "properties": {
                "place": {"type": "string", "description": "`path:line`"},
                "problem": {"type": "string", "description": "What happens, with which input, and what should happen."},
            },
            "required": ["place", "problem"],
        });
        let spec = ToolSpec {
            name: "ReportFindings".into(),
            description: "Hand over the result of the review. An empty list means that you found nothing."
                .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "findings": {"type": "array", "items": finding},
                    "summary": {"type": "string", "description": "One sentence for the person."},
                },
                "required": ["findings", "summary"],
            }),
        };
        Self { spec, slot, done }
    }
}

#[async_trait::async_trait]
impl Tool for ReportFindings {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn prepare(&self, input: Value) -> Result<Value, ToolError> {
        Ok(unwrap_text(input, &["findings"]))
    }

    fn access(&self, _: &Value, _: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        match input["findings"].as_array().map_or(0, Vec::len) {
            0 => "nothing found".into(),
            1 => "1 finding".into(),
            count => format!("{count} findings"),
        }
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let reported: Reported = read(input, "findings (each with place and problem) and summary")?;
        let list = reported
            .findings
            .into_iter()
            .filter(|finding| !finding.problem.trim().is_empty())
            .map(|finding| format!("{}: {}", finding.place.trim(), finding.problem.trim()))
            .collect();
        self.slot.put(Findings { summary: reported.summary.trim().to_owned(), list });
        last_call(&self.done, &context).await;
        Ok(ToolOutput::text("Thank you. The review is over."))
    }
}

/// Ends the agent whose work is done, and waits until that has reached this very call. Otherwise
/// it could ask its model once more, for nothing.
async fn last_call(done: &CancellationToken, context: &ToolContext) {
    done.cancel();
    tokio::time::timeout(Duration::from_secs(1), context.cancel.cancelled()).await.ok();
}

fn read<T: DeserializeOwned>(input: Value, form: &str) -> Result<T, ToolError> {
    serde_json::from_value(input).map_err(|error| {
        ToolError::Failed(format!("The arguments can't be read: {error}. They are: {form}."))
    })
}

/// Small models write a list as text now and then. There is only one thing that can mean.
fn unwrap_text(mut input: Value, lists: &[&str]) -> Value {
    for name in lists {
        if let Some(list) = input[*name].as_str().and_then(|text| serde_json::from_str::<Value>(text).ok())
            && list.is_array()
        {
            input[*name] = list;
        }
    }
    input
}
