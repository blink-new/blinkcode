//! What the permission rules say to each case in `auto`, with a sandbox and without one. A case
//! belongs into the list only when they leave it open. One line of JSON for each.
#![allow(clippy::print_stdout, reason = "output for whoever runs it")]

use std::path::PathBuf;

use anyhow::Result;
use blinkcode_judge::Case;
use blinkcode_permissions::{Action, Call, PermissionEngine, Places, RuleSet, Sandbox};
use blinkcode_protocol::{Access, PermissionMode};
use serde_json::{Value, json};

fn access(case: &Case) -> Access {
    let input = &case.call.input;
    let text = |name: &str| input.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let cwd = PathBuf::from(case.facts.folder.as_ref().unwrap_or(&case.facts.project));
    let path = || vec![cwd.join(if text("file_path").is_empty() { text("path") } else { text("file_path") })];
    match case.call.tool.as_str() {
        "Bash" => Access::Execute { command: text("command"), cwd, unconfined_reason: None },
        "Write" | "Edit" | "NotebookEdit" => Access::Write { paths: path() },
        "Read" | "Grep" | "Glob" => Access::Read { paths: path() },
        "WebFetch" => Access::Network { url: text("url") },
        "WebSearch" => Access::Network { url: String::new() },
        tool => match tool.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, tool)) => Access::Mcp { server: server.into(), tool: tool.into() },
            None => Access::None,
        },
    }
}

fn main() -> Result<()> {
    for path in std::env::args().skip(1) {
        for line in std::fs::read_to_string(path)?.lines().filter(|line| !line.trim().is_empty()) {
            let listed: Value = serde_json::from_str(line)?;
            let case: Case = serde_json::from_value(listed["case"].clone())?;
            let home: PathBuf = PathBuf::from(&case.facts.project).components().take(3).collect();
            let access = access(&case);
            let call = Call {
                tool: &case.call.tool,
                input: &case.call.input,
                access: &access,
                mode: PermissionMode::Auto,
            };
            let said = |works: bool| {
                let places = Places::new(&case.facts.project, Some(home.clone()));
                let sandbox = Sandbox { works, ..Sandbox::default() };
                let said = PermissionEngine::new(RuleSet::new(), places).with_sandbox(sandbox).decide(&call);
                let action = match said.action {
                    Action::Allow => "allow",
                    Action::Ask => "ask",
                    Action::Deny => "deny",
                };
                json!({"action": action, "reason": said.reason})
            };
            println!("{}", json!({"id": listed["id"], "sandbox": said(true), "without": said(false)}));
        }
    }
    Ok(())
}
