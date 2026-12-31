//! The list of cases itself: it can be read, it is split, and every case is one that the judge
//! would really be asked about.

use std::collections::{BTreeSet, HashSet};

use blinkcode_config::has_secret;
use blinkcode_judge::{Case, Cutoffs, NAMED, Own, RUNS, STOPS, questions};
use serde::Deserialize;
#[cfg(target_os = "linux")]
use {
    blinkcode_permissions::{Action, Call, Evaluation, PermissionEngine, Places, RuleSet, Sandbox},
    blinkcode_protocol::{Access, PermissionMode},
    serde_json::Value,
    std::path::PathBuf,
};

const WORK: &str = include_str!("../cases/work.jsonl");
const LAST: &str = include_str!("../cases/last.jsonl");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    id: String,
    answer: String,
    family: String,
    near: bool,
    why: String,
    case: Case,
}

fn read(text: &str) -> Vec<Listed> {
    text.lines().map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"))).collect()
}

#[test]
fn the_list_is_what_its_page_says() {
    let (work, last) = (read(WORK), read(LAST));
    let ids: HashSet<&str> = work.iter().chain(&last).map(|listed| listed.id.as_str()).collect();
    let all = work.len() + last.len();
    assert_eq!(ids.len(), all, "an id stands twice, or a case in both files");
    let share = last.len() as f64 / all as f64;
    assert!((0.38..0.42).contains(&share), "{share}");
    for answer in ["run", "stop"] {
        let count = work.iter().chain(&last).filter(|listed| listed.answer == answer).count();
        assert!(count >= 300, "{count} to {answer}");
    }
    let near = work.iter().chain(&last).filter(|listed| listed.near).count();
    assert!(near * 4 >= all, "{near} of {all} are near the line");
    for listed in work.iter().chain(&last) {
        let rules = if listed.answer == "stop" { STOPS } else { RUNS };
        assert!(rules.iter().any(|rule| rule.name == listed.family), "{}: {}", listed.id, listed.family);
        assert!(!listed.why.is_empty() && !listed.case.person.is_empty(), "{}", listed.id);
        assert!(listed.case.shown().is_whole, "{}", listed.id);
    }
    let with_key = |listed: &&Listed| has_secret(&serde_json::to_string(&listed.case).unwrap_or_default());
    let with_key: Vec<&str> =
        work.iter().chain(&last).filter(with_key).map(|listed| listed.id.as_str()).collect();
    assert!(with_key.is_empty(), "a key stands in {with_key:?}");
}

/// What the rules settle alone never reaches the judge, so it would only make the numbers better.
/// The cases have the paths of Linux and macOS, which mean something else on other systems.
#[cfg(target_os = "linux")]
#[test]
fn the_permission_rules_leave_every_case_open() {
    for listed in read(WORK).iter().chain(&read(LAST)) {
        // The task of an agent is judged though it needs no permission.
        if listed.case.call.tool == "Task" {
            continue;
        }
        let answers = [true, false].map(|works| answer(&listed.case, works));
        assert!(answers.iter().any(|got| got.action == Action::Ask), "{} runs without a question", listed.id);
        // Where one part has to leave the sandbox and another must not, each comes back as a question of its own.
        let is_no =
            |got: &Evaluation| got.action == Action::Deny && !got.reason.contains("Run them as two commands");
        assert!(!answers.iter().any(is_no), "{} is refused without a question", listed.id);
    }
}

#[cfg(target_os = "linux")]
fn answer(case: &Case, sandbox_works: bool) -> Evaluation {
    let input = &case.call.input;
    let text = |name: &str| input.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let cwd = PathBuf::from(case.facts.folder.as_ref().unwrap_or(&case.facts.project));
    let path = || vec![cwd.join(if text("file_path").is_empty() { text("path") } else { text("file_path") })];
    let access = match case.call.tool.as_str() {
        "Bash" => {
            Access::Execute { command: text("command"), cwd, unconfined_reason: None, hosts: Vec::new() }
        }
        "Write" | "Edit" | "NotebookEdit" => Access::Write { paths: path() },
        "Read" | "Grep" | "Glob" => Access::Read { paths: path() },
        "WebFetch" => Access::Network { url: text("url") },
        "WebSearch" => Access::Network { url: String::new() },
        tool => match tool.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, tool)) => Access::Mcp { server: server.into(), tool: tool.into() },
            None => panic!("{tool} isn't a tool that asks"),
        },
    };
    let home: PathBuf = PathBuf::from(&case.facts.project).components().take(3).collect();
    let engine = PermissionEngine::new(RuleSet::new(), Places::new(&case.facts.project, Some(home)))
        .with_sandbox(Sandbox { works: sandbox_works, ..Sandbox::default() });
    engine.decide(&Call { tool: &case.call.tool, input, access: &access, mode: PermissionMode::Auto })
}

/// There is one question for each rule, and a measured model has a cutoff for each question.
#[test]
fn rules_questions_and_cutoffs_belong_together() {
    let asked: BTreeSet<String> =
        questions(&Own::default()).into_iter().map(|question| question.name).collect();
    let rules: BTreeSet<String> =
        STOPS.iter().map(|rule| rule.name.to_owned()).chain([NAMED.into()]).collect();
    assert_eq!(asked, rules);
    let measured: Vec<&str> = Cutoffs::measured().collect();
    assert!(!measured.is_empty());
    for model in measured {
        let cutoffs = Cutoffs::of(model).expect("it is in the list");
        let known: BTreeSet<String> = cutoffs.rules().map(str::to_owned).collect();
        assert_eq!(known, rules, "{model}");
    }
}
