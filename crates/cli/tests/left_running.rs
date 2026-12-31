//! What a run without a person leaves running on purpose.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{net::TcpStream, process::Command, time::Duration};

use serde_json::json;
use support::{calls::*, *};

/// A server that the task asks for has to be there when the agent is done: whoever checks the work
/// connects to it then. Terminal-Bench has three such tasks, and programs that wait for the server or
/// end it solve none of them.
#[tokio::test]
async fn a_server_started_on_purpose_goes_on_when_the_run_is_over() {
    let stage = Stage::new([]).await;
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let serve =
        format!("nohup python3 -m http.server {port} --bind 127.0.0.1 > server.log 2>&1 & echo $! > pid");
    let up = format!(
        "until python3 -c 'import socket; socket.create_connection((\"127.0.0.1\", {port}))' 2>/dev/null; do sleep 0.1; done"
    );
    // Without walls, as in a container that allows none. In the sandbox nobody outside could connect.
    let outside =
        |command: &str| ("Bash", json!({"command": command, "unconfined_reason": "others connect to it"}));
    plan(&stage, &[outside(&serve), outside(&up)]);
    // `run` gives up after 20 seconds, so waiting for the server fails here too.
    let ended = tokio::time::timeout(Duration::from_secs(20), stage.run(GO)).await;
    let answers = TcpStream::connect(("127.0.0.1", port)).is_ok();
    let _ = Command::new("kill").arg(stage.read("pid").trim()).status();
    assert_eq!(ended.expect("the run ends although the server goes on").code, Some(0));
    assert!(answers, "nobody answers on port {port} after the run");
}
