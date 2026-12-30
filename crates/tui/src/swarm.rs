//! Several agents on one large job: the plan before the start, how far they are, and the words a
//! person steers them with. Everything here is drawn from [`Swarm`], which the events make.

use blinkcode_protocol::{
    Swarm, SwarmOrder, SwarmPlan, SwarmStep, SwarmTask,
    swarm::{Attempt, SwarmOptions, SwarmPhase, TaskState},
};

use crate::{
    areas::Area,
    choices::{self, Choice},
    format,
    style::{ACCENT, BAD, GOOD, SOFT, Style, TEXT, WARN},
    text::{self, Line, wrap},
    transcript::{VERBS, ledger},
    whole::Whole,
};

/// The line that stands over a plan in the prompt.
const START: &str = "start";
/// What the program calls the agent that plans.
const LEAD: &str = "lead";
/// Begins a part in the text of a plan.
const PART: &str = "== ";

/// What `/swarm …` asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    /// The plan again, or the agents at work.
    Look,
    Order(SwarmOrder),
    /// The plan that waits, or what the person made of it as text.
    Start(String),
    Wrong(String),
}

/// Reads what stands behind `/swarm`. A job can begin with any word, so a word such as `stop`
/// counts only when nothing follows that would make a job of it.
pub fn read(rest: &str) -> Wish {
    let rest = rest.trim();
    if let Some(plan) = rest.strip_prefix(START).filter(|plan| plan.starts_with('\n')) {
        return Wish::Start(plan.to_owned());
    }
    let words: Vec<&str> = rest.split_whitespace().collect();
    match words[..] {
        [] => Wish::Look,
        ["apply"] => Wish::Order(SwarmOrder::Apply),
        [START] => Wish::Start(String::new()),
        ["discard"] => Wish::Order(SwarmOrder::Discard { sure: false }),
        ["discard", "yes"] => Wish::Order(SwarmOrder::Discard { sure: true }),
        ["stop"] => Wish::Order(SwarmOrder::Stop { task: None }),
        ["stop", name] => {
            Wish::Order(SwarmOrder::Stop { task: Some(name.trim_start_matches('@').to_owned()) })
        }
        ["go-on"] | ["go", "on"] => Wish::Order(SwarmOrder::GoOn { budget_usd: None }),
        ["go-on", limit] | ["go", "on", limit] => match dollars(limit) {
            Some(usd) => Wish::Order(SwarmOrder::GoOn { budget_usd: Some(usd) }),
            None => Wish::Wrong("Which limit? /swarm go on 5 lets it spend up to $5.00 in all".into()),
        },
        _ => job(rest),
    }
}

/// The job, with options such as `--budget 5` taken out of it.
fn job(rest: &str) -> Wish {
    let mut options = SwarmOptions::default();
    let mut left = rest;
    let mut words = String::new();
    while let Some((before, name, after)) = next_option(left) {
        words.push_str(before);
        let (value, after) = value_of(after);
        let is_good = match name {
            "--budget" => dollars(value).map(|usd| options.budget_usd = Some(usd)).is_some(),
            "--workers" => {
                let count = value.parse().ok().filter(|count| (1..=64).contains(count));
                count.map(|count| options.workers = Some(count)).is_some()
            }
            "--check" => !value.is_empty() && options.check.replace(value.to_owned()).is_none(),
            _ => !value.is_empty() && options.worker.replace(value.to_owned()).is_none(),
        };
        if !is_good {
            return Wish::Wrong(format!(
                "What should follow {name}? Such as --budget 5, --workers 8, --worker-model name, --check \"cargo test\""
            ));
        }
        left = after;
    }
    words.push_str(left);
    let job = words.trim().to_owned();
    if job.is_empty() {
        return Wish::Wrong("What should the swarm do? /swarm and the job".into());
    }
    Wish::Order(SwarmOrder::Plan { job, options })
}

fn next_option(text: &str) -> Option<(&str, &'static str, &str)> {
    let names = ["--budget", "--workers", "--worker-model", "--check"];
    let found = names.iter().filter_map(|name| {
        let at = text.find(name)?;
        let begins = at == 0 || text[..at].ends_with(char::is_whitespace);
        let after = &text[at + name.len()..];
        (begins && after.starts_with(char::is_whitespace)).then_some((at, *name, after))
    });
    let (at, name, after) = found.min_by_key(|(at, ..)| *at)?;
    Some((&text[..at], name, after))
}

