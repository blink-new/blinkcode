//! Plan mode: look first, show a plan, and change things only after a yes.

mod support;

use blinkcode_engine::Resume;
use blinkcode_protocol::{Command, EventBody, Message, PermissionMode, PlanAnswer, TurnOutcome};
use serde_json::json;
use support::*;

const PLAN: &str = "1. Move the parser.\n2. Run the tests.";

fn propose(id: &str) -> Script {
    call(&[(id, "ExitPlanMode", &json!({"plan": PLAN}).to_string())])
}

fn stage(scripts: impl IntoIterator<Item = Script>) -> Stage {
    let mut stage = Stage::new(scripts).with(FakeTool::echo("Edit").writes());
    stage.later_tools = vec![std::sync::Arc::new(ShowPlan::new())];
    stage.mode = PermissionMode::Plan;
    stage
}

fn is_proposed(body: &EventBody) -> bool {
    matches!(body, EventBody::PlanProposed { plan, .. } if plan == PLAN)
}

fn id_of(body: EventBody) -> String {
    match body {
        EventBody::PlanProposed { request_id, .. } => request_id,
        other => panic!("{other:?}"),
    }
}

/// CC-277: the mode changes with the yes, and to what the person chose.
#[tokio::test]
async fn a_plan_is_shown_changed_and_approved() {
    let stage = stage([propose("p1"), propose("p2"), call(&[("e", "Edit", "{}")]), say("Done.")]);
    let session = stage.start();
    session.send(prompt_of("move it")).await;
    let first = id_of(wait_for(&session, "the plan", is_proposed).await.body);
    let answer = PlanAnswer::Revise { feedback: Some("Keep the old name.".into()) };
    session.send(Command::AnswerPlan { request_id: first.clone(), answer }).await;
    let second = id_of(wait_for(&session, "the next plan", is_proposed).await.body);
    // An answer to a question that is gone opens nothing.
    let late = PlanAnswer::Approve { mode: PermissionMode::Bypass, plan: None };
    session.send(Command::AnswerPlan { request_id: first, answer: late }).await;
    let yes = PlanAnswer::Approve { mode: PermissionMode::AcceptEdits, plan: None };
    session.send(Command::AnswerPlan { request_id: second, answer: yes }).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let modes: Vec<PermissionMode> = events
        .iter()
        .filter_map(|event| match event.body {
            EventBody::PermissionModeChanged { mode } => Some(mode),
            _ => None,
        })
        .collect();
    assert_eq!(modes, [PermissionMode::AcceptEdits]);

    let asked = stage.requests();
    let opening = asked[0].messages[0].plain_text();
    assert!(opening.contains("Plan mode is on"), "{opening}");
    assert!(asked[0].tools.iter().any(|tool| tool.name == "ExitPlanMode"), "it is needed, so it is there");
    assert!(text_of(&results(&asked[1])[0]).contains("Keep the old name."));
    assert!(text_of(&results(&asked[2])[0]).contains("approved the plan"));
    assert_eq!(stage.rules.modes.lock().unwrap().last(), Some(&PermissionMode::AcceptEdits));
}

/// F-0620: what the person wrote into the plan is what the model gets, and what is kept.
#[tokio::test]
async fn a_plan_the_person_changed_is_the_one_that_counts() {
    for (given, counts) in [
        ("1. Move the parser.\n2. Keep the old name.\n", Some("1. Move the parser.\n2. Keep the old name.")),
        // Nobody is told of changes that are none.
        (" \n", None),
        (concat!("1. Move the parser.\n2. Run the tests.", "\n"), None),
    ] {
        let stage = stage([propose("p1"), say("Done.")]);
        let session = stage.start();
        session.send(prompt_of("move it")).await;
        let id = id_of(wait_for(&session, "the plan", is_proposed).await.body);
        let answer = PlanAnswer::Approve { mode: PermissionMode::Default, plan: Some(given.into()) };
        session.send(Command::AnswerPlan { request_id: id, answer }).await;
        let events = until_turn_ends(&session).await;
        let kept = events.iter().find_map(|event| match &event.body {
            EventBody::PlanAnswered { plan, .. } => Some(plan.clone()),
            _ => None,
        });
        assert_eq!(kept.unwrap().as_deref(), counts);
        let told = text_of(&results(&stage.requests()[1])[0]).to_owned();
        assert_eq!(told.contains("changed the plan"), counts.is_some(), "{told}");
        assert!(told.contains(counts.unwrap_or("approved the plan")), "{told}");
    }
}

