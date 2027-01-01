//! Calls of another program go the way of every call.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::sync::{Arc, Mutex};

use blinkcode_api::{Confinement, ToolOutput};
use blinkcode_engine::Session;
use blinkcode_protocol::{ToolCall, ToolResult};
use support::*;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

fn asks(name: &str, arguments: &str) -> ToolCall {
    ToolCall { id: format!("call_{name}"), name: name.into(), arguments: arguments.into() }
}

async fn run(session: &Session, name: &str, arguments: &str) -> ToolResult {
    session.call(asks(name, arguments), &CancellationToken::new()).await
}

fn alone(stage: Stage) -> Stage {
    Stage { attended: false, ..stage }
}

#[tokio::test]
async fn the_rules_of_the_session_hold() {
    let stage = Stage::new([]).with(FakeTool::echo("Look").reads()).with(FakeTool::echo("Change").writes());
    let stage = alone(stage.asks_about("Change"));
    let session = stage.start();
    let looked = run(&session, "Look", r#"{"key": "blnk_ak_SECRETSECRET"}"#).await;
    assert!(!looked.is_error && looked.call_id == "call_Look", "{looked:?}");
    assert!(!text_of(&looked).contains("SECRETSECRET"), "keys are hidden here too: {looked:?}");
    for (name, arguments, why) in [
        ("Change", "{}", "this run can't ask for it"),
        ("Nothing", "{}", "There is no tool"),
        ("Look", "{", "can't be read"),
        ("Look", r#"{"bad": 1}"#, "is not known"),
    ] {
        let result = run(&session, name, arguments).await;
        assert!(result.is_error && text_of(&result).contains(why), "{result:?}");
    }
    assert_eq!((stage.tools[0].count(), stage.tools[1].count()), (1, 0));
    assert!(stage.requests().is_empty(), "no model is asked");
}

/// What a call may touch is closed until the rules have spoken.
#[tokio::test]
async fn a_call_begins_with_everything_closed() {
    let before: Arc<Mutex<Option<Confinement>>> = Arc::default();
    let seen = Arc::clone(&before);
    let tool = FakeTool::echo("Look").reads().tells(move |context| {
        *seen.lock().unwrap() = Some(context.confinement.clone());
    });
    let stage = alone(Stage::new([]).with(tool));
    run(&stage.start(), "Look", "{}").await;
    let closed = Confinement::Sandbox {
        writable: Vec::new(),
        read_only: Vec::new(),
        unreadable: Vec::new(),
        readable: Vec::new(),
        without_variables: Vec::new(),
        unix_sockets: Vec::new(),
        network: false,
        only_hosts: None,
        alone: false,
        local_ports: vec![],
    };
    assert_eq!(before.lock().unwrap().clone(), Some(closed));
}

/// Both readers are inside at once, or neither would come out. The writer waits for them.
#[tokio::test]
async fn reading_goes_side_by_side_and_changing_alone() {
    let (gate, order) = (Arc::new(Notify::new()), Arc::new(Mutex::new(Vec::new())));
    let says = |word: &'static str| {
        let order = Arc::clone(&order);
        move |_, _| {
            order.lock().unwrap().push(word);
            Ok(ToolOutput::text(word))
        }
    };
    let look = FakeTool::new("Look", says("look")).reads().waits_for(&gate);
    let stage = alone(Stage::new([]).with(look).with(FakeTool::new("Change", says("change")).writes()));
    let session = stage.start();
    let looks = async { tokio::join!(run(&session, "Look", "{}"), run(&session, "Look", "{}")) };
    let rest = async {
        while stage.tools[0].count() < 2 {
            tokio::task::yield_now().await;
        }
        let open = async {
            tokio::task::yield_now().await;
            assert!(order.lock().unwrap().is_empty(), "nothing changes while somebody reads");
            gate.notify_waiters();
        };
        tokio::join!(run(&session, "Change", "{}"), open)
    };
    tokio::join!(looks, rest);
    assert_eq!(*order.lock().unwrap(), ["look", "look", "change"]);
}

#[tokio::test]
async fn a_call_can_be_stopped() {
    let stage =
        alone(Stage::new([]).with(FakeTool::echo("Wait").reads().waits_for(&Arc::new(Notify::new()))));
    let session = stage.start();
    let cancel = CancellationToken::new();
    let stop = async {
        while stage.tools[0].count() == 0 {
            tokio::task::yield_now().await;
        }
        cancel.cancel();
    };
    let (result, ()) = tokio::join!(session.call(asks("Wait", "{}"), &cancel), stop);
    assert!(result.is_error && text_of(&result).contains("2 of 5 files were written"), "{result:?}");
}