/// One word, or everything between quotes, and what comes behind it.
fn value_of(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    if let Some((value, rest)) = text.strip_prefix('"').and_then(|quoted| quoted.split_once('"')) {
        return (value, rest);
    }
    text.split_at(text.find(char::is_whitespace).unwrap_or(text.len()))
}

fn dollars(text: &str) -> Option<f64> {
    text.trim().trim_start_matches('$').parse().ok().filter(|usd: &f64| usd.is_finite() && *usd > 0.0)
}

// ---- The plan ----

/// The plan as a question. A yes counts only after its last row was on the screen.
#[derive(Debug)]
pub struct Proposal {
    pub plan: SwarmPlan,
    pub window: Whole,
}

impl Proposal {
    pub fn new(plan: SwarmPlan) -> Self {
        Self { plan, window: Whole::default() }
    }

    pub fn choices(&self) -> Vec<Choice> {
        let agents = format::plural(self.plan.tasks.len(), "agent", "agents");
        vec![
            Choice::new(format!("Start {agents}, at most ${:.2}", self.plan.budget_usd), "1"),
            Choice::new("Change the plan", "e"),
            Choice::new("No", "esc"),
        ]
    }

    /// The rows of the screen, the choices last, and what can be clicked besides those.
    pub fn rows(
        &mut self,
        selected: usize,
        armed: bool,
        width: usize,
        height: usize,
    ) -> (Vec<Line>, Vec<Area>) {
        let plan = &self.plan;
        let at_once = plan.tasks.iter().filter(|task| task.writes()).count().min(plan.writers as usize);
        let title = format!(
            "A plan of {}, up to {at_once} at the same time",
            format::plural(plan.tasks.len(), "part", "parts")
        );
        let choices = self.choices();
        let mut out = vec![Line::new(&text::shorten(&title, width), TEXT.bold())];
        // Air and the job, which the person wrote, are the first to go in a low window.
        let has_air = height > choices.len() + 5;
        if has_air {
            let job = text::prose(plan.job.trim()).replace('\n', " ");
            out.push(Line::new(&text::shorten(&job, width), SOFT));
            out.push(Line::default());
        }
        let room = height.saturating_sub(out.len() + usize::from(has_air) + choices.len());
        let mut areas = Vec::new();
        self.window.rows(whole(plan, width), room, width, &mut out, &mut areas);
        if has_air {
            out.push(Line::default());
        }
        let mut answers = choices::rows(&choices, selected, armed, width);
        if !self.window.is_read() {
            // Everything but the start counts at once.
            answers.splice(..1, choices::rows(&choices[..1], selected, false, width));
        }
        out.extend(answers);
        (out, areas)
    }
}

/// Every part with its files, its check and what it waits for, and then what holds for all. A check
/// is a command that the program runs, so nothing of it is cut off.
fn whole(plan: &SwarmPlan, width: usize) -> Vec<Line> {
    let mut out = Vec::new();
    let indent = Line::new(&" ".repeat(VERBS.min(width / 3)), TEXT);
    let mut fact = |name: &str, style: Style, value: &str| {
        if VERBS + text::width(value) <= width && text::width(name) < VERBS {
            out.push(ledger(name, style, value, TEXT, &Line::default(), width));
        } else {
            out.push(Line::new(&text::shorten(&text::exact(name), width), style));
            wrap(&Line::new(value, TEXT), width, &indent, &indent, &mut out);
        }
    };
    let one_line = |value: &str| text::exact(value).replace('\n', " ");
    for task in &plan.tasks {
        let files = if task.writes() { one_line(&task.files.join(", ")) } else { "only reads".into() };
        fact(&task.name, TEXT, &files);
        if let Some(check) = &task.check {
            fact("  check", SOFT, &one_line(check));
        }
        if !task.after.is_empty() {
            fact("  after", SOFT, &one_line(&task.after.join(", ")));
        }
    }
    fact("", SOFT, "");
    if let Some(check) = &plan.check {
        fact("Check", SOFT, &one_line(check));
    }
    let model = |name: &str| text::exact(name.rsplit('/').next().unwrap_or(name)).into_owned();
    fact("Lead", SOFT, &model(&plan.lead));
    fact("Workers", SOFT, &model(&plan.worker));
    if let Some((low, high)) = plan.likely_usd {
        let likely = format!("perhaps ${low:.2} to ${high:.2}, nobody has measured it yet");
        fact("Cost", SOFT, &likely);
    }
    out
}

