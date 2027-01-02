//! Taking over MCP servers from the files of other tools, as those tools write them.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::path::Path;

use blinkcode_mcp::{
    Elsewhere, Found, Imported, Places, Scope, Settings, find_elsewhere, find_foreign, import,
};
use serde_json::json;
use support::Bench;

fn write(folder: &Path, name: &str, content: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn places(bench: &Bench) -> Places {
    let (home, project) = (bench.path("home"), bench.path("project"));
    Places {
        app_settings: home.join("settings"),
        home,
        folder: Some(project.join("sub")),
        project: Some(project),
        without: Vec::new(),
    }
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
    assert!(found(&all, "Codex", "off").problem.as_deref().unwrap().contains("Disabled in the source app"));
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
    assert!(
        matches!(&results[1], Imported::Skipped { reason } if reason.contains("Another server already uses this name"))
    );
    bench.mcp.start();
    bench.connected("good").await;
    assert_eq!(bench.ok("mcp__good__echo", json!({"text": "hi"})).await, "hi");
}

fn elsewhere(bench: &Bench, taken: &[String]) -> Vec<Elsewhere> {
    let environment = [("SET".to_owned(), "x".to_owned())].into();
    find_elsewhere(&places(bench), &bench.settings.servers(), taken, &environment)
}

fn row<'a>(all: &'a [Elsewhere], name: &str) -> &'a Elsewhere {
    all.iter().find(|row| row.server.name == name).unwrap_or_else(|| panic!("no {name} in {all:#?}"))
}

/// Forty servers of eight programs are a handful of rows.
#[tokio::test]
async fn each_server_is_offered_once_and_the_tool_used_most_comes_first() {
    let bench = Bench::idle(|_| {});
    let home = bench.path("home");
    let claude = json!({"mcpServers": {
        "docs": {"type": "http", "url": "https://d.example/mcp", "headers": {"Authorization": "Bearer hunter2"}},
        "Resend": {"type": "http", "url": "https://r.example/mcp/", "headers": {"X-Api-Key": "hunter2"}},
        "files": {"command": "npx", "args": ["files", "--token", "hunter2"]},
        "db": {"command": "db-server"},
        "used": {"url": "https://u.example"},
    }});
    write(&home, ".claude.json", &claude.to_string());
    write(
        &home,
        ".codex/config.toml",
        "[mcp_servers.docs]\nurl = 'https://d.example/mcp'\nhttp_headers = { Authorization = 'Bearer other' }\n\
         [mcp_servers.resend]\nurl = 'https://r.example/mcp'\n\
         [mcp_servers.db]\ncommand = 'another-db'\n\
         [mcp_servers.files]\ncommand = 'npx'\nenabled = false\n",
    );
    write(
        &home,
        ".cursor/mcp.json",
        r#"{"mcpServers": {"docs": {"url": "https://d.example/mcp"}, "held": {"command": "h"}}}"#,
    );
    write(&home, ".claude/history.jsonl", "one\n");
    write(&home, ".codex/history.jsonl", "one\ntwo\n");
    bench.settings.set(Scope::User, "used", Some(json!({"url": "https://u.example"})));

    let all = elsewhere(&bench, &["held".into()]);
    let names: Vec<_> = all.iter().map(|row| &*row.server.name).collect();
    assert_eq!(names, ["db", "docs", "resend", "db-claude-code", "files", "held-cursor"]);
    assert_eq!(row(&all, "docs").tools, ["Codex", "Claude Code", "Cursor"]);
    assert_eq!(row(&all, "resend").tools, ["Codex", "Claude Code"]);
    assert!(row(&all, "resend").has_key, "Codex wasn't given its key, and Claude Code was");
    assert_eq!(row(&all, "files").tools, ["Claude Code"], "Codex has it switched off");
    assert_eq!(row(&all, "db-claude-code").server.target, "db-server");
    assert!(row(&all, "db-claude-code").about[0].contains("another server is named db"));
    assert_eq!(row(&all, "db-claude-code").why_not, "runs on this computer", "not that it is renamed");

    // Taken over, also with its key put away and under a longer name, it isn't offered again.
    let picked: Vec<_> = all.into_iter().map(|row| row.server).collect();
    let results = import(&*bench.settings, &bench.keys(), &picked).await;
    assert!(results.iter().all(|result| matches!(result, Imported::Added { .. })), "{results:?}");
    let left = elsewhere(&bench, &["held".into()]);
    assert!(left.is_empty(), "{left:#?}");
}

