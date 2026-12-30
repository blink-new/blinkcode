//! MCP servers inside a run: real server programs, and a scripted model that calls their tools.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::time::{Duration, Instant};

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

/// A program that is an MCP server. The word after it says how it behaves.
fn test_server() -> String {
    let test = std::env::current_exe().unwrap();
    let name = format!("examples/mcp_test_server{}", std::env::consts::EXE_SUFFIX);
    let found = test.ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file());
    let found = found.expect("build it with `cargo build -p blinkcode-mcp --example mcp_test_server`");
    found.to_str().unwrap().to_owned()
}

fn servers(all: &[(&str, &str)]) -> String {
    let entries: serde_json::Map<String, Value> = all
        .iter()
        .map(|(name, manner)| ((*name).to_owned(), json!({"command": test_server(), "args": [manner]})))
        .collect();
    json!({ "mcpServers": entries }).to_string()
}

fn call(id: &str, name: &str, input: Value) -> Reply {
    Reply::tool_calls(&[(id, name, input)])
}

fn names(request: &Value) -> Vec<&str> {
    let tools = request["tools"].as_array().unwrap();
    tools.iter().map(|tool| tool["function"]["name"].as_str().unwrap()).collect()
}

/// F-0322: added in the shell, used in a run, and gone when the run is over.
#[tokio::test]
async fn a_server_that_was_added_answers_a_call() {
    let stage = Stage::new([]).await;
    let log = stage.home.path().join("log");
    let variable = format!("LOG={}", log.display());
    let added = stage.run(&["mcp", "add", "notes", "-e", &variable, "--", &test_server(), "good"]).await;
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    stage.model.push(call("c1", "mcp__notes__echo", json!({"text": "buy bread"})));
    stage.model.push(Reply::text("Noted."));
    let ended = stage.run(&["-p", "note it", "--permission-mode", "bypass"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Noted.\n"), "{}", ended.stderr);
    let asked = stage.asked();
    assert!(names(&asked[0]).contains(&"mcp__notes__echo"));
    assert!(last_text(&asked[1]).contains("buy bread"));
    assert!(std::fs::read_to_string(log).unwrap().contains("tools/call"));
}

/// F-0061, F-0326: a file made for Claude Code works as it is, after the yes.
#[tokio::test]
async fn a_projects_own_file_brings_its_server_after_the_yes() {
    let stage = Stage::new([Reply::text("a"), Reply::text("b"), Reply::text("c")]).await;
    let log = stage.home.path().join("log");
    let entry = json!({"type": "stdio", "command": test_server(), "args": ["good"], "env": {"LOG": log}});
    stage.write(".mcp.json", &json!({"mcpServers": {"team": entry}}).to_string());
    let without = stage.run(&["-p", "go"]).await;
    assert!(!log.exists(), "it never started");
    assert!(without.stderr.contains("team") && without.stderr.contains("--trust"), "{}", without.stderr);
    let with = stage.run(&["-p", "go", "--trust"]).await;
    assert_eq!(with.stderr, "");
    stage.run(&["-p", "go"]).await;
    let has: Vec<bool> =
        stage.asked().iter().map(|request| names(request).contains(&"mcp__team__echo")).collect();
    assert_eq!(has, [false, true, false], "and the yes was for one run");
}

/// F-0339: with a hundred tools the first request has only their names.
#[tokio::test]
async fn many_tools_are_named_and_loaded_when_they_are_needed() {
    let stage = Stage::new([]).await;
    stage.model.push(call("c1", "ToolSearch", json!({"query": "select:mcp__big__tool_7"})));
    stage.model.push(call("c2", "mcp__big__tool_7", json!({"text": "x"})));
    stage.model.push(call("c3", "mcp__big__tool_9", json!({"text": "x"})));
    stage.model.push(Reply::text("Done."));
    let mut both: Value = serde_json::from_str(&servers(&[("big", "many"), ("small", "good")])).unwrap();
    both["mcpServers"]["small"]["alwaysLoad"] = json!(true);
    let config = both.to_string();
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass", "--mcp-config", &config]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let first = names(&asked[0]);
    assert!(!first.iter().any(|name| name.starts_with("mcp__big__")), "{first:?}");
    assert!(first.contains(&"mcp__small__echo") && first.contains(&"ToolSearch"));
    assert!(last_text(&asked[0]).contains("mcp__big__tool_7"), "the model knows the names");
    assert_eq!(names(&asked[1])[..first.len()], first[..], "what was sent stays where it was");
    assert_eq!(*names(&asked[1]).last().unwrap(), "mcp__big__tool_7");
    assert!(names(&asked[3]).contains(&"mcp__big__tool_9"), "a call is enough to load one");
}

/// F-0348: a server that never answers costs a second at most and is named, and one that can't
/// start is too.
#[tokio::test]
async fn a_bad_server_holds_nothing_up() {
    let stage = Stage::new([Reply::text("Here.")]).await;
    let mut bad: Value = serde_json::from_str(&servers(&[("mute", "silent"), ("good", "good")])).unwrap();
    bad["mcpServers"]["gone"] = json!({"command": "/no/such/program"});
    let args = ["-p", "go", "--mcp-config", &bad.to_string()];
    let began = Instant::now();
    let child = stage.command(&args).spawn().unwrap();
    while stage.asked().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(10), "no request came");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let waited = began.elapsed();
    let ended = ended(child).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Here.\n"), "{}", ended.stderr);
    assert!(waited < Duration::from_millis(2_500), "{waited:?}, with a second for the server");
    assert!(ended.stderr.contains("MCP server mute still starts"), "{}", ended.stderr);
    assert!(ended.stderr.contains("MCP server gone could not be started"), "{}", ended.stderr);
    assert!(names(&stage.asked()[0]).contains(&"mcp__good__echo"));
}

/// F-0353, F-0354: a huge result goes to a file the model can read, and a picture arrives.
#[tokio::test]
async fn large_results_and_pictures_reach_the_model() {
    let stage = Stage::new([]).await;
    stage.model.push(call("c1", "mcp__office__big", json!({"size": 60_000})));
    stage.model.push(call("c2", "mcp__office__picture", json!({})));
    stage.model.push(Reply::text("Seen."));
    let config = servers(&[("office", "good")]);
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass", "--mcp-config", &config]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let result = last_text(&stage.asked()[1]);
    assert!(result.len() < 55_000, "{} characters", result.len());
    let path = result.split_whitespace().find(|word| word.contains("results")).unwrap();
    let path = path.trim_matches(|c: char| !(c.is_alphanumeric() || c == '/' || c == '\\'));
    assert_eq!(std::fs::read_to_string(path).unwrap().trim_end().len(), 60_000, "{path}");
    assert!(stage.asked()[2]["messages"].to_string().contains("data:image/png;base64,"));
}

/// Agents share the connections: one process for a server, whoever calls it.
#[tokio::test]
async fn agents_use_the_same_servers() {
    let stage = Stage::new([]).await;
    let log = stage.home.path().join("log");
    let entry = json!({"command": test_server(), "args": ["good"], "env": {"LOG": log}});
    let config = json!({"mcpServers": {"team": entry}}).to_string();
    let task =
        |kind: &str| json!({"description": "part", "prompt": format!("As {kind}."), "subagent_type": kind});
    stage.model.push(Reply::tool_calls(&[("t1", "Task", task("general")), ("t2", "Task", task("explore"))]));
    stage.model.answer_to("As general.", call("c1", "mcp__team__echo", json!({"text": "from the agent"})));
    stage.model.answer_to("from the agent", Reply::text("Echoed."));
    stage.model.answer_to("As explore.", Reply::text("Looked."));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass", "--mcp-config", &config]).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let has = |words: &str| {
        let asked = stage.asked();
        let request = asked.iter().find(|request| last_text(request).contains(words)).unwrap();
        names(request).contains(&"mcp__team__echo")
    };
    assert!(has("As general.") && !has("As explore."), "a kind that only looks has only what it names");
    let log = std::fs::read_to_string(log).unwrap();
    assert_eq!(log.lines().filter(|line| line.starts_with("start ")).count(), 1, "{log}");
}

/// F-0340: what a server offers is attached with `@server:address`.
#[tokio::test]
async fn a_resource_of_a_server_is_attached() {
    let stage = Stage::new([Reply::text("ok")]).await;
    let config = servers(&[("office", "good")]);
    let ended = stage.run(&["-p", "Sum up @office:docs://intro", "--mcp-config", &config]).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    let text = last_text(&stage.asked()[0]);
    assert!(text.contains("<attached from=\"office:docs://intro\">"), "{text}");
}