/// Whether to delete work that is nowhere else.
pub fn loss_rows(what: &[String], selected: usize, armed: bool, width: usize) -> (Vec<Line>, usize) {
    let mut out =
        vec![Line::new(&text::shorten("Throw the swarm away? This is nowhere else", width), TEXT.bold())];
    const MOST: usize = 6;
    for loss in what.iter().take(MOST) {
        out.push(Line::new(&text::shorten(&text::exact(loss), width), TEXT));
    }
    if what.len() > MOST {
        out.push(Line::new(&format!("and {} more", what.len() - MOST), SOFT));
    }
    out.push(Line::default());
    let mark = out.len() + selected;
    out.extend(choices::rows(&loss_choices(), selected, armed, width));
    (out, mark)
}

/// What deletes never stands where Enter and Esc go.
pub fn loss_choices() -> Vec<Choice> {
    vec![Choice::new("Keep it", "esc"), Choice::new("Delete it for good", "y")]
}

/// The plan as text for the prompt, or for an editor.
pub fn to_text(plan: &SwarmPlan) -> String {
    let mut out = format!(
        "/swarm {START}\n# Change what you like, then press Enter to start. This line is left out.\nlimit: ${:.2}\nat once: {}\nlead: {}\nworkers: {}\ncheck: {}\n",
        plan.budget_usd,
        plan.writers,
        plan.lead,
        plan.worker,
        plan.check.as_deref().unwrap_or_default()
    );
    for task in &plan.tasks {
        out.push_str(&format!("\n{PART}{}\nfiles: {}\n", task.name, task.files.join(", ")));
        let mut line = |name: &str, value: &str| {
            if !value.is_empty() {
                out.push_str(&format!("{name}: {value}\n"));
            }
        };
        line("check", task.check.as_deref().unwrap_or_default());
        line("after", &task.after.join(", "));
        line("tools", &task.tools.join(", "));
        line("may remove tests", if task.may_remove_tests { "yes" } else { "" });
        out.push_str("goal:\n");
        for goal in task.goal.lines() {
            // A line that looks like the next part would begin one.
            let shield = if goal.starts_with(PART) { " " } else { "" };
            out.push_str(&format!("{shield}{goal}\n"));
        }
    }
    out
}

/// Reads such a text. What it doesn't name stays as it is in `plan`. An error names the line.
pub fn from_text(text: &str, plan: &SwarmPlan) -> Result<SwarmPlan, String> {
    if text.trim().is_empty() {
        return Ok(plan.clone());
    }
    let mut new = SwarmPlan { tasks: Vec::new(), check: None, ..plan.clone() };
    let mut in_goal = false;
    for (at, line) in text.lines().enumerate() {
        let wrong =
            |why: &str| Err(format!("Line {} of the plan, “{}”: {why}", at + 1, text::exact(line.trim())));
        if let Some(name) = line.strip_prefix(PART) {
            new.tasks.push(SwarmTask { name: name.trim().into(), ..SwarmTask::default() });
            in_goal = false;
            continue;
        }
        if in_goal {
            if let Some(task) = new.tasks.last_mut() {
                task.goal.push_str(line);
                task.goal.push('\n');
            }
            continue;
        }
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return wrong("a name and a colon are missing");
        };
        let value = value.trim();
        let list =
            || value.split(',').map(|item| item.trim().to_owned()).filter(|item| !item.is_empty()).collect();
        let text = || (!value.is_empty()).then(|| value.to_owned());
        match (new.tasks.last_mut(), name.trim()) {
            (Some(task), "files") => task.files = list(),
            (Some(task), "check") => task.check = text(),
            (Some(task), "after") => task.after = list(),
            (Some(task), "tools") => task.tools = list(),
            (Some(task), "may remove tests") => task.may_remove_tests = value == "yes",
            (Some(task), "goal") => {
                in_goal = true;
                if !value.is_empty() {
                    task.goal = format!("{value}\n");
                }
            }
            (None, "limit") => match dollars(value) {
                Some(usd) => new.budget_usd = usd,
                None => return wrong("use an amount above 0, such as $3.00"),
            },
            (None, "at once") => match value.parse() {
                Ok(count) => new.writers = count,
                Err(_) => return wrong("use a number from 1 to 64"),
            },
            (None, "lead") => new.lead = value.to_owned(),
            (None, "workers") => new.worker = value.to_owned(),
            (None, "check") => new.check = text(),
            _ => return wrong("this name isn't known here"),
        }
    }
    for task in &mut new.tasks {
        task.goal = task.goal.trim().to_owned();
    }
    Ok(new)
}

