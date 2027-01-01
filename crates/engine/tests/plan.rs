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
    stage.more_tools = vec![std::sync::Arc::new(ShowPlan::new())];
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

/// Words that follow an interrupt at once are a new prompt, and no answer to a plan that is gone.
#[tokio::test]
async fn words_right_after_an_interrupt_are_not_lost() {
    let stage = stage([propose("p1"), say("In two steps.")]);
    let session = stage.start();
    session.send(prompt_of("move it")).await;
    wait_for(&session, "the plan", is_proposed).await;
    session.send(Command::Interrupt).await;
    session.send(prompt_of("in two steps please")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Interrupted);
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let last = stage.requests()[1].messages.last().unwrap().plain_text();
    assert!(last.ends_with("in two steps please"), "{last}");
}

/// Esc on a plan ends the turn. The model hears that nobody approved it and that nothing ran: a plan can't have
/// partly run.
#[tokio::test]
async fn a_plan_that_was_closed_ran_nothing() {
    let stage = stage([propose("p1"), say("In two steps.")]);
    let session = stage.start();
    session.send(prompt_of("move it")).await;
    wait_for(&session, "the plan", is_proposed).await;
    session.send(Command::Interrupt).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Interrupted);
    assert!(events.iter().any(|event| matches!(event.body, EventBody::PlanAnswered { approved: false, .. })));
    session.send(prompt_of("in two steps please")).await;
    until_turn_ends(&session).await;
    let asked = stage.requests();
    let told: Vec<_> = asked[1].messages.iter().flat_map(|message| &message.parts).collect();
    let told = told.iter().find_map(|part| match part {
        blinkcode_protocol::Part::ToolResult(result) => Some(text_of(result)),
        _ => None,
    });
    let told = told.unwrap().to_owned();
    assert!(told.contains("did not approve") && told.contains("nothing was changed"), "{told}");
    assert!(!told.contains("partly run") && !told.contains("user") && !told.contains(" you"), "{told}");
}

