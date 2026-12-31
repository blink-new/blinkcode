//! What to do next. It is worked out from the state of the swarm alone, so a program that was
//! killed goes on exactly where it was, and no model ever decides when to wait or whom to wake.

use blinkcode_protocol::{
    Swarm,
    swarm::{Attempt, SwarmTask, TaskState},
};

/// From this share of the limit on, no task starts for the first time.
pub const LAST_START: f64 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Start {
    /// The place of the task in the plan.
    pub task: usize,
    pub attempt: Attempt,
}

/// What can happen now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Start these, and wait for whoever works. The list can be empty.
    Work(Vec<Start>),
    /// Nothing runs, and only tasks that never started are left, but too little money.
    TooLittleMoney { waiting: usize },
    /// Nothing runs, and nothing can start any more.
    Done,
}

/// Who tries a task after this many tries didn't land. `None` when everybody has.
pub fn attempt_after(returned: u32) -> Option<Attempt> {
    [Attempt::First, Attempt::SentBack, Attempt::Fresh, Attempt::Lead].get(returned as usize).copied()
}

pub fn next(swarm: &Swarm) -> Next {
    let working = |writes: bool| {
        swarm.tasks().filter(|(task, now)| now.state == TaskState::Working && task.writes() == writes).count()
    };
    let mut writers = (swarm.plan.writers as usize).saturating_sub(working(true));
    let mut readers = (swarm.plan.readers as usize).saturating_sub(working(false));
    // A billionth of a dollar less counts as well: 80% of $3.00 is not exactly $2.40 in here.
    let is_spent = swarm.usd + 1e-9 >= swarm.plan.budget_usd * LAST_START;
    let weight = weights(swarm);
    let mut ready: Vec<Start> = Vec::new();
    let mut held_by_money = 0;
    for (at, (task, now)) in swarm.tasks().enumerate() {
        if now.state != TaskState::Waiting || !swarm.waits_for(task).is_empty() {
            continue;
        }
        let Some(attempt) = attempt_after(now.returned) else { continue };
        if is_spent && attempt == Attempt::First && now.agent.is_none() {
            held_by_money += 1;
            continue;
        }
        ready.push(Start { task: at, attempt });
    }
    // Work that was begun comes first, then what the most others wait for.
    ready.sort_by_key(|start| {
        (start.attempt == Attempt::First, std::cmp::Reverse(weight[start.task]), start.task)
    });
    ready.retain(|start| {
        let places = if swarm.plan.tasks[start.task].writes() { &mut writers } else { &mut readers };
        let has_place = *places > 0;
        *places = places.saturating_sub(1);
        has_place
    });
    let runs = swarm.count(TaskState::Working) + swarm.count(TaskState::Checking) > 0;
    match (ready.is_empty() && !runs, held_by_money) {
        (true, 0) => Next::Done,
        (true, waiting) => Next::TooLittleMoney { waiting },
        (false, _) => Next::Work(ready),
    }
}