// ---- While it runs ----

/// For the line under the prompt. Nothing when no swarm is open.
pub fn in_short(swarm: &Swarm) -> Option<(String, Style)> {
    let counted = || format!("{} of {} landed", swarm.count(TaskState::Landed), swarm.plan.tasks.len());
    Some(match swarm.phase {
        SwarmPhase::Planning => ("swarm: planning".into(), TEXT),
        SwarmPhase::Proposed => ("swarm: a plan waits".into(), WARN),
        SwarmPhase::Running | SwarmPhase::Reviewing => (counted(), TEXT),
        SwarmPhase::Paused => (format!("{}, paused", counted()), WARN),
        SwarmPhase::Finished => (format!("{}, /swarm apply", counted()), GOOD),
        SwarmPhase::Applied | SwarmPhase::Gone => return None,
    })
}

/// The two lines over the list of agents.
pub fn head(swarm: &Swarm, width: usize) -> [Line; 2] {
    let job = text::prose(swarm.plan.job.trim()).replace('\n', " ");
    let mut line = Line::new(
        &format!("{} of {} landed", swarm.count(TaskState::Landed), swarm.plan.tasks.len()),
        TEXT.bold(),
    );
    let mut push = |text: &str, style: Style| {
        if line.width() + text.len() + 3 <= width {
            line.push(&format!("   {text}"), style);
        }
    };
    push(&format!("{} of ${:.2}", format::dollars(swarm.usd), swarm.plan.budget_usd), TEXT);
    match (&swarm.phase, &swarm.paused) {
        (SwarmPhase::Paused, _) => push("paused, /swarm go on", WARN),
        (SwarmPhase::Reviewing, _) => push("a fresh agent reads the whole change", SOFT),
        (SwarmPhase::Finished, _) => push("/swarm apply takes it", GOOD),
        _ => {}
    }
    [Line::new(&text::shorten(&job, width), SOFT), line]
}

/// What stands behind an agent in the list: the state of its task. Nothing while it simply works,
/// so that its own last line is shown.
pub fn state_of(swarm: &Swarm, agent_id: &str, name: &str) -> Option<String> {
    let Some(task) = swarm.task_of(agent_id) else {
        let what = if name == LEAD { "makes the plan" } else { "reads the whole change" };
        return swarm.has(agent_id).then(|| what.to_owned());
    };
    let now = swarm.progress_of(&task.name)?;
    if now.agent.as_deref() != Some(agent_id) {
        return Some("did not land, another one tries".into());
    }
    Some(match now.state {
        TaskState::Working if now.attempt == Attempt::First => return None,
        TaskState::Working => {
            let why = now.problem.as_ref().map(|(reason, _)| reason.as_str()).unwrap_or_default();
            format!("tries again: {why}")
        }
        TaskState::Checking => format!("checking: {}", task.check.as_deref().unwrap_or("its report")),
        TaskState::Landed => format!("landed, +{} −{}", now.files.lines_added, now.files.lines_removed),
        TaskState::Failed | TaskState::Waiting if now.problem.is_some() => {
            now.problem.as_ref().map(|(reason, _)| format!("did not land: {reason}")).unwrap_or_default()
        }
        TaskState::Failed => "failed".into(),
        TaskState::Stopped => "stopped, /swarm go on".into(),
        TaskState::Waiting => "rests".into(),
    })
}

/// How an agent of the swarm stands. What it said about itself doesn't count, and neither does
/// that the program ended its work: the state of its part does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Working,
    /// It rests, or was stopped, and can go on.
    Waiting,
    Failed,
    Done,
}

/// `None` for an agent that isn't of this swarm.
pub fn standing(swarm: &Swarm, agent_id: &str, has_ended: bool) -> Option<Standing> {
    if !swarm.has(agent_id) {
        return None;
    }
    let now = swarm.task_of(agent_id).and_then(|task| swarm.progress_of(&task.name));
    let now = now.filter(|now| now.agent.as_deref() == Some(agent_id));
    Some(match now.map(|now| now.state) {
        // The lead, the reviewer, and one whose part somebody else took over.
        None if has_ended => Standing::Done,
        None | Some(TaskState::Working | TaskState::Checking) => Standing::Working,
        Some(TaskState::Waiting | TaskState::Stopped) => Standing::Waiting,
        Some(TaskState::Failed) => Standing::Failed,
        Some(TaskState::Landed) => Standing::Done,
    })
}