/// The time a person thinks about a plan is theirs, and not that of the call.
#[tokio::test(start_paused = true)]
async fn thinking_about_a_plan_is_no_time_of_the_call() {
    let stage = stage([propose("p1"), say("Done.")]);
    let session = stage.start();
    session.send(prompt_of("move it")).await;
    let id = id_of(wait_for(&session, "the plan", is_proposed).await.body);
    tokio::time::sleep(std::time::Duration::from_secs(90)).await;
    let answer = PlanAnswer::Approve { mode: PermissionMode::Default, plan: None };
    session.send(Command::AnswerPlan { request_id: id, answer }).await;
    let events = until_turn_ends(&session).await;
    let took = events.iter().find_map(|event| match event.body {
        EventBody::ToolFinished { duration_ms, .. } => Some(duration_ms),
        _ => None,
    });
    assert!(took.unwrap() < 90_000, "{took:?}");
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

/// AGENT-450: a yes to a plan with a mode nobody may use is a yes to the plan alone. Each change is
/// asked about then.
#[tokio::test]
async fn a_plan_opens_no_forbidden_mode() {
    for forbidden in [PermissionMode::AcceptEdits, PermissionMode::Bypass] {
        let mut stage = stage([propose("p"), call(&[("e", "Edit", "{}")]), say("Done.")]);
        let rules = std::sync::Arc::get_mut(&mut stage.rules).unwrap();
        // Going without limits needs no company to be refused here.
        rules.forbidden =
            vec![forbidden].into_iter().filter(|mode| *mode != PermissionMode::Bypass).collect();
        let session = stage.start();
        session.send(prompt_of("move it")).await;
        let id = id_of(wait_for(&session, "the plan", is_proposed).await.body);
        let answer = PlanAnswer::Approve { mode: forbidden, plan: None };
        session.send(Command::AnswerPlan { request_id: id, answer }).await;
        let events = until_turn_ends(&session).await;
        assert_eq!(stage.rules.modes.lock().unwrap().last(), Some(&PermissionMode::Default));
        let told =
            |body: &EventBody| matches!(body, EventBody::Notice { text } if text.contains("stays as it was"));
        assert_eq!(count(&events, told), 1, "{events:?}");
        assert!(text_of(&results(&stage.requests()[1])[0]).contains("approved the plan"));
    }
}

/// AGENT-243, AGENT-245: words on a plan are no yes to it. They go back with it, and planning
/// goes on.
#[tokio::test]
async fn words_in_place_of_a_yes_go_back_to_the_model() {
    let stage = stage([propose("p1"), propose("p2"), say("Then not.")]);
    let session = stage.start();
    session.send(prompt_of("move it")).await;
    wait_for(&session, "the plan", is_proposed).await;
    session.send(prompt_of("looks good but use Postgres")).await;
    let second = id_of(wait_for(&session, "the next plan", is_proposed).await.body);
    let answer = PlanAnswer::Revise { feedback: None };
    session.send(Command::AnswerPlan { request_id: second, answer }).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(count(&events, |body| matches!(body, EventBody::PermissionModeChanged { .. })), 0);
    let told = text_of(&results(&stage.requests()[1])[0]);
    assert!(told.contains("did not approve") && told.contains("use Postgres"), "{told}");
}

/// AGENT-244, AGENT-247: neither an empty plan nor one outside of plan mode opens anything.
#[tokio::test]
async fn an_empty_plan_or_one_at_the_wrong_time_is_refused() {
    let empty = call(&[("p", "ExitPlanMode", r#"{"plan":" "}"#)]);
    for (mode, script, words) in [
        (PermissionMode::Plan, empty, "The plan is empty"),
        (PermissionMode::Default, propose("p"), "none was approved"),
    ] {
        let mut stage = stage([script, say("ok")]);
        stage.mode = mode;
        let events = stage.play("go").await;
        let result = results(&stage.requests()[1])[0].clone();
        assert!(result.is_error && text_of(&result).contains(words), "{result:?}");
        let opened = |body: &EventBody| {
            matches!(body, EventBody::PlanProposed { .. } | EventBody::PermissionModeChanged { .. })
        };
        assert_eq!(count(&events, opened), 0);
    }
}

/// The setting can come while the session runs, and the model still has the tool then.
#[tokio::test]
async fn no_plan_waits_where_a_setting_refuses_questions() {
    let mut stage = stage([propose("p"), say("The plan.")]);
    std::sync::Arc::get_mut(&mut stage.rules).unwrap().refuses_questions = true;
    let events = stage.play("go").await;
    assert_eq!(count(&events, |body| matches!(body, EventBody::PlanProposed { .. })), 0);
    let told = text_of(&results(&stage.requests()[1])[0]);
    assert!(
        told.starts_with("It can't be approved here, because a setting refuses it. Don't change"),
        "{told}"
    );
}

fn models(stage: &Stage) -> Vec<String> {
    stage.requests().iter().map(|request| request.model.clone()).collect()
}

/// F-0367: the plan comes from its own model and the work from the usual one, again at the next plan.
/// Whoever chooses a model during a plan has it from then on, for plans too.
#[tokio::test]
async fn a_plan_has_a_model_of_its_own() {
    let mut stage = stage([propose("p1"), say("Done."), say("A plan."), say("Another."), say("One more.")]);
    stage.plan_model = Some("strong".into());
    let session = stage.start();
    session.send(prompt_of("move it")).await;
    let plan = id_of(wait_for(&session, "the plan", is_proposed).await.body);
    let answer = PlanAnswer::Approve { mode: PermissionMode::AcceptEdits, plan: None };
    session.send(Command::AnswerPlan { request_id: plan, answer }).await;
    let events = until_turn_ends(&session).await;
    let changed = |event: &blinkcode_protocol::Event| matches!(&event.body, EventBody::ModelChanged { model } if model == "main");
    assert!(events.iter().any(changed), "the screen is told");
    assert_eq!(models(&stage), ["strong", "main"]);

    let plan_again = Command::SetPermissionMode { mode: PermissionMode::Plan };
    session.send(plan_again.clone()).await;
    session.send(prompt_of("and now?")).await;
    until_turn_ends(&session).await;
    session.send(Command::SetModel { model: "chosen".into() }).await;
    session.send(prompt_of("think again")).await;
    until_turn_ends(&session).await;
    session.send(Command::SetPermissionMode { mode: PermissionMode::Default }).await;
    session.send(plan_again).await;
    session.send(prompt_of("once more")).await;
    until_turn_ends(&session).await;
    assert_eq!(models(&stage)[2..], ["strong", "chosen", "chosen"]);
}

/// A dear model for the plan is no leave to start agents on it: they go by the model of the work.
#[tokio::test]
async fn a_strong_plan_opens_no_door_to_dear_agents() {
    let task = json!({"description": "look", "prompt": "look", "model": "strong"}).to_string();
    let mut stage = with_agents([call(&[("a", "Task", &task)]), say("I look myself.")]);
    stage.mode = PermissionMode::Plan;
    stage.plan_model = Some("strong".into());
    stage
        .prices
        .insert("strong".into(), blinkcode_engine::Price { input: 30.0, cached_input: 3.0, output: 150.0 });
    stage.play("plan it").await;
    let asked = stage.requests();
    assert_eq!(asked[0].model, "strong");
    let said = text_of(&results(&asked[1])[0]);
    assert!(said.contains("strong costs more than the model you use"), "{said}");
}
