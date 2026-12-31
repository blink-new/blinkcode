//! What the company forbids stays forbidden while a session runs.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_protocol::{Command, Event, EventBody, PermissionMode};
use support::*;

fn notices(events: &[Event]) -> Vec<&str> {
    let texts = events.iter().filter_map(|event| match &event.body {
        EventBody::Notice { text } => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

async fn after(stage: &Stage, commands: impl IntoIterator<Item = Command>) -> Vec<Event> {
    let session = stage.start();
    for command in commands {
        session.send(command).await;
    }
    session.send(prompt_of("go")).await;
    until_turn_ends(&session).await
}

fn changes(events: &[Event]) -> usize {
    let changed = |body: &EventBody| {
        matches!(body, EventBody::PermissionModeChanged { .. } | EventBody::ModelChanged { .. })
    };
    count(events, changed)
}

/// F-0416, AGENT-450
#[tokio::test]
async fn a_mode_is_taken_only_when_it_is_allowed() {
    use PermissionMode::{AcceptEdits, Bypass, Default, Plan};
    let to = |mode| Command::SetPermissionMode { mode };
    let play = async |start, forbidden: &[PermissionMode], wishes: &[PermissionMode]| {
        let look = || FakeTool::echo("Look").reads();
        let mut stage = Stage::new([call(&[("c", "Look", "{}")]), say("done")]).with(look());
        stage.mode = start;
        std::sync::Arc::get_mut(&mut stage.rules).unwrap().forbidden = forbidden.to_vec();
        let events = after(&stage, wishes.iter().copied().map(to)).await;
        let judged = stage.rules.modes.lock().unwrap().last().copied().unwrap();
        (judged, changes(&events), notices(&events).join("\n"))
    };
    let (mode, changed, said) = play(Default, &[AcceptEdits], &[AcceptEdits]).await;
    assert_eq!((mode, changed), (Default, 0));
    assert!(said.contains("stays as it was. Your company forbids it."), "{said}");
    // Without limits only where the session began like that, whatever the front end.
    let (mode, changed, said) = play(Default, &[], &[Bypass]).await;
    assert_eq!((mode, changed), (Default, 0));
    assert!(said.contains("started without limits"), "{said}");
    assert_eq!(play(Bypass, &[], &[Plan, Bypass]).await, (Bypass, 2, String::new()));
    // Also when a front end forgot to ask before the start.
    let (mode, _, said) = play(Bypass, &[Bypass], &[Bypass]).await;
    assert_eq!(mode, Default);
    assert!(said.contains("asks before each change. Your company forbids it."), "{said}");
}

#[tokio::test]
async fn a_model_is_taken_only_when_it_is_allowed() {
    let stage = Stage::new([say("done"), say("done")]);
    let events = after(&stage, [Command::SetModel { model: "nobody-has-it".into() }]).await;
    assert_eq!((changes(&events), stage.requests()[0].model.as_str()), (0, "main"));
    assert!(notices(&events)[0].contains("The model stays as it was. There is no model"), "{events:?}");
    let events = after(&stage, [Command::SetModel { model: "other".into() }]).await;
    assert_eq!((changes(&events), stage.requests()[1].model.as_str()), (1, "other"));
}
