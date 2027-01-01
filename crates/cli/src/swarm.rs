//! `blinkcode swarm "…"`: several agents on one large job, from a script or a shell. Progress goes
//! to standard error and the result to standard output.

use std::io::{IsTerminal, stdin};

use blinkcode_protocol::{
    Command, ErrorKind, Event, EventBody, PermissionMode, Swarm, SwarmOrder, SwarmPlan, SwarmStep,
    swarm::{Attempt, NoteKind, PauseReason, SwarmOptions, SwarmPhase, TaskProgress, TaskState},
};
use blinkcode_tui::prose;
use clap::{Args, Parser};
use serde_json::{Value, json};

use crate::{
    exit::Exit,
    headless::args::{RunArgs, dollars, permission_mode},
    out,
    session::{self, Assembled, BLINK, COPY_HELPS, DEFAULT_MODEL, Failure, Request, other_provider},
};

/// What the program says below its options.
const EXIT_CODES: &str = "Exit codes: 0 every task landed and every check passed, 1 not all of it, 2 wrong usage, \
                          3 sign-in, 6 paused at the limit, 130 stopped";

#[derive(Debug, Args)]
#[command(after_help = EXIT_CODES)]
pub struct Arguments {
    /// The job. Name what should be true at the end
    #[arg(required_unless_present_any = ["go_on", "apply", "discard"])]
    job: Option<String>,

    /// Start without showing the plan first
    #[arg(short = 'y', long)]
    yes: bool,

    /// Start also when one agent would be done about as soon
    #[arg(long)]
    anyway: bool,

    /// Print the result as one JSON object
    #[arg(long)]
    json: bool,

    /// The limit for everything together, in dollars
    #[arg(long, value_parser = dollars, value_name = "DOLLARS")]
    budget: Option<f64>,

    /// How many tasks that change files run at the same time, up to 64
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=64), value_name = "N")]
    workers: Option<u32>,

    /// The model that plans and reviews
    #[arg(long, value_name = "NAME")]
    model: Option<String>,

    /// The model of the workers
    #[arg(long, value_name = "NAME")]
    worker_model: Option<String>,

    /// The command that proves the whole, such as "cargo test"
    #[arg(long, value_name = "COMMAND", value_parser = one_line)]
    check: Option<String>,

    /// Leave out the look at the whole at the end. The checks still run
    #[arg(long, requires = "job")]
    no_review: bool,

    /// Put the result into this folder. With a job, once all of it has landed
    #[arg(long, conflicts_with = "discard")]
    apply: bool,

    /// Throw the result of an earlier swarm away. With --yes also when work would be lost
    #[arg(long, conflicts_with_all = ["job", "go_on"])]
    discard: bool,

    /// Go on with a swarm that was stopped or paused
    #[arg(long, conflicts_with = "job")]
    go_on: bool,

    /// The session of an earlier swarm. The last one of this folder when it is left out
    #[arg(short = 'r', long, value_name = "SESSION", conflicts_with = "job")]
    resume: Option<String>,

    /// What may happen without a question. Nobody is asked during the run, so the rest is refused
    #[arg(long, value_name = "MODE", value_parser = permission_mode)]
    permission_mode: Option<PermissionMode>,

    /// Let what this folder brings count for this run: its hooks, servers, rules and settings
    #[arg(long)]
    trust: bool,

    /// The saved sign-in to use
    #[arg(long, value_name = "NAME")]
    profile: Option<String>,
}

fn one_line(text: &str) -> Result<String, String> {
    if text.contains(char::is_control) { Err("use one line".into()) } else { Ok(text.into()) }
}

/// Much of what is said here was written by a model. It never gets to steer the terminal.
fn note(text: &str) {
    out::note(&prose(text));
}

pub fn run(arguments: Arguments) -> Exit {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => return failed(&arguments, Exit::Failed, &format!("Could not start: {error}")),
    };
    let exit = runtime.block_on(work(&arguments));
    // A thread that waits for an answer at the prompt must not hold the program.
    runtime.shutdown_background();
    exit
}

fn failed(arguments: &Arguments, exit: Exit, message: &str) -> Exit {
    if arguments.json {
        out::line(
            &json!({"type": "swarm", "exit_code": exit as u8, "reason": exit.reason(), "error": message})
                .to_string(),
        );
    } else {
        out::error(message);
    }
    exit
}

