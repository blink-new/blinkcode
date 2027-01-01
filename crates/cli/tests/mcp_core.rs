//! What everybody relies on with MCP servers, through the real program. More is in `mcp.rs`,
//! `servers.rs` and `tool_list.rs`.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

#[path = "../../mcp/tests/support/web.rs"]
#[allow(dead_code, reason = "shared with the tests of the crate")]
mod web;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{
    calls::{GO, call_with, offered, plan, results},
    person::{leave, open, say},
    *,
};
use web::{Web, plain};

/// A program that is an MCP server. The word after it says how it behaves.
fn test_server() -> String {
    let test = std::env::current_exe().unwrap();
    let name = format!("examples/mcp_test_server{}", std::env::consts::EXE_SUFFIX);
    let found = test.ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file());
    let found = found.expect("build it with `cargo build -p blinkcode-mcp --example mcp_test_server`");
    found.to_str().unwrap().to_owned()
}

async fn done(stage: &Stage, args: &[&str]) -> Ended {
    let ended = stage.run(args).await;
    assert_eq!(ended.code, Some(0), "{args:?}: {}{}", ended.stdout, ended.stderr);
    ended
}

/// F-0323
#[tokio::test]
async fn a_server_with_an_address_gets_its_header() {
    let stage = Stage::new([]).await;
    let web = Web::new(plain).await;
    done(&stage, &["mcp", "add", "docs", &web.url("/mcp"), "--header", "X-Team: herons"]).await;
    let answers = call_with(&stage, GO, &[("mcp__docs__echo", json!({"text": "buy bread"}))]).await;
    assert!(answers[0].contains("buy bread"), "{answers:?}");
    assert_eq!(web.calls("tools/call"), 1);
    assert!(web.seen().iter().all(|request| request.header("x-team") == "herons"), "{:?}", web.seen());
}

/// F-0327: the default counts until the variable is there, and one without a default is named.
#[tokio::test]
async fn variables_and_their_defaults_make_an_address() {
    let stage = Stage::new([]).await;
    let (usual, other) = (Web::new(plain).await, Web::new(plain).await);
    let servers = json!({"mcpServers": {
        "docs": {"type": "http", "url": format!("${{API:-{}}}/mcp", usual.url(""))},
        "lost": {"type": "http", "url": "${NOWHERE_SET}/mcp"},
    }});
    stage.write(".mcp.json", &servers.to_string());
    let trusted = [GO, &["--trust"]].concat();
    let call = [("mcp__docs__echo", json!({"text": "hello"}))];
    plan(&stage, &call);
    let ended = done(&stage, &trusted).await;
    assert!(ended.stderr.contains("lost") && ended.stderr.contains("NOWHERE_SET"), "{}", ended.stderr);
    assert_eq!((usual.calls("tools/call"), other.calls("tools/call")), (1, 0));

    plan(&stage, &call);
    let mut command = stage.command(&trusted);
    command.env("API", other.url(""));
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!((usual.calls("tools/call"), other.calls("tools/call")), (1, 1));
}

/// F-0328: it waits, runs after the yes on the screen, and waits again once that is taken back.
#[tokio::test(flavor = "multi_thread")]
async fn the_yes_to_a_projects_server_can_be_taken_back() {
    let stage = Stage::new([]).await;
    let log = stage.home.path().join("log");
    let entry = json!({"command": test_server(), "args": ["good"], "env": {"LOG": log}});
    stage.write(".mcp.json", &json!({"mcpServers": {"team": entry}}).to_string());
    let state = async || {
        let listed = done(&stage, &["mcp", "list", "--json"]).await.stdout;
        serde_json::from_str::<Value>(&listed).unwrap()[0]["state"].as_str().unwrap().to_owned()
    };
    assert_eq!(state().await, "held_back");
    stage.model.push(Reply::text("Hello."));
    done(&stage, GO).await;
    assert!(!log.exists(), "nothing runs before the yes");

    let terminal = open(&stage, &[], &[]);
    terminal.wait_for("1 item from this project is off until you trust it").unwrap();
    say(&terminal, "/trust");
    terminal.wait_for("Trust it from now on").unwrap();
    assert!(terminal.screen().contains("team"), "{}", terminal.screen());
    terminal.wait_for("enter").unwrap();
    terminal.type_text("y").unwrap();
    terminal.wait_for("Trusted").unwrap();
    assert_eq!(leave(terminal), 0);
    assert_eq!(state().await, "connected");
    call_with(&stage, GO, &[("mcp__team__echo", json!({"text": "hello"}))]).await;

    done(&stage, &["mcp", "reset"]).await;
    std::fs::remove_file(&log).unwrap();
    assert_eq!(state().await, "held_back");
    stage.model.push(Reply::text("Hello."));
    done(&stage, GO).await;
    assert!(!log.exists(), "the yes was taken back");
}

