//! The names of our tools, as people write them in the files of agents and skills.
//!
//! A list there can take a tool away. A name that means nothing then takes nothing away, so what can
//! be understood is understood, and what is almost a name is said.

use blinkcode_protocol::names_of_tool;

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

/// Tools of other programs whose work is only a part of what one of ours does. Taking that one away
/// would be more than was asked for, so it is said instead.
const PART_OF: [(&str, &str); 2] = [("LS", "Glob"), ("NotebookRead", "Read")];

/// Tools of Claude Code that have no counterpart here (https://code.claude.com/docs/en/tools-reference.md). A rule for one
/// is no slip of the pen, so it is never taken for one of ours with a name like it.
pub const THEIRS: [&str; 33] = [
    "Artifact",
    "Cd",
    "CodeHost",
    "CronCreate",
    "CronDelete",
    "CronList",
    "EndConversation",
    "EnterPlanMode",
    "EnterWorktree",
    "ExitWorktree",
    "ListAgents",
    "ListConnectors",
    "ListPlugins",
    "ListSkills",
    "LSP",
    "McpEvents",
    "Monitor",
    "propose_skills",
    "PushNotification",
    "ReadNotifications",
    "RemoteTrigger",
    "REPL",
    "ReportFindings",
    "ScheduleWakeup",
    "SearchMcpRegistry",
    "SearchPlugins",
    "SearchSkills",
    "SendFeedback",
    "SendMessage",
    "SendUserFile",
    "ShareOnboardingGuide",
    "WaitForMcpServers",
    "Workflow",
];

/// Whether another program has a tool of exactly this name that we don't have.
pub fn is_elsewhere(name: &str) -> bool {
    THEIRS.contains(&name)
}

/// The parameters of our tools that hold a text, a number or a switch, so that a rule can be about one of them, such as
/// `Task(model:opus)`. A test of the program holds this to what the tools take.
const PARAMETERS: [(&str, &[&str]); 19] = [
    (
        "Bash",
        &[
            "command",
            "description",
            "run_in_background",
            "timeout",
            "tty",
            "unconfined_reason",
            "wake_after",
            "wake_on",
        ],
    ),
    ("BashOutput", &["filter", "input", "shell_id", "timeout"]),
    ("Edit", &["file_path", "new_string", "old_string", "replace_all"]),
    ("ExitPlanMode", &["plan"]),
    ("Glob", &["path", "pattern"]),
    ("Grep", &["-C", "-i", "glob", "head_limit", "output_mode", "path", "pattern"]),
    ("KillShell", &["shell_id"]),
    ("NotebookEdit", &["cell_id", "cell_type", "edit_mode", "file_path", "new_source"]),
    ("ListMcpResources", &["query", "server"]),
    ("Notes", &["about", "action", "details", "note"]),
    ("Read", &["file_path", "limit", "offset", "pages"]),
    ("ReadMcpResource", &["server", "uri"]),
    ("RequestSecret", &["command", "label", "name", "page", "unconfined_reason", "why"]),
    ("Skill", &["args", "skill"]),
    (
        "Task",
        &["description", "isolation", "model", "prompt", "resume", "run_in_background", "subagent_type"],
    ),
    ("ToolSearch", &["query"]),
    ("WebFetch", &["offset", "url"]),
    ("WebSearch", &["query"]),
    ("Write", &["content", "file_path"]),
];

/// Whether a rule can be about this parameter of a tool of ours.
pub fn has_parameter(tool: &str, name: &str) -> bool {
    parameters(tool).contains(&name)
}

pub fn parameters(tool: &str) -> &'static [&'static str] {
    PARAMETERS.into_iter().find(|(known, _)| *known == tool).map_or(&[], |(_, names)| names)
}

/// The part of a rule that names the tool, such as `Bash` in `Bash(git *)`.
fn name_in(rule: &str) -> &str {
    rule.split('(').next().unwrap_or(rule).trim()
}

/// The rule with the name our tool has, in whatever case and by whoever's name it was written.
pub fn with_our_name(rule: &str) -> String {
    let name = name_in(rule);
    let same = |known: &&str| known.eq_ignore_ascii_case(name);
    match TOOLS.into_iter().find(|tool| names_of_tool(tool).iter().any(same)) {
        Some(ours) => rule.replacen(name, ours, 1),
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
    if name.contains('*') || name.starts_with("mcp__") || is_elsewhere(name) || TOOLS.contains(&ours.as_str())
    {
        return None;
    }
    let near = TOOLS.iter().find(|tool| distance(&name.to_lowercase(), &tool.to_lowercase()) == 1)?;
    Some((clean(name), near))
}