/// Every option of a session that this command doesn't have, at its default.
#[derive(Parser)]
struct Defaults {
    #[command(flatten)]
    run: RunArgs,
}

impl Arguments {
    fn session(&self) -> RunArgs {
        let mut run = Defaults::parse_from(["blinkcode"]).run;
        run.model.clone_from(&self.model);
        run.resume.clone_from(&self.resume);
        run.continue_last = self.job.is_none() && self.resume.is_none();
        run.trust = self.trust;
        run.permission_mode = self.permission_mode;
        run.profile.clone_from(&self.profile);
        run
    }

    fn first_order(&self) -> SwarmOrder {
        match &self.job {
            Some(job) => SwarmOrder::Plan {
                job: job.clone(),
                options: SwarmOptions {
                    workers: self.workers,
                    budget_usd: self.budget,
                    lead: None,
                    worker: self.worker_model.clone(),
                    check: self.check.clone(),
                    without_review: self.no_review,
                },
            },
            None if self.discard => SwarmOrder::Discard { sure: self.yes },
            None if self.go_on => SwarmOrder::GoOn { budget_usd: self.budget },
            None => SwarmOrder::Apply,
        }
    }
}

async fn work(arguments: &Arguments) -> Exit {
    let session = arguments.session();
    let worker = arguments.worker_model.clone().unwrap_or_else(|| DEFAULT_MODEL.into());
    let priced = [worker];
    // Nobody reads anything before the plan goes to a model.
    let request = Request {
        args: &session,
        attended: false,
        has_screen: false,
        reads_first: false,
        folder: None,
        priced: &priced,
        goes_on: None,
    };
    let assembled = match session::assemble(request).await {
        Ok(assembled) => assembled,
        Err(Failure { exit, message }) => {
            // A copy of a session has no swarm.
            let open = message.strip_suffix(COPY_HELPS).map(|open| format!("{open} Leave it there first."));
            return failed(arguments, exit, &open.unwrap_or(message));
        }
    };
    if let Some(why) = arguments.worker_model.as_ref().and_then(|worker| of_another(worker, &assembled)) {
        assembled.session.send(Command::Shutdown).await;
        while assembled.session.next_event().await.is_some() {}
        return failed(arguments, Exit::Failed, &why);
    }
    let mut run = Run {
        arguments,
        state: assembled.swarm.clone(),
        problem: None,
        applied: Vec::new(),
        interrupts: 0,
        has_begun: false,
    };
    let exit = run.drive(&assembled).await;
    assembled.session.send(Command::Shutdown).await;
    while let Some(event) = assembled.session.next_event().await {
        run.take(&event);
    }
    run.finish(&assembled, exit);
    exit
}

/// Lead and workers are with one provider. Why a worker's model of another one can't be used.
fn of_another(worker: &str, assembled: &Assembled) -> Option<String> {
    let (provider, _) = worker.split_once(':')?;
    let providers = &assembled.handles.providers;
    let is_known = provider == BLINK || other_provider(&assembled.config, provider).is_some();
    (is_known && providers.get(provider).is_none()).then(|| {
        let first = providers.first();
        format!(
            "This session is with {first}, and so are its workers. For {provider}, name a --model of it too."
        )
    })
}

struct Run<'a> {
    arguments: &'a Arguments,
    state: Option<Swarm>,
    /// Why an order wasn't followed, or what else went wrong beside the agents.
    problem: Option<String>,
    applied: Vec<String>,
    interrupts: u32,
    /// Workers were started, or let go on, by this very run.
    has_begun: bool,
}

/// What to do after an event.
enum Then {
    Wait,
    Send(Box<SwarmOrder>),
    End(Exit),
}

