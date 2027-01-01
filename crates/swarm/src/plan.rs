//! Looks at a plan before a person sees it, and once more before it starts, because the person can
//! change it. What is wrong is told in words that say how to put it right.

use std::path::Path;

use blinkcode_protocol::SwarmPlan;

use crate::Claim;

/// More tasks than this are no plan anybody can read.
pub const MOST_TASKS: usize = 200;
/// The most agents that work at the same time.
pub const MOST_AT_ONCE: u32 = 64;
/// What a name may be long.
const LONGEST_NAME: usize = 32;
/// Words that mean something else where a task can be named.
const TAKEN: [&str; 8] = ["all", "lead", "readers", "repairs", "result", "review", "swarm", "you"];

/// What came of looking at a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judgement {
    Good,
    /// The job doesn't split into two parts that can be checked apart.
    OneAgent(String),
    /// Everything that is wrong with it, not only the first thing.
    Faults(Vec<String>),
}

/// Brings a plan into the form the rest relies on: no blanks around names and files, folders of
/// the project with a slash at the end, numbers inside their limits.
pub fn tidy(plan: &mut SwarmPlan, project: &Path) {
    let trim = |text: &mut String| *text = text.trim().to_owned();
    let command = |check: &mut Option<String>| {
        check.iter_mut().for_each(trim);
        check.take_if(|check| check.is_empty());
    };
    command(&mut plan.check);
    plan.writers = plan.writers.clamp(1, MOST_AT_ONCE);
    plan.readers = plan.readers.clamp(1, MOST_AT_ONCE);
    for task in &mut plan.tasks {
        trim(&mut task.name);
        trim(&mut task.goal);
        command(&mut task.check);
        task.after.iter_mut().for_each(trim);
        task.after.sort();
        task.after.dedup();
        for file in &mut task.files {
            trim(file);
            // Joining an absolute path would leave the project. The check refuses those.
            if Claim::parse(file).is_ok() && !file.ends_with('/') && project.join(&*file).is_dir() {
                file.push('/');
            }
        }
        task.files.retain(|file| !file.is_empty());
    }
}

pub fn judge(plan: &SwarmPlan) -> Judgement {
    let mut faults = Vec::new();
    if plan.tasks.len() > MOST_TASKS {
        return Judgement::Faults(vec![format!(
            "{} tasks are too many; {MOST_TASKS} are allowed. Make them larger.",
            plan.tasks.len()
        )]);
    }
    if !plan.budget_usd.is_finite() || plan.budget_usd <= 0.0 {
        faults.push("The limit in dollars must be above zero.".into());
    }
    if !plan.check.as_deref().is_none_or(is_plain) {
        faults.push(format!("The check of the whole has to be {PLAIN}."));
    }
    let claims = each_alone(plan, &mut faults);
    let follows = order(plan, &mut faults);
    if let Some(circle) = circle(plan) {
        faults.push(format!("These tasks wait for each other, so none could start: {circle}."));
    }
    if !faults.is_empty() {
        return Judgement::Faults(faults);
    }
    let together = |a: usize, b: usize| !follows[a][b] && !follows[b][a];
    for a in 0..plan.tasks.len() {
        for b in a + 1..plan.tasks.len() {
            let same =
                claims[a].iter().find_map(|one| Some((one, claims[b].iter().find(|two| one.overlaps(two))?)));
            if let Some((one, two)) = same.filter(|_| together(a, b)) {
                let (a, b) = (&plan.tasks[a].name, &plan.tasks[b].name);
                let files = if one == two {
                    format!("`{}`", one.as_str())
                } else {
                    format!("`{}` and `{}`, which can be the same file", one.as_str(), two.as_str())
                };
                faults.push(format!(
                    "{a} and {b} would run at the same time and both change {files}. Give each file to one \
                     task, or let {b} come after {a}."
                ));
            }
        }
    }
    if !faults.is_empty() {
        return Judgement::Faults(faults);
    }
    let checked: Vec<usize> = (0..plan.tasks.len()).filter(|at| plan.tasks[*at].check.is_some()).collect();
    if !checked.iter().any(|a| checked.iter().any(|b| a != b && together(*a, *b))) {
        return Judgement::OneAgent(match checked.len() {
            0 | 1 => "It has fewer than two parts that can be checked by themselves.".into(),
            _ => "Its parts come one after the other, so nothing would run side by side.".into(),
        });
    }
    Judgement::Good
}