/// F-0331: names with other signs become ones that every model takes, two never become the same,
/// and a rule, a hook and a list know them by the same name.
#[cfg(unix)]
#[tokio::test]
async fn one_name_counts_everywhere() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let server = json!({"command": test_server(), "args": ["good"]});
    let servers = json!({"my docs": server, "my.docs": server, "日本": server});
    let settings = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, json!({"mcpServers": servers}).to_string()).unwrap();
    done(&stage, GO).await;
    let echoes: Vec<String> = offered(&stage)
        .into_iter()
        .filter(|name| name.starts_with("mcp__") && name.ends_with("__echo"))
        .collect();
    assert_eq!(echoes.len(), 3, "{echoes:?}");
    let mut different = echoes.clone();
    different.sort();
    different.dedup();
    assert_eq!(different.len(), 3, "{echoes:?}");
    for name in offered(&stage) {
        let fits = |sign: char| sign.is_ascii_alphanumeric() || "_-".contains(sign);
        assert!(name.len() <= 64 && name.chars().all(fits), "{name}");
    }
    let listed = done(&stage, &["mcp", "list", "--json"]).await.stdout;
    assert!(echoes.iter().all(|name| listed.contains(&format!("\"{name}\""))), "{listed}");

    // One is forbidden, and a hook hears of another.
    let heard = stage.home.path().join("heard");
    let hook = json!([{"matcher": echoes[1], "hooks": [
        {"type": "command", "command": format!("cat >> '{}'", heard.display())}
    ]}]);
    let settings_now =
        json!({"mcpServers": servers, "permissions": {"deny": [echoes[0]]}, "hooks": {"PreToolUse": hook}});
    std::fs::write(&settings, settings_now.to_string()).unwrap();
    let calls: Vec<_> = echoes.iter().map(|name| (name.as_str(), json!({"text": "heron"}))).collect();
    plan(&stage, &calls);
    done(&stage, GO).await;
    let answers = results(&stage);
    let has: Vec<bool> = answers.iter().map(|answer| answer.contains("heron")).collect();
    assert_eq!(has, [false, true, true], "{answers:?}");
    let heard: Value = serde_json::from_str(&std::fs::read_to_string(heard).unwrap()).unwrap();
    // It is told the name that Claude Code shows, whatever the model calls it.
    let whole = ["mcp__my_docs__echo", "mcp______echo"];
    assert!(whole.iter().any(|name| heard["tool_name"] == *name), "{heard}");
}

/// F-0349: the one that never gets ready is named with the reason, and a call over its limit is an
/// answer the model goes on with.
#[tokio::test]
async fn a_start_and_a_call_have_their_limits() {
    let stage = Stage::new([]).await;
    let servers = json!({"mcpServers": {
        "late": {"command": test_server(), "args": ["silent"], "startupTimeout": 1200},
        "stuck": {"command": test_server(), "args": ["good"], "timeout": 1200},
    }});
    let servers = servers.to_string();
    let args = [GO, &["--mcp-config", &servers]].concat();
    let answers = call_with(
        &stage,
        &args,
        &[("mcp__late__echo", json!({"text": "x"})), ("mcp__stuck__stuck", json!({}))],
    )
    .await;
    assert!(answers[0].contains("no tool named mcp__late__echo"), "{answers:?}");
    assert!(answers[1].contains("took longer than the time limit in its settings"), "{answers:?}");
    let last = stage.asked().pop().unwrap()["messages"].to_string();
    assert!(last.contains("late") && last.contains("No response after 1.2 s"), "{last}");
}

/// F-0352: started again between two prompts, and gone while the computer slept. The next call is
/// answered, and nobody does anything for it.
#[cfg(unix)]
#[tokio::test]
async fn a_lost_connection_comes_back_by_itself() {
    let stage = Stage::new([]).await;
    let first = Web::new(plain).await;
    let port = first.port;
    let log = stage.home.path().join("log");
    let servers = json!({"mcpServers": {
        "web": {"type": "http", "url": first.url("/mcp")},
        "tool": {"command": test_server(), "args": ["good"], "env": {"LOG": log}},
    }});
    let servers = servers.to_string();
    let lines = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let mut command =
        stage.command(&[&lines[..], &["--permission-mode", "bypass", "--mcp-config", &servers]].concat());
    let mut child = command.stdin(std::process::Stdio::piped()).spawn().unwrap();
    let program = child.id().unwrap().to_string();
    let mut talk = Talk::with(&mut child);
    let kill = |signal: &str, whom: &[&str]| {
        std::process::Command::new("kill").arg(signal).args(whom).status().unwrap().success()
    };
    let starts = || {
        let text = std::fs::read_to_string(&log).unwrap();
        text.lines().filter_map(|line| line.strip_prefix("start ")).map(str::to_owned).collect::<Vec<_>>()
    };
    let mut ask = async |text: &str| {
        plan(
            &stage,
            &[("mcp__web__echo", json!({"text": text})), ("mcp__tool__echo", json!({"text": text}))],
        );
        talk.say(&said("go")).await;
        talk.until_any("result").await;
        let answers = results(&stage);
        let last = &answers[answers.len() - 2..];
        assert!(last.iter().all(|answer| answer.contains(text)), "{text}: {last:?}");
    };
    ask("before").await;

    // Started again, by whoever runs it.
    drop(first);
    let second = again(port).await;
    assert!(kill("-9", &[&starts()[0]]));
    ask("after a restart").await;
    assert_eq!(second.calls("tools/call"), 1);

    // Asleep: nothing of ours runs while both go.
    assert!(kill("-STOP", &[&program]));
    drop(second);
    assert!(kill("-9", &[starts().last().unwrap()]));
    let third = again(port).await;
    assert!(kill("-CONT", &[&program]));
    ask("after sleep").await;
    assert_eq!((third.calls("tools/call"), starts().len()), (1, 3));
    talk.finish().await;
}

/// A server at the address of one that has just gone.
async fn again(port: u16) -> Web {
    while tokio::net::TcpListener::bind(("127.0.0.1", port)).await.is_err() {
        tokio::task::yield_now().await;
    }
    Web::on(port, plain).await
}
