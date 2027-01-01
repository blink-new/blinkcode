//! The names of our tools, as people write them in the files of agents and skills.
//!
//! A list there can take a tool away. A name that means nothing then takes nothing away, so what can
//! be understood is understood, and what is almost a name is said.

use crate::check::{clean, distance};

/// All tools of ours. A test of the program holds this list to what a session offers.
pub const TOOLS: [&str; 21] = [
    "AskUserQuestion",
    "Bash",
    "BashOutput",
    "Edit",
    "ExitPlanMode",
    "Glob",
    "Grep",
    "KillShell",
    "ListMcpResources",
    "NotebookEdit",
    "Notes",
    "Read",
    "ReadMcpResource",
    "RequestSecret",
    "Skill",
    "Task",
    "TodoWrite",
    "ToolSearch",
    "WebFetch",
    "WebSearch",
    "Write",
];

/// Names other programs have for the same tools.
const ELSEWHERE: [(&str, &str); 10] = [
    ("Agent", "Task"),
    ("ListMcpResourcesTool", "ListMcpResources"),
    ("MultiEdit", "Edit"),
    ("ReadMcpResourceTool", "ReadMcpResource"),
    ("TaskCreate", "TodoWrite"),
    ("TaskGet", "TodoWrite"),
    ("TaskList", "TodoWrite"),
    ("TaskOutput", "BashOutput"),
    ("TaskStop", "KillShell"),
    ("TaskUpdate", "TodoWrite"),
];

/// Tools of other programs whose work is only a part of what one of ours does. Taking that one away
/// would be more than was asked for, so it is said instead.
const PART_OF: [(&str, &str); 2] = [("LS", "Glob"), ("NotebookRead", "Read")];

/// The part of a rule that names the tool, such as `Bash` in `Bash(git *)`.
fn name_in(rule: &str) -> &str {
    rule.split('(').next().unwrap_or(rule).trim()
}

/// The rule with the name our tool has, in whatever case and by whoever's name it was written.
pub fn with_our_name(rule: &str) -> String {
    let name = name_in(rule);
    let ours = TOOLS.iter().map(|tool| (*tool, *tool)).chain(ELSEWHERE);
    match ours.into_iter().find(|(known, _)| known.eq_ignore_ascii_case(name)) {
        Some((_, ours)) => rule.replacen(name, ours, 1),
        None => rule.to_owned(),
    }
}

/// For a limit on a tool that is only a part of ours: its name, and ours.
pub(crate) fn part_of(rule: &str) -> Option<(&'static str, &'static str)> {
    PART_OF.into_iter().find(|(theirs, _)| theirs.eq_ignore_ascii_case(name_in(rule)))
}

/// For a name that nobody has and that is one letter away from a tool of ours: the name, and that
/// tool. Tools of servers come later and stay quiet.
pub(crate) fn misspelled(rule: &str) -> Option<(String, &'static str)> {
    let name = name_in(rule);
    let ours = with_our_name(name);
    if name.contains('*') || name.starts_with("mcp__") || TOOLS.contains(&ours.as_str()) {
        return None;
    }
    let near = TOOLS.iter().find(|tool| distance(&name.to_lowercase(), &tool.to_lowercase()) == 1)?;
    Some((clean(name), near))
}