/// What each task must have by itself. Gives the claims of each.
fn each_alone(plan: &SwarmPlan, faults: &mut Vec<String>) -> Vec<Vec<Claim>> {
    let mut claims = Vec::new();
    for (at, task) in plan.tasks.iter().enumerate() {
        let name = &task.name;
        if !is_name(name) {
            faults.push(format!(
                "`{name}` is no name for a task. Use up to {LONGEST_NAME} small letters, digits and dashes, \
                 beginning with a letter."
            ));
        } else if TAKEN.contains(&name.as_str()) {
            faults.push(format!("`{name}` means something else here. Choose another name for the task."));
        } else if plan.tasks[..at].iter().any(|earlier| earlier.name == *name) {
            faults.push(format!("Two tasks are named {name}."));
        }
        if task.goal.is_empty() {
            faults.push(format!("{name} has no goal."));
        }
        if task.writes() && task.check.is_none() {
            faults.push(format!("{name} changes files, so it needs a command that proves it."));
        }
        if !task.check.iter().chain(&task.files).all(|text| is_plain(text)) {
            faults.push(format!("{name}: its check and each of its files have to be {PLAIN}."));
        }
        let mut own = Vec::new();
        for file in &task.files {
            match Claim::parse(file) {
                Ok(claim) => own.push(claim),
                Err(why) => faults.push(format!("{name}: {why}.")),
            }
        }
        claims.push(own);
    }
    claims
}

const PLAIN: &str = "one line without hidden characters";

