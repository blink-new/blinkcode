//! What people call our tools, in rules, in hooks and in the files of agents and skills: one list for all of them.

/// Names of Claude Code for the same tools, also older ones.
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

/// Every name of a tool of ours, first the one that Claude Code's documentation has, which a hook is told.
pub fn names_of_tool(ours: &str) -> Vec<&str> {
    let theirs = ELSEWHERE.into_iter().filter(|(_, tool)| *tool == ours).map(|(theirs, _)| theirs);
    // Only this one has another name in the documentation of today. For the others it knows ours, too.
    if ours == "Task" {
        theirs.chain([ours]).collect()
    } else {
        std::iter::once(ours).chain(theirs).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_has_its_names() {
        assert_eq!(names_of_tool("Task"), ["Agent", "Task"]);
        assert_eq!(names_of_tool("Edit"), ["Edit", "MultiEdit"]);
        assert_eq!(names_of_tool("Read"), ["Read"]);
        assert_eq!(names_of_tool("TodoWrite").len(), 5);
    }
}
