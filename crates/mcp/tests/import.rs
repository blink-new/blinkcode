//! Taking over MCP servers from the files of other tools, as those tools write them.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::path::Path;

use blinkcode_mcp::{Found, Imported, Places, Scope, Settings, find_foreign, import};
use serde_json::json;
use support::Bench;

fn write(folder: &Path, name: &str, content: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn places(bench: &Bench) -> Places {
    let (home, project) = (bench.path("home"), bench.path("project"));
    Places { app_settings: home.join("settings"), home, project: Some(project) }
}

fn found<'a>(all: &'a [Found], tool: &str, name: &str) -> &'a Found {
    all.iter()
        .find(|found| found.tool == tool && found.name == name)
        .unwrap_or_else(|| panic!("no {name} in {all:#?}"))
}

/// CC-015, CC-812, CX-115, AG-067
#[tokio::test]
async fn servers_of_every_tool_are_found_in_their_own_form() {
    let bench = Bench::idle(|_| {});
    let (home, project) = (bench.path("home"), bench.path("project"));
    let claude = json!({
        "mcpServers": {"mine": {"type": "stdio", "command": "a", "args": ["--key", "hunter2"], "env": {}}},
        "projects": {project.to_str().unwrap(): {"mcpServers": {"here": {"type": "http", "url": "https://a.example"}}},
                     "/elsewhere": {"mcpServers": {"not-here": {"command": "b"}}}}
    });
    write(&home, ".claude.json", &claude.to_string());
    write(
        &home,
        "settings/Claude/claude_desktop_config.json",
        r#"{"mcpServers": {"my files": {"command": "npx"}}}"#,
    );
    write(
        &home,
        ".codex/config.toml",
        "model = 'x'\n[mcp_servers.docs]\nurl = 'https://d.example/mcp'\nbearer_token_env_var = 'DOCS'\ntool_timeout_sec = 1.5\n\
         [mcp_servers.local]\ncommand = 'node'\nargs = ['s.js']\nenv_vars = ['HOME']\nenabled_tools = ['a']\n\
         [mcp_servers.off]\ncommand = 'x'\nenabled = false\n",
    );
    write(
        &home,
        ".gemini/settings.json",
        r#"{"mcpServers": {"g": {"httpUrl": "https://g.example", "includeTools": ["t"]}}}"#,
    );
    write(
        &home,
        ".codeium/windsurf/mcp_config.json",
        r#"{"mcpServers": {"w": {"serverUrl": "https://w.example"}}}"#,
    );
    write(
        &home,
        ".config/opencode/opencode.json",
        r#"{"mcp": {"o": {"type": "local", "command": ["bun", "x"], "environment": {"K": "{env:K}"}},
                    "r": {"type": "remote", "url": "https://r.example", "enabled": true}}}"#,
    );
    write(
        &project,
        ".vscode/mcp.json",
        "{ // team\n \"servers\": {\"v\": {\"type\": \"stdio\", \"command\": \"${workspaceFolder}/s\"},\n \"asks\": {\"command\": \"x\", \"env\": {\"T\": \"${input:t}\"}}, } }",
    );
    write(&project, ".cursor/mcp.json", "{broken");

    let all = find_foreign(&places(&bench));
    let mine = found(&all, "Claude Code", "mine");
    assert_eq!((mine.scope, mine.target.as_str()), (Scope::User, "a --key '…'"));
    assert!(!serde_json::to_string(&all).unwrap().contains("hunter2"), "a list to show holds no key");
    assert_eq!(found(&all, "Claude Code", "here").scope, Scope::Local);
    assert!(all.iter().all(|found| found.name != "not-here"));
    assert_eq!(found(&all, "Claude Desktop", "my-files").target, "npx");
    assert_eq!(
        found(&all, "Codex", "docs").definition,
        json!({"url": "https://d.example/mcp", "headers": {"Authorization": "Bearer ${DOCS}"}, "timeout": 1500})
    );
    assert_eq!(
        found(&all, "Codex", "local").definition,
        json!({"args": ["s.js"], "enabledTools": ["a"], "command": "node", "env": {"HOME": "${HOME}"}})
    );
    assert!(found(&all, "Codex", "off").problem.as_deref().unwrap().contains("switched off"));
    assert_eq!(found(&all, "Gemini CLI", "g").definition["type"], "http");
    assert_eq!(found(&all, "Windsurf", "w").target, "https://w.example");
    assert_eq!(
        found(&all, "OpenCode", "o").definition,
        json!({"env": {"K": "${K}"}, "command": "bun", "args": ["x"]})
    );
    assert_eq!(found(&all, "OpenCode", "r").target, "https://r.example");
    assert_eq!(found(&all, "VS Code", "v").definition["command"], "${BLINKCODE_PROJECT_DIR}/s");
    assert!(found(&all, "VS Code", "asks").problem.as_deref().unwrap().contains("${input:t}"));
    assert!(found(&all, "Cursor", "").problem.is_some(), "a broken file is told, not hidden");

    let first = import(&*bench.settings, &bench.keys(), &all).await;
    let added = first.iter().filter(|result| matches!(result, Imported::Added { .. })).count();
    assert_eq!(added, all.iter().filter(|found| found.problem.is_none()).count());
    let entries = bench.settings.servers().len();
    let second = import(&*bench.settings, &bench.keys(), &all).await;
    assert!(second.iter().all(|result| !matches!(result, Imported::Added { .. })));
    assert_eq!(bench.settings.servers().len(), entries, "importing twice adds nothing twice");
}

#[tokio::test]
async fn an_imported_server_works_and_never_replaces_one() {
    let bench = Bench::idle(|_| {});
    let entry = json!({"mcpServers": {"good": bench.server("good"), "taken": {"command": "other"}}});
    write(&bench.path("home"), ".cursor/mcp.json", &entry.to_string());
    bench.settings.set(Scope::User, "taken", Some(json!({"command": "mine"})));
    let results = import(&*bench.settings, &bench.keys(), &find_foreign(&places(&bench))).await;
    assert!(matches!(&results[0], Imported::Added { .. }));
    assert!(matches!(&results[1], Imported::Skipped { reason } if reason.contains("another server")));
    bench.mcp.start();
    bench.connected("good").await;
    assert_eq!(bench.ok("mcp__good__echo", json!({"text": "hi"})).await, "hi");
}