#[tokio::test]
async fn without_a_person_the_plan_is_the_answer() {
    let mut stage = stage([propose("p1"), say(PLAN)]);
    stage.attended = false;
    let events = stage.play("move it").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert!(!events.iter().any(|event| is_proposed(&event.body)));
    assert!(text_of(&results(&stage.requests()[1])[0]).contains("Nobody is here to approve it"));
}

/// The model hears of a change of mode at its next step, once.
#[tokio::test]
async fn switching_the_mode_is_told_in_both_directions() {
    let mut stage = stage([say("one"), say("two"), say("three"), say("four")]);
    stage.mode = PermissionMode::Default;
    let session = stage.start();
    for mode in [PermissionMode::Default, PermissionMode::Plan, PermissionMode::Plan, PermissionMode::Default]
    {
        session.send(Command::SetPermissionMode { mode }).await;
        session.send(prompt_of("go")).await;
        until_turn_ends(&session).await;
    }
    let last: Vec<String> =
        stage.requests().iter().map(|request| request.messages.last().unwrap().plain_text()).collect();
    let told: Vec<(bool, bool)> = last
        .iter()
        .map(|text| (text.contains("Plan mode is on"), text.contains("Plan mode is off")))
        .collect();
    assert_eq!(told, [(false, false), (true, false), (false, false), (false, true)]);
}

/// CC-684: an approved plan is still there after a summary.
#[tokio::test]
async fn the_plan_outlives_a_summary() {
    let stage =
        stage([propose("p1"), say("Begun."), say("Going on.")]).summarises([say("Some steps are done.")]);
    let session = stage.start();
    session.send(prompt_of("move it")).await;
    let id = id_of(wait_for(&session, "the plan", is_proposed).await.body);
    let answer = PlanAnswer::Approve { mode: PermissionMode::Plan, plan: None };
    session.send(Command::AnswerPlan { request_id: id, answer }).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: None }).await;
    wait_for(&session, "the summary", |body| matches!(body, EventBody::Compacted { .. })).await;
    session.send(prompt_of("go on")).await;
    until_turn_ends(&session).await;
    let sent = stage.requests().last().unwrap().clone();
    let start = sent.messages[0].plain_text();
    assert!(start.contains("The plan the person approved:\n1. Move the parser."), "{start}");
    assert_eq!(stage.rules.modes.lock().unwrap().len(), 1, "only the plan itself was a call");
}

/// Servers are asked once before the first request, also when a session goes on.
#[tokio::test]
async fn tools_of_servers_are_there_from_the_first_request() {
    let servers = std::sync::Arc::new(FakeServers::default());
    let mut stage = Stage::new([call(&[("m", "mcp__git__log", "{}")]), say("one"), say("two")]);
    stage.servers = Some(servers.clone());
    stage.resume =
        Some(Resume { messages: vec![Message::user("a"), Message::assistant("b")], ..Resume::default() });
    let session = stage.start();
    session.send(prompt_of("what changed?")).await;
    until_turn_ends(&session).await;
    session.send(prompt_of("and before?")).await;
    until_turn_ends(&session).await;
    session.send(Command::Shutdown).await;
    while session.next_event().await.is_some() {}
    let asked = stage.requests();
    assert_eq!(asked[0].tools.len(), 1);
    assert!(asked[0].messages.last().unwrap().plain_text().contains("git: use log before blame"));
    assert!(text_of(&results(&asked[1])[0]).contains("commit 1"));
    let told = |request: &blinkcode_protocol::ModelRequest| {
        request.messages.last().unwrap().plain_text().contains("use log")
    };
    assert!(!told(&asked[2]), "told once");
    assert_eq!(servers.calls(), ["ready", "end"]);
}
