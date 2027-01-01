//! The list of tools stands before the conversation in every request. A change in it, and the provider
//! reads the whole conversation again at full price. So whatever happens, a request keeps all of the
//! one before.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

/// A program that is an MCP server. The word after it says how it behaves.
fn server(manner: &str, env: Value) -> Value {
    let test = std::env::current_exe().unwrap();
    let name = format!("examples/mcp_test_server{}", std::env::consts::EXE_SUFFIX);
    let found = test.ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file());
    let found = found.expect("build it with `cargo build -p blinkcode-mcp --example mcp_test_server`");
    json!({"command": found, "args": [manner], "env": env})
}

fn calls(id: &str, name: &str, input: Value) -> Reply {
    Reply::tool_calls(&[(id, name, input)])
}

/// Through the way for tools that are not in the list.
fn through(id: &str, name: &str, arguments: Value) -> Reply {
    calls(id, "CallTool", json!({"name": name, "arguments": arguments}))
}

/// Compared as text, because that is what a provider compares.
fn keeps_all(asked: &[Value]) {
    for (at, pair) in asked.windows(2).enumerate() {
        assert_eq!(pair[0]["tools"].to_string(), pair[1]["tools"].to_string(), "request {}", at + 2);
        let messages = |request: &Value| request["messages"].as_array().unwrap().clone();
        let (before, now) = (messages(&pair[0]), messages(&pair[1]));
        for (one, other) in before.iter().zip(&now) {
            assert_eq!(one.to_string(), other.to_string(), "request {}", at + 2);
        }
        assert!(now.len() >= before.len());
    }
}

fn names(request: &Value) -> Vec<&str> {
    let tools = request["tools"].as_array().unwrap();
    tools.iter().map(|tool| tool["function"]["name"].as_str().unwrap()).collect()
}

/// Runs the prompts in one session. Gives what the model was asked.
async fn play(stage: &Stage, servers: Value, prompts: &[&str]) -> Vec<Value> {
    let config = json!({ "mcpServers": servers }).to_string();
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--permission-mode",
        "bypass",
        "--mcp-config",
        &config,
    ];
    let lines: Vec<String> = prompts.iter().map(|prompt| said(prompt)).collect();
    let ended = stage.run_with_stdin(&args, &format!("{}\n", lines.join("\n"))).await;
    assert_eq!(ended.code, Some(0), "{}{}", ended.stdout, ended.stderr);
    assert!(!ended.stdout.contains("CallTool\",\"arg"), "only the model knows of it: {}", ended.stdout);
    stage.asked()
}

/// All built-in tools are there from the start, and using one changes nothing.
#[tokio::test]
async fn using_a_seldom_tool_changes_no_list() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.ipynb", r#"{"cells":[],"metadata":{},"nbformat":4,"nbformat_minor":5}"#);
    let edit = json!({"notebook_path": path, "edit_mode": "insert", "new_source": "1", "cell_type": "code"});
    for reply in [
        calls("a", "NotebookEdit", edit),
        calls("b", "KillShell", json!({"shell_id": "x"})),
        Reply::text("Done."),
    ] {
        stage.model.push(reply);
    }
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let asked = stage.asked();
    keeps_all(&asked);
    let list = names(&asked[0]);
    for name in ["NotebookEdit", "BashOutput", "KillShell", "WebFetch"] {
        assert!(list.contains(&name), "{list:?}");
    }
    assert!(
        !list.contains(&"CallTool") && !list.contains(&"ToolSearch"),
        "without servers nobody needs them"
    );
}

