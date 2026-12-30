//! Blink Code as an MCP server, used by our own client over real pipes, and by hand.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{process::Stdio, time::Duration};

use serde_json::{Value, json};
use support::{Bench, until};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// CC-811, CX-196, OC-119
#[tokio::test]
async fn another_program_uses_our_tools_within_our_rules() {
    let bench = Bench::new(&["ourselves"]);
    let status = bench.connected("ourselves").await;
    let names: Vec<&str> = status.tools.iter().map(|tool| tool.original_name.as_str()).collect();
    assert_eq!(names, ["Change", "Look", "Wait"]);
    assert!(status.tools[1].read_only && !status.tools[0].read_only);

    assert_eq!(bench.ok("mcp__ourselves__Look", json!({"path": "a"})).await, "looked at a");
    assert_eq!(
        bench.err("mcp__ourselves__Change", json!({"path": "a"})).await,
        "not allowed: no rule allows it"
    );
    // A command that failed still has output to read.
    assert_eq!(bench.err("mcp__ourselves__Look", json!({"path": "missing"})).await, "looked at missing");
    let log = bench.log("ourselves");
    assert!(log.contains("admit Look Read { paths: [\"a\"] }") && !log.contains("run Change"), "{log}");
}

/// A cancelled call stops, and so does one whose caller hung up.
#[tokio::test]
async fn a_call_ends_when_nobody_wants_it_any_more() {
    let bench = Bench::new(&["ourselves"]);
    bench.connected("ourselves").await;
    let wait = bench.tool("mcp__ourselves__Wait");
    let cancel = bench.cancel.clone();
    let log = bench.path("ourselves.log");
    let watcher = tokio::spawn(async move {
        until("the call runs", || std::fs::read_to_string(&log).unwrap_or_default().contains("run Wait"))
            .await;
        cancel.cancel();
    });
    assert!(bench.run(&wait, json!({"path": "a"})).await.unwrap_err().to_string().starts_with("interrupted"));
    watcher.await.unwrap();
    until("the tool stopped", || bench.log("ourselves").contains("stopped")).await;

    let mut child = start(&bench);
    let mut input = child.stdin.take().unwrap();
    let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "Wait", "arguments": {"path": "b"}}});
    for message in
        [initialize("2025-06-18"), json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), call]
    {
        input.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }
    until("the second call runs", || by_hand(&bench).contains("run Wait")).await;
    drop(input);
    let ended = tokio::time::timeout(Duration::from_secs(8), child.wait()).await;
    assert!(ended.unwrap().unwrap().success());
    assert!(by_hand(&bench).contains("stopped\nended"), "{}", by_hand(&bench));
}

/// What a client gets wrong is answered, and only MCP is ever written to standard output.
#[tokio::test]
async fn mistakes_are_answered_in_the_protocol() {
    let bench = Bench::idle(|_| {});
    let mut child = start(&bench);
    let (mut input, mut output) =
        (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()).lines());
    let call = |id: u32, name: &str, arguments: Value| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
    let messages = [
        initialize("2024-11-05"),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        call(2, "Nothing", json!({})),
        call(3, "Look", json!({"file": "a"})),
        call(4, "Look", json!({"file_path": "a"})),
    ];
    input.write_all(b"this is not JSON\n").await.unwrap();
    for message in messages {
        input.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }
    let mut answers = Vec::new();
    while answers.len() < 4 {
        let line =
            tokio::time::timeout(support::PATIENCE, output.next_line()).await.unwrap().unwrap().unwrap();
        answers.push(serde_json::from_str::<Value>(&line).unwrap());
    }
    let answer = |id: u32| answers.iter().find(|answer| answer["id"] == id).unwrap();
    assert_eq!(answer(1)["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(answer(1)["result"]["serverInfo"]["name"], "blinkcode");
    assert!(answer(2)["error"]["message"].as_str().unwrap().contains("there is no tool"));
    assert_eq!(answer(3)["result"]["isError"], true);
    assert!(answer(3)["result"]["content"][0]["text"].as_str().unwrap().contains("missing: path"));
    assert_eq!(answer(4)["result"]["content"][0]["text"], "looked at a");
}

fn initialize(version: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}})
}

fn start(bench: &Bench) -> tokio::process::Child {
    let mut command = tokio::process::Command::new(support::test_server());
    command.arg("ourselves").env("LOG", bench.path("by-hand.log")).kill_on_drop(true);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap()
}

fn by_hand(bench: &Bench) -> String {
    std::fs::read_to_string(bench.path("by-hand.log")).unwrap_or_default()
}