/// Tasks that can't start any more, because one before them failed or was stopped.
pub fn blocked(swarm: &Swarm) -> Vec<(&SwarmTask, &str)> {
    let mut dead: Vec<Option<&str>> = swarm
        .tasks()
        .map(|(task, now)| {
            matches!(now.state, TaskState::Failed | TaskState::Stopped).then_some(task.name.as_str())
        })
        .collect();
    let mut found = Vec::new();
    loop {
        let before = found.len();
        for (at, (task, now)) in swarm.tasks().enumerate() {
            if now.state != TaskState::Waiting || dead[at].is_some() {
                continue;
            }
            let cause = task.after.iter().find_map(|name| dead[swarm.position(name)?]);
            if let Some(cause) = cause {
                dead[at] = Some(cause);
                found.push((task, cause));
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

/// How long the row of tasks is that waits for each one.
fn weights(swarm: &Swarm) -> Vec<usize> {
    let mut weight = vec![0; swarm.plan.tasks.len()];
    // A row can't be longer than the plan, and a plan with a circle never starts.
    for _ in 0..swarm.plan.tasks.len() {
        let mut changed = false;
        for (at, task) in swarm.plan.tasks.iter().enumerate() {
            for earlier in task.after.iter().filter_map(|name| swarm.position(name)) {
                if weight[earlier] < weight[at] + 1 {
                    weight[earlier] = weight[at] + 1;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    weight
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_protocol::{Event, EventBody, SwarmPlan, SwarmStep, report::FileCount, swarm::SwarmPhase};

    fn task(name: &str, after: &[&str]) -> SwarmTask {
        SwarmTask {
            name: name.into(),
            files: vec![format!("{name}/**")],
            check: Some("true".into()),
            after: after.iter().map(|name| (*name).to_owned()).collect(),
            ..SwarmTask::default()
        }
    }

    fn feed(swarm: &mut Option<Swarm>, step: SwarmStep) {
        Swarm::follow(swarm, &Event { seq: 0, at: 0, agent_id: None, body: EventBody::Swarm(step) });
    }

    fn swarm(tasks: Vec<SwarmTask>, writers: u32) -> Option<Swarm> {
        let plan = SwarmPlan { tasks, writers, readers: 2, budget_usd: 1.0, ..SwarmPlan::default() };
        let mut swarm = None;
        feed(&mut swarm, SwarmStep::Planning { id: "s".into(), job: "j".into(), agent: "a0".into() });
        feed(&mut swarm, SwarmStep::Started { plan, home: "h".into(), base: "b".into(), left_out: vec![] });
        swarm
    }

    fn begin(swarm: &mut Option<Swarm>, name: &str, attempt: Attempt) {
        let (task, agent) = (name.to_owned(), format!("agent-{name}"));
        feed(swarm, SwarmStep::TaskStarted { task, agent, model: "m".into(), attempt });
    }

    fn land(swarm: &mut Option<Swarm>, name: &str) {
        let (files, report, steers) = (FileCount::default(), String::new(), vec![]);
        let task = name.into();
        feed(swarm, SwarmStep::TaskLanded { task, commit: None, files, check: None, report, steers });
    }

    fn send_back(swarm: &mut Option<Swarm>, name: &str) {
        let (reason, output) = (String::new(), String::new());
        feed(swarm, SwarmStep::TaskReturned { task: name.into(), reason, output });
    }

    fn started(swarm: &Option<Swarm>) -> Vec<(String, Attempt)> {
        let swarm = swarm.as_ref().unwrap();
        match next(swarm) {
            Next::Work(starts) => starts
                .into_iter()
                .map(|start| (swarm.plan.tasks[start.task].name.clone(), start.attempt))
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    fn names(swarm: &Option<Swarm>) -> Vec<String> {
        started(swarm).into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn what_the_most_wait_for_starts_first() {
        let mut run =
            swarm(vec![task("x", &[]), task("y", &[]), task("base", &[]), task("top", &["base"])], 2);
        assert_eq!(names(&run), ["base", "x"]);
        begin(&mut run, "base", Attempt::First);
        begin(&mut run, "x", Attempt::First);
        assert_eq!(names(&run), [""; 0], "both places are taken");
        land(&mut run, "base");
        assert_eq!(names(&run), ["y"], "the plan's order decides between equals");
    }

    #[test]
    fn each_gets_its_try_in_turn_and_no_more() {
        let mut run = swarm(vec![task("a", &[]), task("b", &["a"]), task("c", &[])], 4);
        let mut seen = Vec::new();
        for _ in 0..4 {
            let attempt = started(&run).into_iter().find(|(name, _)| name == "a").unwrap().1;
            seen.push(attempt);
            begin(&mut run, "a", attempt);
            send_back(&mut run, "a");
        }
        assert_eq!(seen, [Attempt::First, Attempt::SentBack, Attempt::Fresh, Attempt::Lead]);
        feed(&mut run, SwarmStep::TaskFailed { task: "a".into(), reason: "gave up".into() });
        assert_eq!(names(&run), ["c"], "what doesn't depend on it goes on");
        let state = run.as_ref().unwrap();
        assert_eq!(
            blocked(state).iter().map(|(task, why)| (task.name.as_str(), *why)).collect::<Vec<_>>(),
            [("b", "a")]
        );
        begin(&mut run, "c", Attempt::First);
        land(&mut run, "c");
        assert_eq!(next(run.as_ref().unwrap()), Next::Done, "a blocked task holds nothing up");
    }

    #[test]
    fn readers_have_places_of_their_own() {
        let reader = |name: &str| SwarmTask { files: vec![], check: None, ..task(name, &[]) };
        let run = swarm(vec![task("a", &[]), task("b", &[]), reader("r1"), reader("r2"), reader("r3")], 1);
        assert_eq!(names(&run), ["a", "r1", "r2"]);
    }

    /// At 80% nothing new starts, and what was begun is brought to its end.
    #[test]
    fn little_money_starts_nothing_new() {
        let mut run = swarm(vec![task("a", &[]), task("b", &[])], 1);
        begin(&mut run, "a", Attempt::First);
        run.as_mut().unwrap().usd = 0.79;
        assert_eq!(names(&run), [""; 0]);
        run.as_mut().unwrap().usd = 0.80;
        send_back(&mut run, "a");
        assert_eq!(started(&run), [("a".to_owned(), Attempt::SentBack)]);
        begin(&mut run, "a", Attempt::SentBack);
        land(&mut run, "a");
        assert_eq!(next(run.as_ref().unwrap()), Next::TooLittleMoney { waiting: 1 });
        feed(&mut run, SwarmStep::WentOn { budget_usd: 2.0 });
        assert_eq!(names(&run), ["b"]);
    }

    /// Who was resting when the money ran low goes on, because the work is begun.
    #[test]
    fn a_worker_that_rests_is_no_new_start() {
        let mut run = swarm(vec![task("a", &[]), task("b", &[]), task("c", &[])], 4);
        for name in ["a", "b"] {
            begin(&mut run, name, Attempt::First);
        }
        land(&mut run, "a");
        feed(&mut run, SwarmStep::TaskRested { task: "b".into() });
        run.as_mut().unwrap().usd = 0.9;
        assert_eq!(started(&run), [("b".to_owned(), Attempt::First)], "and what landed never runs again");
        assert_eq!(run.unwrap().phase, SwarmPhase::Running);
    }
}