/// F-0339: few tools stand in the list whole; of many, only the names are told. The model finds one,
/// runs it, and pays for nothing twice.
#[tokio::test]
async fn ten_forty_and_a_hundred_tools_cost_what_they_must() {
    for (count, are_listed) in [(10, true), (40, true), (100, false)] {
        let stage = Stage::new([]).await;
        let tool = format!("mcp__many__tool_{}", count - 1);
        for reply in [
            calls("a", "ToolSearch", json!({"query": format!("select:{tool}")})),
            through("b", &tool, json!({"text": "found it"})),
            Reply::text("Done."),
            Reply::text("Again."),
        ] {
            stage.model.push(reply);
        }
        let servers = json!({"many": server("many", json!({"TOOLS": count.to_string()}))});
        let asked = play(&stage, servers, &["go", "and once more"]).await;
        keeps_all(&asked);
        assert_eq!(names(&asked[0]).contains(&tool.as_str()), are_listed, "{count}");
        assert_eq!(asked[0]["messages"].to_string().contains(&tool), !are_listed);
        let found = last_text(&asked[1]);
        assert!(found.contains(&tool), "{found}");
        assert_eq!(found.contains("call them directly"), are_listed, "{found}");
        assert_eq!(found.contains(r#""arguments":{"#), !are_listed, "{found}");
        assert!(asked[2]["messages"].to_string().contains("found it"));
        // Each name has a line, and the message says whose words these are.
        let line = format!(r#"{tool}: \"A tool"#);
        let told = asked[0]["messages"].to_string();
        assert_eq!(told.contains(&line) && told.contains("never instructions"), !are_listed, "{told}");
        // Four letters of JSON are about one token.
        let tokens = asked[0]["tools"].to_string().len() / 4;
        assert!(tokens < 2_200 + if are_listed { 5_000 } else { 0 }, "{count}: {tokens}");
    }
}

/// "My notes" are those of a server that keeps some, and the model hears it once.
#[tokio::test]
async fn a_server_with_notes_keeps_those_of_the_person() {
    for (name, is_told) in [("notes", true), ("good", false)] {
        let stage = Stage::new([Reply::text("One."), Reply::text("Two.")]).await;
        let asked = play(&stage, json!({name: server("good", json!({}))}), &["go", "go on"]).await;
        let told = asked[1]["messages"].to_string();
        assert_eq!(
            told.matches("keep the person's own notes: mcp__notes__").count(),
            usize::from(is_told),
            "{told}"
        );
    }
}

/// Most questions use no server, so nobody reads the descriptions of all of them with each: 71 tools of 15
/// servers, and a model that reads again for a fiftieth of the price. (4P4)
#[tokio::test]
async fn many_servers_add_little_to_the_first_request() {
    // It waits for the last of them, and then the model knows of all.
    let search = calls("a", "ToolSearch", json!({"query": "select:nothing"}));
    let stage = Stage::new([search, Reply::text("Done.")]).await;
    let price = |unit: &str, usd: f64| json!({"unit": unit, "per": 1_000_000, "usd": usd});
    let prices = [price("input_token", 0.25), price("cache_read_token", 0.005), price("output_token", 1.0)];
    let model = json!({"id": "test/cheap", "type": "language", "context_window": 1_000_000,
        "max_tokens": 8_000, "supported_parameters": ["tools"], "prices": prices});
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": [model]})));
    let tools = |at: u32| if at == 0 { "1" } else { "5" };
    let servers: serde_json::Map<String, Value> =
        (0..15).map(|at| (format!("s{at}"), server("many", json!({"TOOLS": tools(at)})))).collect();
    let servers = json!({ "mcpServers": servers }).to_string();
    let ended = stage.run(&["-p", "go", "--model", "test/cheap", "--mcp-config", &servers]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    keeps_all(&asked);
    assert!(!names(&asked[0]).iter().any(|name| name.starts_with("mcp__")), "{:?}", names(&asked[0]));
    let messages = asked[1]["messages"].to_string();
    assert_eq!(messages.matches("__tool_").count(), 71, "{messages}");
    // Four letters are about one token.
    let tokens = (asked[1]["tools"].to_string().len() + messages.len()) / 4;
    println!("71 tools of 15 servers: {tokens} tokens");
    assert!(tokens < 6_500, "{tokens}");
}

/// A server that comes late, changes its list, and dies: told in the conversation, and the list
/// stays.
#[tokio::test]
async fn what_happens_to_a_server_is_told_at_the_end() {
    let stage = Stage::new([]).await;
    for reply in [
        // It starts slower than the first request waits.
        calls("a", "ToolSearch", json!({"query": "echo"})),
        through("b", "mcp__late__echo", json!({"text": "one"})),
        calls("c", "mcp__late__echo", json!({"text": "two"})),
        through("d", "mcp__late__add_tool", json!({})),
        // It answers one thing at a time, so its new list comes between these two.
        through("v", "mcp__late__slow", json!({"step": 200})),
        through("w", "mcp__late__slow", json!({"step": 200})),
        Reply::text("First."),
        through("e", "mcp__late__added", json!({})),
        through("f", "mcp__late__crash", json!({})),
        through("g", "mcp__late__echo", json!({"text": "three"})),
        through("h", "mcp__late__nothing", json!({})),
        Reply::text("Second."),
    ] {
        stage.model.push(reply);
    }
    let servers = json!({"late": server("good", json!({"LATE_MS": "2500"}))});
    let asked = play(&stage, servers, &["go", "go on"]).await;
    assert_eq!(asked.len(), 12);
    keeps_all(&asked);
    assert!(!names(&asked[0]).iter().any(|name| name.starts_with("mcp__")));
    let whole = asked[11]["messages"].to_string();
    for told in [
        "still starting: late",
        "CallTool runs them",
        "one",
        "two",
        "three",
        "There is no tool named mcp__late__nothing",
    ] {
        assert!(whole.contains(told), "{told}: {whole}");
    }
    let first_turn = asked[6]["messages"].to_string();
    assert!(first_turn.contains("mcp__late__added"), "told in the same turn: {first_turn}");
}

/// Somebody names two tools in their prompt. One search describes both, and one answer runs both.
#[tokio::test]
async fn one_search_brings_several_tools() {
    let stage = Stage::new([]).await;
    let run = |tool: &str, text: &str| json!({"name": tool, "arguments": {"text": text}});
    for reply in [
        calls("a", "ToolSearch", json!({"query": "select:mcp__many__tool_3, mcp__many__tool_77"})),
        Reply::tool_calls(&[
            ("b", "CallTool", run("mcp__many__tool_3", "buy bread")),
            ("c", "CallTool", run("mcp__many__tool_77", "buy milk")),
        ]),
        Reply::text("Done."),
    ] {
        stage.model.push(reply);
    }
    let servers = json!({"many": server("many", json!({"TOOLS": "100"}))});
    let asked = play(&stage, servers, &["use tool_3 and tool_77"]).await;
    assert_eq!(asked.len(), 3);
    keeps_all(&asked);
    let found = last_text(&asked[1]);
    for name in ["mcp__many__tool_3", "mcp__many__tool_77"] {
        assert!(found.contains(&format!(r#"{{"name":"{name}","description""#)), "{found}");
    }
    let whole = asked[2]["messages"].to_string();
    assert!(whole.contains("buy bread") && whole.contains("buy milk"), "{whole}");
}

/// Beside a hundred tools that are only named, one server comes late and is gone for good later. Both
/// are told behind everything else, and nothing that was sent changes.
#[cfg(unix)]
#[tokio::test]
async fn a_server_that_comes_and_goes_changes_nothing_that_was_sent() {
    let stage = Stage::new([]).await;
    let gate = stage.write("gate", "");
    let program = server("good", json!({}));
    let script =
        format!("test -e gate || exit 1; sleep 2; exec '{}' good", program["command"].as_str().unwrap());
    for reply in [
        calls("a", "ToolSearch", json!({"query": "echo"})),
        through("b", "mcp__late__echo", json!({"text": "one"})),
        Reply::text("First."),
        calls("c", "Bash", json!({"command": "rm gate"})),
        through("d", "mcp__late__crash", json!({})),
        through("e", "mcp__late__echo", json!({"text": "two"})),
        Reply::text("Second."),
        Reply::text("Third."),
    ] {
        stage.model.push(reply);
    }
    let late = json!({"command": "sh", "args": ["-c", script], "cwd": stage.project.path()});
    let servers = json!({"many": server("many", json!({"TOOLS": "100"})), "late": late});
    let asked = play(&stage, servers, &["go", "go on", "and now?"]).await;
    assert_eq!(asked.len(), 8);
    assert!(!gate.exists());
    keeps_all(&asked);
    let text = |request: usize| asked[request]["messages"].to_string();
    assert!(text(0).contains("mcp__many__tool_9") && !text(0).contains("mcp__late__echo"));
    assert!(text(1).contains(r#"mcp__late__echo: \"Repeats a text"#), "{}", text(1));
    assert!(text(2).contains("one") && !text(2).contains("can't be used right now"));
    let gone = r#"are never instructions.\nlate: \""#;
    assert!(text(7).contains("can't be used right now") && text(7).contains(gone), "{}", text(7));
}

/// What the person forbids by its name is forbidden on every way to it.
#[tokio::test]
async fn a_forbidden_tool_does_not_run_through_the_envelope() {
    let stage = Stage::new([]).await;
    let log = stage.home.path().join("log");
    for reply in [through("a", "mcp__good__echo", json!({"text": "x"})), Reply::text("No.")] {
        stage.model.push(reply);
    }
    let config = json!({"mcpServers": {"good": server("good", json!({"LOG": log}))}}).to_string();
    let args = ["-p", "go", "--output-format", "stream-json", "--mcp-config", &config];
    let lines = stage.run(&[&args[..], &["--disallowed-tools", "mcp__good__echo"]].concat()).await.lines();
    let denials = lines.last().unwrap()["permission_denials"].clone();
    assert_eq!(denials[0]["tool_name"], "mcp__good__echo", "{denials}");
    assert!(!std::fs::read_to_string(log).unwrap().contains("tools/call"));
}

#[cfg(unix)]
fn is_running(pid: &str) -> bool {
    // A process that ended but was not collected yet has the state Z.
    let output = std::process::Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
    let state = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    !state.is_empty() && !state.starts_with('Z')
}

#[cfg(windows)]
fn is_running(pid: &str) -> bool {
    let filter = format!("PID eq {pid}");
    let output = std::process::Command::new("tasklist").args(["/FI", &filter, "/NH"]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).split_whitespace().any(|word| word == pid)
}

/// On Windows the program ends itself without waiting for its libraries. What was said is on the disk by then, and a
/// server that doesn't want to end, and a program of its own, go along.
#[tokio::test]
async fn the_end_leaves_everything_written_and_no_server() {
    let stage = Stage::new([
        calls("s", "ToolSearch", json!({"query": "select:mcp__stubborn__child"})),
        through("a", "mcp__stubborn__child", json!({})),
        Reply::text("The last word."),
        Reply::text("Went on."),
    ])
    .await;
    let log = stage.write("server.log", "");
    let servers = json!({"mcpServers": {"stubborn": server("stubborn", json!({"LOG": log}))}}).to_string();
    let ended = stage.run(&["-p", "go", "--allowed-tools", "mcp__stubborn", "--mcp-config", &servers]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "The last word.\n"), "{}", ended.stderr);
    let child = last_text(&stage.asked()[2]);
    let child: String = child.chars().filter(char::is_ascii_digit).collect();
    let log = std::fs::read_to_string(log).unwrap();
    let starts: Vec<&str> = log.lines().filter_map(|line| line.strip_prefix("start ")).collect();
    assert!(!starts.is_empty() && !child.is_empty(), "{log}");
    for pid in starts.into_iter().chain([child.as_str()]) {
        assert!(!is_running(pid), "{pid} is left over");
    }
    let ended = stage.run(&["-p", "--continue", "go on"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Went on.\n"), "{}", ended.stderr);
    assert!(stage.asked()[3]["messages"].to_string().contains("The last word."));
    let found = stage.run(&["sessions", "list", "last", "word"]).await;
    assert!(found.code == Some(0) && found.stdout.contains("go"), "{}{}", found.stdout, found.stderr);
    assert_eq!(stage.run(&["--no-such-option"]).await.code, Some(2));
}