impl Run<'_> {
    async fn drive(&mut self, assembled: &Assembled) -> Exit {
        let session = &assembled.session;
        session.send(Command::Swarm(self.arguments.first_order())).await;
        loop {
            let event = tokio::select! {
                event = session.next_event() => event,
                _ = tokio::signal::ctrl_c() => {
                    self.interrupts += 1;
                    if self.interrupts > 1 {
                        return Exit::Interrupted;
                    }
                    out::note("Stopping. Everything is kept. Press Ctrl+C again to leave at once.");
                    session.send(Command::Swarm(SwarmOrder::Stop { task: None })).await;
                    continue;
                }
            };
            let Some(event) = event else { return Exit::Failed };
            self.take(&event);
            match self.after(&event).await {
                Then::Wait => {}
                Then::Send(order) => drop(session.send(Command::Swarm(*order)).await),
                Then::End(exit) => return exit,
            }
        }
    }

    fn take(&mut self, event: &Event) {
        Swarm::follow(&mut self.state, event);
        match &event.body {
            EventBody::Swarm(step) => {
                match step {
                    SwarmStep::Applied { files } => self.applied.clone_from(files),
                    SwarmStep::Started { .. } | SwarmStep::WentOn { .. } => self.has_begun = true,
                    _ => {}
                }
                if let Some(line) = self.state.as_ref().and_then(|state| told(step, state)) {
                    note(&line);
                }
            }
            // What an agent hears for itself is in the steps when it matters.
            EventBody::Notice { text } if event.agent_id.is_none() => note(text),
            EventBody::Error { message, .. } if event.agent_id.is_none() => {
                self.problem = Some(message.clone());
            }
            EventBody::PermissionDenied { call, reason, .. } => {
                note(&format!("{} was refused {}. {reason}", self.who(event), call.name));
            }
            _ => {}
        }
    }

    fn who(&self, event: &Event) -> String {
        let task = event.agent_id.as_ref().and_then(|id| self.state.as_ref()?.task_of(id));
        task.map_or_else(|| "The lead".into(), |task| task.name.clone())
    }

    async fn after(&mut self, event: &Event) -> Then {
        let step = match &event.body {
            EventBody::Swarm(step) => step,
            // Nothing comes after an order that isn't followed.
            EventBody::Error { kind: ErrorKind::BadRequest, .. } if event.agent_id.is_none() => {
                return Then::End(if self.interrupts > 0 { Exit::Interrupted } else { Exit::Failed });
            }
            _ => return Then::Wait,
        };
        match step {
            SwarmStep::Proposed { plan } => self.confirm(plan).await,
            SwarmStep::NoPlan { .. } if self.interrupts > 0 => Then::End(Exit::Interrupted),
            SwarmStep::NoPlan { .. } => Then::End(Exit::Failed),
            SwarmStep::Finished { .. } if self.arguments.apply && self.is_whole() => {
                Then::Send(Box::new(SwarmOrder::Apply))
            }
            SwarmStep::Finished { .. } => Then::End(if self.is_whole() { Exit::Done } else { Exit::Failed }),
            SwarmStep::Paused { reason, .. } => match reason {
                // An earlier run ended in the middle; the order to go on is on its way.
                PauseReason::Trouble if !self.has_begun => Then::Wait,
                PauseReason::Budget => Then::End(Exit::BudgetLimit),
                PauseReason::Person => Then::End(Exit::Interrupted),
                PauseReason::Trouble => Then::End(Exit::Failed),
            },
            SwarmStep::Applied { .. } if self.arguments.job.is_none() && !self.arguments.go_on => {
                Then::End(Exit::Done)
            }
            SwarmStep::Applied { .. } => Then::End(if self.is_whole() { Exit::Done } else { Exit::Failed }),
            SwarmStep::NotApplied { .. } | SwarmStep::WouldLose { .. } => Then::End(Exit::Failed),
            SwarmStep::Discarded => Then::End(Exit::Done),
            _ => Then::Wait,
        }
    }

    /// Shows the plan and asks. A script that didn't say `--yes` gets the plan and nothing more.
    async fn confirm(&self, plan: &SwarmPlan) -> Then {
        let start = Box::new(SwarmOrder::Start { plan: plan.clone() });
        let is_all = !self.arguments.yes && !stdin().is_terminal();
        // The plan is the result when nothing comes after it.
        let show = if is_all && !self.arguments.json { out::line } else { out::note };
        show(&prose(&described(plan)));
        // Without prices there is no estimate, and no reason to advise against it.
        let is_worth_it = plan.estimate.is_none_or(|both| both.is_sooner()) || self.arguments.anyway;
        if self.arguments.yes && !is_worth_it {
            out::note(
                "Nothing was started, because one agent does this about as soon. Run it with blinkcode -p \"…\", or \
                 add --anyway.",
            );
            return Then::End(Exit::Failed);
        }
        if self.arguments.yes {
            return Then::Send(start);
        }
        if is_all {
            out::note("Nothing was started. Add --yes to start such a plan without a question.");
            return Then::End(Exit::Usage);
        }
        let anyway = if is_worth_it { "" } else { " all the same" };
        let tasks = counted(plan.tasks.len(), "task");
        let question = format!("Start {tasks}{anyway}, at most ${:.2}? [y/N] ", plan.budget_usd);
        let answer = tokio::select! {
            answer = tokio::task::spawn_blocking(move || out::ask(&question)) => answer,
            _ = tokio::signal::ctrl_c() => {
                // An answer would have ended the line.
                out::note("");
                return Then::End(Exit::Interrupted);
            }
        };
        if matches!(answer, Ok(Ok(true))) { Then::Send(start) } else { Then::End(Exit::Interrupted) }
    }

    /// Everything landed, and the check of the whole passed.
    fn is_whole(&self) -> bool {
        self.state.as_ref().is_some_and(|state| {
            state.count(TaskState::Landed) == state.plan.tasks.len()
                && state.check.as_ref().is_none_or(|check| check.exit_code == 0)
        })
    }

    fn finish(&self, assembled: &Assembled, exit: Exit) {
        if self.arguments.json {
            return out::line(&self.result(assembled, exit).to_string());
        }
        let Some(state) = self.state.as_ref().filter(|state| !state.progress.is_empty()) else {
            return self.problem.iter().for_each(|text| out::error(&prose(text)));
        };
        out::line(&prose(&blinkcode_swarm::summary(state)));
        state.tasks().for_each(|(task, now)| out::line(&cost_line(&task.name, now)));
        let open = state.unrepaired();
        if !open.is_empty() {
            out::line(&prose(&format!(
                "\nThis is still wrong, and no agent could repair it:\n- {}\n\nThe parts that landed passed their own \
                 checks. You can take them as they are and go on from there.",
                open.join("\n- ")
            )));
        }
        if state.is_open() {
            let id = &assembled.session_id;
            let next = if state.phase == SwarmPhase::Finished { "--apply" } else { "--go-on" };
            out::note(&format!(
                "This folder is unchanged. Next: blinkcode swarm {next} --resume {id}\nOr throw it away: blinkcode \
                 swarm --discard --resume {id}"
            ));
        }
        if exit != Exit::Done {
            self.problem.iter().for_each(|text| out::error(&prose(text)));
        }
    }

    fn result(&self, assembled: &Assembled, exit: Exit) -> Value {
        let state = self.state.as_ref();
        let tasks: Vec<Value> = state
            .iter()
            .flat_map(|state| state.tasks())
            .map(|(task, now)| {
                json!({
                    "name": task.name, "state": now.state, "model": now.model, "tries": now.returned + 1,
                    "check": now.check, "files": now.files, "cost_usd": now.usd, "report": now.report,
                    "problem": now.problem.as_ref().map(|(reason, _)| reason),
                })
            })
            .collect();
        json!({
            "type": "swarm",
            "exit_code": exit as u8,
            "reason": exit.reason(),
            "session_id": assembled.session_id,
            "phase": state.map(|state| state.phase),
            "landed": state.map_or(0, |state| state.count(TaskState::Landed)),
            "total": state.map_or(0, |state| state.plan.tasks.len()),
            "plan": state.map(|state| state.plan.clone()),
            "tasks": tasks,
            "check": state.and_then(|state| state.check.clone()),
            "review": state.and_then(|state| state.review.clone()),
            "unrepaired": state.map(Swarm::unrepaired).unwrap_or_default(),
            "cost_usd": state.map_or(0.0, |state| state.usd),
            "budget_usd": state.map(|state| state.plan.budget_usd),
            "applied": self.applied,
            "message": self.problem,
        })
    }
}