/// Tasks nobody has worked on yet, and what each waits for.
pub fn waiting(swarm: &Swarm) -> impl Iterator<Item = (&str, String)> {
    let is_open = swarm.is_open();
    swarm.tasks().filter(move |(_, now)| is_open && now.agent.is_none()).map(|(task, now)| {
        let before = swarm.waits_for(task);
        let what = match (now.state, before.len()) {
            (TaskState::Stopped, _) => "stopped, /swarm go on".into(),
            (_, 0) => "waits for a place".into(),
            (_, 1..=3) => format!("waits for {}", before.join(", ")),
            (_, count) => format!("waits for {count} parts"),
        };
        (task.name.as_str(), what)
    })
}

/// What the conversation says about a step. Nothing for those that only the list shows.
pub fn told(step: &SwarmStep, swarm: &Swarm) -> Option<(String, Style)> {
    let landed = || format!("{} of {} landed", swarm.count(TaskState::Landed), swarm.plan.tasks.len());
    Some(match step {
        SwarmStep::Planning { .. } => {
            ("The lead reads the project and makes a plan. Go on with other work.".into(), SOFT)
        }
        SwarmStep::NoPlan { reason } => {
            (format!("No swarm: {} One agent can do it.", text::prose(reason)), WARN)
        }
        SwarmStep::Dismissed => ("The plan is gone. Nothing was started.".into(), SOFT),
        SwarmStep::Started { left_out, .. } if left_out.is_empty() => {
            ("The swarm works in copies. Your folder stays as it is until /swarm apply.".into(), SOFT)
        }
        SwarmStep::Started { left_out, .. } => (
            format!(
                "The swarm works in copies. They don't have: {}. A list of such files in .worktreeinclude brings \
                 them along.",
                text::exact(&left_out.join("; "))
            ),
            WARN,
        ),
        SwarmStep::TaskFailed { task, reason } => (format!("{task} failed: {}", text::prose(reason)), BAD),
        SwarmStep::Paused { detail, .. } => {
            (format!("The swarm is paused. {} /swarm go on", text::prose(detail)), WARN)
        }
        SwarmStep::Reviewed { review, findings } if findings.is_empty() => (
            format!("Review of the whole: {}", text::prose(&review.summary)),
            if review.passed { SOFT } else { WARN },
        ),
        SwarmStep::Reviewed { findings, .. } => {
            (format!("The review found: {}", text::prose(&findings.join("; "))), WARN)
        }
        SwarmStep::Finished { check } => {
            let is_whole = swarm.count(TaskState::Landed) == swarm.plan.tasks.len()
                && check.as_ref().is_none_or(|check| check.exit_code == 0);
            let proof = check.as_ref().map_or(String::new(), |check| {
                format!(" `{}` ends with {}.", text::exact(&check.command), check.exit_code)
            });
            let words = format!(
                "The swarm is done: {}, {}.{proof} /swarm apply puts it into your folder, /swarm discard deletes it.",
                landed(),
                format::dollars(swarm.usd)
            );
            (words, if is_whole { GOOD } else { WARN })
        }
        SwarmStep::Applied { files } => (
            format!(
                "{} in your folder. /undo takes the swarm's work back.",
                format::plural(files.len(), "file has changed", "files have changed")
            ),
            GOOD,
        ),
        SwarmStep::NotApplied { reason, files } => {
            let files = if files.is_empty() {
                String::new()
            } else {
                format!(": {}", text::exact(&files.join(", ")))
            };
            (format!("{}{files}", text::prose(reason)), WARN)
        }
        SwarmStep::Discarded => ("The swarm and its copies are gone. Your folder is as it was.".into(), SOFT),
        _ => return None,
    })
}

