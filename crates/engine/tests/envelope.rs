//! Tools that are not in the list of a request run through `CallTool`, and nobody but the model
//! ever sees that.

mod support;

use std::sync::Arc;

#[cfg(unix)]
use blinkcode_engine::{Hook, HookAction, Hooks};
use blinkcode_protocol::{Command, Decision, EventBody};
use serde_json::{Value, json};
use support::*;

/// With a server that has one tool in the list and two that are only named.
fn stage(scripts: impl IntoIterator<Item = Script>) -> Stage {
    let mut stage = Stage::new(scripts).with(FakeTool::echo("Read")).with(FakeTool::echo("CallTool"));
    stage.servers = Some(Arc::new(FakeServers::default()));
    stage
}

fn through(id: &str, tool: &str, arguments: Value) -> Script {
    call(&[(id, "CallTool", &json!({"name": tool, "arguments": arguments}).to_string())])
}

/// The rule names the real tool, and that is what it holds for. The way to it opens nothing.
#[tokio::test]
async fn a_rule_holds_through_the_envelope() {
    let mut stage = stage([through("c", "mcp__git__delete", json!({"repo": "all"})), say("I may not.")]);
    Arc::get_mut(&mut stage.rules).unwrap().denies = vec!["mcp__git__delete".into()];
    let events = stage.play("clean up").await;
    let result = &results(&stage.requests()[1])[0];
    assert!(result.is_error && text_of(result).contains("A rule forbids mcp__git__delete"), "{result:?}");
    assert!(!events.iter().any(|event| matches!(event.body, EventBody::ToolStarted { .. })));
}

/// The question to the person, the hook, the events and what is saved: the real tool with its real
/// arguments, everywhere.
#[cfg(unix)]
#[tokio::test]
async fn everybody_sees_the_real_tool() {
    let mut stage = stage([through("c", "mcp__git__blame", json!({"file": "a.rs"})), say("done")])
        .asks_about("mcp__git__blame");
    let seen = tempfile::tempdir().unwrap();
    let file = seen.path().join("hook.json");
    stage.hooks = Hooks {
        list: vec![Hook {
            event: "PreToolUse".into(),
            matcher: Some("mcp__git__.*".into()),
            condition: None,
            action: HookAction::Command(Arc::new(Line(format!("cat > '{}'", file.display())))),
            timeout: None,
            in_background: false,
            wakes: false,
            must_work: false,
            once: false,
            status: None,
            env: Vec::new(),
            hint: None,
            is_own: true,
            may_allow: true,
        }],
        env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        scratch: seen.path().into(),
        ..Hooks::default()
    };
    stage.cwd = seen.path().into();
    let session = stage.start();
    session.send(prompt_of("who wrote it?")).await;
    let asked =
        wait_for(&session, "a question", |body| matches!(body, EventBody::PermissionRequested { .. })).await;
    let EventBody::PermissionRequested { request_id, call, .. } = asked.body.clone() else { unreachable!() };
    assert_eq!((call.name.as_str(), call.arguments.as_str()), ("mcp__git__blame", r#"{"file":"a.rs"}"#));
    session.send(Command::Permission { request_id, decision: Decision::Allow }).await;
    let events = until_turn_ends(&session).await;
    let told: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(
        (&told["tool_name"], &told["tool_input"]),
        (&json!("mcp__git__blame"), &json!({"file": "a.rs"}))
    );
    assert!(text_of(&results(&stage.requests()[1])[0]).contains("a.rs"));

    let all = serde_json::to_string(&events).unwrap()
        + &serde_json::to_string(&*stage.disk.events.lock().unwrap()).unwrap();
    assert!(all.contains("mcp__git__blame") && !all.contains("CallTool"), "{all}");
    // Only the model gets its own words back.
    let request = serde_json::to_string(&stage.requests()[1].messages).unwrap();
    assert!(request.contains("CallTool"), "{request}");
}

/// Whatever is found, called or misspelled on the way: the list stays, and nothing is read twice.
#[tokio::test]
async fn each_request_keeps_all_of_the_one_before() {
    let stage = stage([
        through("a", "mcp__git__blame", json!({"file": "a.rs"})),
        call(&[("b", "mcp__git__blame", r#"{ "file" : "b.rs" }"#)]),
        call(&[("c", "mcp__git__log", "{}"), ("d", "Read", r#"{"path":"x"}"#)]),
        through("e", "mcp__github__blame", json!({})),
        call(&[("f", "CallTool", r#"{"tool":"mcp__git__blame"}"#)]),
        say("done"),
        say("again"),
    ]);
    let session = stage.start();
    for prompt in ["go", "and again"] {
        session.send(prompt_of(prompt)).await;
        until_turn_ends(&session).await;
    }
    let requests = stage.requests();
    assert_eq!(requests.len(), 7);
    keeps_all(&requests);
    let last = &requests[6];
    let names: Vec<&str> = last.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["Read", "CallTool", "mcp__git__log"]);
    let sent: Vec<&str> = last
        .messages
        .iter()
        .flat_map(|message| message.tool_calls())
        .map(|call| call.name.as_str())
        .collect();
    assert_eq!(sent, ["CallTool", "CallTool", "mcp__git__log", "Read", "CallTool", "CallTool"]);
    let wrong = text_of(&results(&requests[4])[0]);
    assert!(
        wrong.contains("no tool named mcp__github__blame") && wrong.contains("Close to it: mcp__git__blame"),
        "{wrong}"
    );
}