fn counted(count: usize, what: &str) -> String {
    if count == 1 { format!("1 {what}") } else { format!("{count} {what}s") }
}

fn cost_line(name: &str, now: &TaskProgress) -> String {
    let state = format!("{:?}", now.state).to_lowercase();
    let files = &now.files;
    format!(
        "  {name:<20} {state:<9} +{} -{}  ${:.2}  {}",
        files.lines_added, files.lines_removed, now.usd, now.model
    )
}

/// The plan as a person reads it before they say yes.
fn described(plan: &SwarmPlan) -> String {
    let mut text = format!("Swarm: {}\n", plan.job);
    for (at, task) in plan.tasks.iter().enumerate() {
        let files = if task.writes() { task.files.join(", ") } else { "only reads".into() };
        text.push_str(&format!("\n  {:>2} {:<16} {files}\n", at + 1, task.name));
        let goal = task.goal.lines().next().unwrap_or_default();
        text.push_str(&format!("     {goal}\n"));
        if let Some(check) = &task.check {
            text.push_str(&format!("     check: {check}\n"));
        }
        if !task.after.is_empty() {
            text.push_str(&format!("     after: {}\n", task.after.join(", ")));
        }
    }
    if let Some(check) = &plan.check {
        text.push_str(&format!("\n  The whole: {check}\n"));
    }
    text.push_str(&format!(
        "\n  Lead {} · workers {}, {} at once · stops at ${:.2}",
        plan.lead, plan.worker, plan.writers, plan.budget_usd
    ));
    if let Some(both) = &plan.estimate {
        text.push_str(&format!("\n  Roughly: {}", both.advice()));
    }
    text
}