/// A person reads the commands and files of a plan before they say yes. So nothing in them may be
/// swallowed or turned around by a terminal, or look like the next line.
fn is_plain(text: &str) -> bool {
    // U+200D may stay: it holds the parts of an emoji together.
    let is_hidden = |letter: char| {
        matches!(letter, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200c}' | '\u{feff}')
            || matches!(letter, '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
            // Empty letters of Korean, and a copy of ASCII that nothing shows.
            || matches!(letter, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{e0000}'..='\u{e007f}')
    };
    !text.chars().any(|letter| letter.is_control() || is_hidden(letter))
}

/// Windows makes no folder with these names, nor with one of them and a number behind it.
const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "com", "lpt"];

/// The name of a task is also a word of a command, a folder and part of a sentence.
fn is_name(name: &str) -> bool {
    let is_device = match name.strip_suffix(|last: char| last.is_ascii_digit()) {
        Some(device) => DEVICES[4..].contains(&device),
        None => DEVICES[..4].contains(&name),
    };
    !is_device
        && name.len() <= LONGEST_NAME
        && name.starts_with(|first: char| first.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `follows[a][b]`: `a` starts only after `b` has landed, directly or through others.
fn order(plan: &SwarmPlan, faults: &mut Vec<String>) -> Vec<Vec<bool>> {
    let count = plan.tasks.len();
    let mut follows = vec![vec![false; count]; count];
    for (at, task) in plan.tasks.iter().enumerate() {
        for earlier in &task.after {
            match plan.tasks.iter().position(|other| other.name == *earlier) {
                Some(earlier) => follows[at][earlier] = true,
                None => {
                    faults.push(format!("{} comes after {earlier}, and there is no such task.", task.name))
                }
            }
        }
    }
    for through in 0..count {
        let reached = follows[through].clone();
        for from in follows.iter_mut().filter(|from| from[through]) {
            from.iter_mut().zip(&reached).for_each(|(known, more)| *known |= more);
        }
    }
    follows
}

/// The shortest way from a task to itself, where each waits for the next, such as `a, b, a`.
fn circle(plan: &SwarmPlan) -> Option<String> {
    let before = |at: usize| {
        plan.tasks[at].after.iter().filter_map(|name| plan.tasks.iter().position(|task| task.name == *name))
    };
    let from = |start: usize| {
        let mut came: Vec<Option<usize>> = vec![None; plan.tasks.len()];
        let mut open = std::collections::VecDeque::from([start]);
        while let Some(at) = open.pop_front() {
            for next in before(at) {
                if next == start {
                    let mut way = vec![start];
                    let mut back = at;
                    while back != start {
                        way.push(back);
                        back = came[back]?;
                    }
                    way.push(start);
                    way.reverse();
                    return Some(way);
                }
                if came[next].is_none() {
                    came[next] = Some(at);
                    open.push_back(next);
                }
            }
        }
        None
    };
    let way = (0..plan.tasks.len()).filter_map(from).min_by_key(Vec::len)?;
    Some(way.into_iter().map(|at| plan.tasks[at].name.as_str()).collect::<Vec<_>>().join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_protocol::SwarmTask;

    fn task(name: &str, files: &[&str], after: &[&str]) -> SwarmTask {
        SwarmTask {
            name: name.into(),
            goal: format!("do {name}"),
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            check: Some(format!("test {name}")),
            after: after.iter().map(|name| (*name).to_owned()).collect(),
            ..SwarmTask::default()
        }
    }

    fn plan(tasks: Vec<SwarmTask>) -> SwarmPlan {
        SwarmPlan { tasks, writers: 4, readers: 8, budget_usd: 3.0, ..SwarmPlan::default() }
    }

    fn faults(tasks: Vec<SwarmTask>) -> String {
        match judge(&plan(tasks)) {
            Judgement::Faults(faults) => faults.join("\n"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn three_parts_without_a_shared_file_are_a_plan() {
        let tasks = vec![
            task("a", &["a/**"], &[]),
            task("b", &["b/**"], &[]),
            task("docs", &["docs/**"], &["a", "b"]),
        ];
        assert_eq!(judge(&plan(tasks)), Judgement::Good);
    }

    #[test]
    fn two_that_run_together_never_own_one_file() {
        let shared = faults(vec![task("a", &["src/**"], &[]), task("b", &["src/b.rs"], &[])]);
        assert!(shared.contains("a and b would run at the same time"), "{shared}");
        assert!(shared.contains("`src/**` and `src/b.rs`"), "{shared}");
        // Through a third one they come one after the other.
        let tasks = vec![
            task("a", &["src/**"], &[]),
            task("x", &["x/**"], &["a"]),
            task("b", &["src/b.rs"], &["x"]),
            task("y", &["y/**"], &[]),
        ];
        assert_eq!(judge(&plan(tasks)), Judgement::Good);
    }

    #[test]
    fn a_circle_is_named() {
        let tasks = vec![
            task("a", &["a"], &["c"]),
            task("b", &["b"], &["a"]),
            task("c", &["c"], &["b"]),
            task("d", &["d"], &["a"]),
        ];
        let text = faults(tasks);
        assert!(text.contains("none could start: a, c, b, a."), "{text}");
        assert!(faults(vec![task("a", &["a"], &["a"]), task("b", &["b"], &[])]).contains("a, a"));
    }

    #[test]
    fn everything_wrong_is_told_at_once() {
        let mut blind = task("blind", &["x"], &["nobody"]);
        blind.check = None;
        let mut empty = task("Fix: foo..bar", &["../y"], &[]);
        empty.goal.clear();
        let text = faults(vec![blind, empty, task("all", &["z"], &[]), task("blind", &["q"], &[])]);
        for part in [
            "blind changes files, so it needs a command",
            "after nobody, and there is no such task",
            "`Fix: foo..bar` is no name",
            "has no goal",
            "leads out of the project",
            "`all` means something else",
            "Two tasks are named blind",
        ] {
            assert!(text.contains(part), "{part} is missing in:\n{text}");
        }
    }

    /// What the person says yes to is what runs: no line break that hides the rest, no escape
    /// sequence, and no letter that turns the direction around.
    #[test]
    fn nothing_in_a_plan_can_hide() {
        for hidden in
            ["true\nrm -rf src", "rm -rf src\r true", "true\u{1b}[8m; rm src", "x\u{202e}y", "a\u{200b}b"]
        {
            let mut bad = task("a", &["a/**"], &[]);
            bad.check = Some(hidden.into());
            assert!(faults(vec![bad, task("b", &["b"], &[])]).contains("a: its check"), "{hidden:?}");
            assert!(
                faults(vec![task("a", &[hidden], &[]), task("b", &["b"], &[])]).contains("hidden characters")
            );
            let mut whole = plan(vec![task("a", &["a"], &[]), task("b", &["b"], &[])]);
            whole.check = Some(hidden.into());
            assert!(matches!(judge(&whole), Judgement::Faults(_)), "{hidden:?}");
        }
        for hidden in [
            '\u{61c}',
            '\u{115f}',
            '\u{1160}',
            '\u{180e}',
            '\u{200c}',
            '\u{3164}',
            '\u{e0000}',
            '\u{e0041}',
            '\u{e007f}',
        ] {
            assert!(!is_plain(&format!("cargo{hidden} test")), "{hidden:?}");
        }
        assert!(is_plain("cargo test -p größe -- --exact 'é 👩‍💻 한글'"));
    }

    /// AGENT-145: a name becomes a folder and a ref, on every system. One that can't is refused
    /// before Git runs.
    #[test]
    fn a_name_that_can_not_be_a_folder_is_refused() {
        let long = "a".repeat(300);
        for bad in ["fix: foo..bar", "CON", "con", "nul", "com1", "feat/x", "-x", "", "a b", "ä", &long] {
            assert!(!is_name(bad), "{bad}");
        }
        for good in ["orders", "com", "con-1", "console", "lpt12", "a"] {
            assert!(is_name(good), "{good}");
        }
    }

    #[test]
    fn what_can_not_run_side_by_side_is_for_one_agent() {
        assert!(matches!(judge(&plan(vec![task("a", &["a"], &[])])), Judgement::OneAgent(_)));
        assert!(matches!(judge(&plan(vec![])), Judgement::OneAgent(_)));
        let row = vec![task("a", &["a"], &[]), task("b", &["b"], &["a"])];
        assert!(matches!(judge(&plan(row)), Judgement::OneAgent(why) if why.contains("one after the other")));
        let mut reader = task("look", &[], &[]);
        reader.check = None;
        let with_reader = vec![reader, task("a", &["a"], &[])];
        assert!(matches!(judge(&plan(with_reader)), Judgement::OneAgent(_)));
    }

    #[test]
    fn folders_of_the_project_get_their_slash() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder.path().join("my.app")).unwrap();
        let mut plan = plan(vec![task(" a ", &[" my.app ", "b.rs", " "], &["b", "b"])]);
        plan.check = Some("  ".into());
        plan.writers = 900;
        tidy(&mut plan, folder.path());
        assert_eq!(plan.tasks[0].files, ["my.app/", "b.rs"]);
        assert_eq!((plan.tasks[0].name.as_str(), plan.tasks[0].after.len()), ("a", 1));
        assert_eq!((plan.check, plan.writers), (None, MOST_AT_ONCE));
    }

    #[test]
    fn the_largest_plan_is_judged_at_once() {
        let tasks: Vec<SwarmTask> = (0..MOST_TASKS)
            .map(|n| {
                task(&format!("t{n}"), &[&format!("src/{n}/**")], &if n > 1 { vec!["t0"] } else { vec![] })
            })
            .collect();
        let start = std::time::Instant::now();
        assert_eq!(judge(&plan(tasks)), Judgement::Good);
        assert!(start.elapsed().as_millis() < 1_000);
    }
}