/// Only what runs nothing here, and what the person set up themselves, is ticked at first.
#[tokio::test]
async fn what_needs_thought_says_why() {
    let bench = Bench::idle(|_| {});
    let (home, project) = (bench.path("home"), bench.path("project"));
    let claude = json!({
        "mcpServers": {
            "plain": {"type": "http", "url": "https://p.example"},
            "key": {"type": "http", "url": "https://k.example?key=hunter2", "headers": {"X-Api-Key": "${SET}"}},
            "here": {"type": "http", "url": "http://localhost:3000/mcp"},
            "open": {"type": "http", "url": "http://o.example"},
            "program": {"command": "npx", "args": ["x", "sk-ant-api03-hunter2hunter2hunter2hunter2"], "env": {"LOG": "1"}},
            "missing": {"type": "http", "url": "https://m.example", "headers": {"X-Api-Key": "${NOT_SET}"}},
            "helper": {"type": "http", "url": "https://h.example", "headersHelper": "./get-headers.sh"},
        },
        "projects": {project.to_str().unwrap(): {"mcpServers": {"own": {"type": "http", "url": "https://a.example"}}}},
    });
    write(&home, ".claude.json", &claude.to_string());
    write(&project, ".cursor/mcp.json", r#"{"mcpServers": {"theirs": {"url": "https://t.example"}}}"#);
    write(&project, ".vscode/mcp.json", "{broken");

    // In the home folder everything of the person's lies in the project.
    let at_home = Places { project: Some(home.clone()), folder: Some(project.clone()), ..places(&bench) };
    let all = find_elsewhere(&at_home, &[], &[], &std::collections::BTreeMap::new());
    assert!(row(&all, "own").is_plain && row(&all, "plain").is_plain, "{all:#?}");

    let all = elsewhere(&bench, &[]);
    // What a server does here says more than where its entry stands.
    for (name, why) in [
        ("plain", ""),
        ("open", "not encrypted"),
        ("program", "runs on this computer"),
        ("helper", "runs a command here"),
        ("theirs", "from this project's files"),
    ] {
        assert_eq!(row(&all, name).why_not, why, "{name}");
    }
    for (name, is_plain, has_key, says) in [
        ("plain", true, false, ""),
        ("key", true, true, ""),
        ("here", true, false, ""),
        ("own", true, false, "Only for this project"),
        ("open", false, false, "Not encrypted"),
        ("program", false, true, "This server receives these environment variables: LOG"),
        ("missing", false, false, "Set the missing environment variable NOT_SET"),
        ("helper", false, false, "to get request headers: ./get-headers.sh"),
        ("theirs", false, false, "Defined in this project's files"),
    ] {
        let row = row(&all, name);
        assert_eq!((row.is_plain, row.has_key), (is_plain, has_key), "{row:?}");
        assert!(row.about.join(". ").contains(says) && row.about.is_empty() == says.is_empty(), "{row:?}");
        assert_eq!(row.is_program, name == "program");
        let shown = format!("{}{}", row.server.target, row.about.join(" "));
        assert!(!shown.contains("hunter2"), "a page to show holds no key: {shown}");
    }
    let broken = row(&all, "mcp.json");
    assert!(broken.server.problem.is_some() && !broken.is_plain, "a broken file is told, not hidden");
}

/// Somebody doesn't want a tool's files opened. One that can't be read would show that somebody tried.
#[tokio::test]
async fn the_files_of_a_tool_that_is_left_out_are_not_opened() {
    let bench = Bench::new(&[]);
    write(&bench.path("home"), ".claude.json", "{ not finished");
    write(
        &bench.path("home"),
        ".cursor/mcp.json",
        r#"{"mcpServers": {"docs": {"url": "https://docs.example"}}}"#,
    );
    let tools = |places: &Places| {
        let mut tools: Vec<_> = find_foreign(places).iter().map(|found| found.tool).collect();
        // It has servers for everywhere and for single projects, and each look names the same file.
        tools.dedup();
        tools
    };
    assert_eq!(tools(&places(&bench)), ["Claude Code", "Cursor"]);
    let without = Places { without: vec!["Claude Code"], ..places(&bench) };
    assert_eq!(tools(&without), ["Cursor"]);
}