/// One line for a step, or nothing for one that says little.
fn told(step: &SwarmStep, state: &Swarm) -> Option<String> {
    Some(match step {
        SwarmStep::Planning { .. } => "The lead reads the project.".into(),
        SwarmStep::NoPlan { reason } => format!("No swarm: {reason} One agent can do it: blinkcode -p \"…\""),
        SwarmStep::Started { left_out, .. } if !left_out.is_empty() => {
            format!("Not in the copies of the project: {}", left_out.join("; "))
        }
        SwarmStep::TaskStarted { task, model, attempt, .. } => {
            let how = match attempt {
                Attempt::First => "",
                Attempt::SentBack => " again, with what went wrong",
                Attempt::Fresh => " from the start",
                Attempt::Lead => " from the start, on the lead's model",
            };
            format!("{task}: {model} works on it{how}")
        }
        SwarmStep::TaskChecking { task } => format!("{task}: done, and is checked"),
        SwarmStep::TaskReturned { task, reason, .. } => format!("{task}: did not land, because {reason}"),
        SwarmStep::TaskLanded { task, files, steers, .. } => {
            let unproven = match steers.join(", ") {
                files if files.is_empty() => String::new(),
                files => {
                    format!(". Its check runs with {files}, which it changed, so only the whole proves it")
                }
            };
            format!(
                "{task}: landed, +{} -{} ({} of {}){unproven}",
                files.lines_added,
                files.lines_removed,
                state.count(TaskState::Landed),
                state.plan.tasks.len()
            )
        }
        SwarmStep::TaskFailed { task, reason } => format!("{task}: failed. {reason}"),
        SwarmStep::TaskStopped { task } => format!("{task}: stopped"),
        SwarmStep::Noted { note } => {
            let kind = if note.kind == NoteKind::Fact { "found out" } else { "a way that leads nowhere" };
            format!("{} ({kind}): {}", note.task, note.text)
        }
        SwarmStep::Paused { detail, .. } => format!("Paused. {detail}"),
        SwarmStep::WentOn { budget_usd } => format!("Goes on, up to ${budget_usd:.2}."),
        SwarmStep::Reviewing { .. } => "A fresh agent reads the whole change.".into(),
        SwarmStep::Reviewed { review, findings } if findings.is_empty() => {
            format!("Review: {}", review.summary)
        }
        SwarmStep::Reviewed { findings, .. } => format!("The review found:\n- {}", findings.join("\n- ")),
        SwarmStep::WouldLose { what } => {
            format!("This would be lost: {}. Add --yes to delete it all the same.", what.join(", "))
        }
        SwarmStep::Applied { files } => {
            format!("In your folder now: {}", counted(files.len(), "changed file"))
        }
        SwarmStep::NotApplied { reason, files } => format!("Not applied. {reason}\n- {}", files.join("\n- ")),
        SwarmStep::Discarded => "The swarm and its copies are gone.".into(),
        SwarmStep::TaskAdded { task } => format!("{}: a new task for what was found", task.name),
        SwarmStep::Proposed { .. }
        | SwarmStep::Dismissed
        | SwarmStep::Started { .. }
        | SwarmStep::TaskRested { .. }
        | SwarmStep::Applying
        | SwarmStep::Finished { .. } => return None,
    })
}