/// The mark of a row in the list for a task that waits.
pub const WAITS: (&str, Style) = ("·", ACCENT);

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> SwarmPlan {
        let task = |name: &str, after: &[&str]| SwarmTask {
            name: name.into(),
            goal: format!("Move {name}.\n== not a part\ncheck: not a check"),
            files: vec![format!("src/{name}/**"), format!("tests/{name}.rs")],
            check: Some(format!("cargo test {name}")),
            after: after.iter().map(|name| (*name).to_owned()).collect(),
            ..SwarmTask::default()
        };
        SwarmPlan {
            job: "Move all".into(),
            tasks: vec![task("users", &[]), task("orders", &[]), task("docs", &["users", "orders"])],
            check: Some("cargo test".into()),
            lead: "z/glm-5".into(),
            worker: "deepseek/flash".into(),
            writers: 4,
            readers: 8,
            budget_usd: 3.0,
            likely_usd: Some((0.6, 1.1)),
        }
    }

    #[test]
    fn words_after_the_command_are_read() {
        assert_eq!(read(""), Wish::Look);
        assert_eq!(read("apply"), Wish::Order(SwarmOrder::Apply));
        assert_eq!(read("stop @orders"), Wish::Order(SwarmOrder::Stop { task: Some("orders".into()) }));
        assert_eq!(read("go on $5"), Wish::Order(SwarmOrder::GoOn { budget_usd: Some(5.0) }));
        // A job can begin with the same words.
        for job in ["apply the new validator everywhere", "stop using mocks in all tests", "start over"] {
            assert!(
                matches!(read(job), Wish::Order(SwarmOrder::Plan { job: read, .. }) if read == job),
                "{job}"
            );
        }
        let Wish::Order(SwarmOrder::Plan { job, options }) =
            read("move --budget 5 the handlers --check \"cargo test -p api\" --workers 8")
        else {
            panic!("no plan")
        };
        assert_eq!(job, "move  the handlers");
        assert_eq!((options.budget_usd, options.workers), (Some(5.0), Some(8)));
        assert_eq!(options.check.as_deref(), Some("cargo test -p api"));
        assert!(
            matches!(read("x --workers 900"), Wish::Wrong(_)) && matches!(read("--budget 5"), Wish::Wrong(_))
        );
    }

    #[test]
    fn a_plan_survives_as_text_and_can_be_changed_there() {
        let plan = plan();
        let text = to_text(&plan);
        let body = text.strip_prefix("/swarm start").unwrap();
        let mut back = from_text(body, &plan).unwrap();
        back.tasks[0].goal = back.tasks[0].goal.replace("\n ==", "\n==");
        assert_eq!((&back.tasks[0], &back.check, back.budget_usd), (&plan.tasks[0], &plan.check, 3.0));
        assert_eq!(back.tasks[2].after, ["users", "orders"]);
        let cheaper = from_text(&body.replace("limit: $3.00", "limit: 1.5"), &plan).unwrap();
        assert_eq!(cheaper.budget_usd, 1.5);
        let wrong = from_text(&body.replace("at once: 4", "at once: many"), &plan).unwrap_err();
        assert!(wrong.contains("at once: many") && wrong.contains("1 to 64"), "{wrong}");
    }

    /// The last check of a long plan is a command too, so the start waits until it was seen.
    #[test]
    fn a_plan_is_read_to_its_end_before_it_starts() {
        let mut long = plan();
        long.tasks =
            (0..200).map(|n| SwarmTask { name: format!("t{n}."), ..long.tasks[0].clone() }).collect();
        long.tasks[199].check = Some(format!("cargo test {} && ./last.sh", "--quiet ".repeat(30)));
        for (width, height) in [(100, 40), (60, 20), (30, 10), (20, 6)] {
            for plan in [plan(), long.clone()] {
                let names: Vec<String> = plan.tasks.iter().map(|task| task.name.clone()).collect();
                let mut proposal = Proposal::new(plan);
                let mut seen = String::new();
                for _ in 0..2000 {
                    let (rows, areas) = proposal.rows(0, true, width, height);
                    assert!(rows.len() <= height, "{} rows of {height}", rows.len());
                    assert!(rows.iter().all(|row| row.width() <= width), "{width}");
                    assert!(areas.iter().all(|area| rows[area.row].text.contains("more")));
                    seen.extend(rows.iter().map(|row| format!("{}\n", row.text)));
                    let start = &rows[rows.len() - 3].text;
                    assert_eq!(start.contains("enter"), proposal.window.is_read(), "{start}");
                    if proposal.window.is_read() {
                        break;
                    }
                    proposal.window.scroll_page(true);
                }
                assert!(proposal.window.is_read() && names.iter().all(|name| seen.contains(name)), "{seen}");
                let words = seen.split_whitespace().collect::<Vec<_>>().join(" ");
                assert!(words.contains("Lead") && words.contains("perhaps $0.60"), "{words}");
                assert_eq!(names.len() == 200, words.contains("./last.sh"), "{words}");
            }
        }
    }
}
