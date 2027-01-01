//! The loop with a person beside it: questions, interrupts, words in the middle of the work,
//! and what they see when a provider fails.

mod support;

use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, SystemTime},
};

use blinkcode_api::{Confinement, ModelError, ToolOutput};
use blinkcode_engine::{Resume, WaitingCalls};
use blinkcode_protocol::{
    Command, Decision, ErrorKind, Event, EventBody, FinishReason, Message, ModelEvent, Part, PermissionMode,
    Role, RuleScope, ToolCall, ToolContent, ToolResult, TurnOutcome,
    schedule::{Schedule, When},
};
use serde_json::json;
use support::*;
use tokio::sync::Notify;

fn request_id(event: &Event) -> String {
    match &event.body {
        EventBody::PermissionRequested { request_id, .. } => request_id.clone(),
        other => panic!("not a question: {other:?}"),
    }
}

fn is_question(body: &EventBody) -> bool {
    matches!(body, EventBody::PermissionRequested { .. })
}

async fn answer(session: &blinkcode_engine::Session, id: String, decision: Decision) {
    session.send(Command::Permission { request_id: id, decision }).await;
}

#[tokio::test]
async fn a_call_waits_for_the_answer_and_shows_what_will_run() {
    let stage = Stage::new([call(&[("a", "Bash", r#"{"command":"ls",}"#)]), say("done")])
        .with(FakeTool::echo("Bash"))
        .asks_about("Bash");
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let question = wait_for(&session, "the question", is_question).await;
    let EventBody::PermissionRequested { call, reason, suggested_rule, .. } = &question.body else {
        panic!()
    };
    assert_eq!(call.arguments, r#"{"command":"ls"}"#, "MODEL-326: the arguments that run, after the repair");
    assert_eq!((reason.as_str(), suggested_rule.as_deref()), ("Bash is not allowed yet.", Some("Bash")));
    assert_eq!(stage.tools[0].count(), 0);
    answer(&session, request_id(&question), Decision::Allow).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    assert_eq!(stage.tools[0].count(), 1);
}

/// The time in which a question stood open is the person's, and not the turn's.
#[tokio::test]
async fn a_turn_does_not_count_the_time_of_a_question() {
    let stage = Stage::new([call(&[("a", "Bash", "{}")]), say("done")])
        .with(FakeTool::echo("Bash"))
        .asks_about("Bash");
    let (session, began) = (stage.start(), std::time::Instant::now());
    session.send(prompt_of("go")).await;
    let question = wait_for(&session, "the question", is_question).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    answer(&session, request_id(&question), Decision::Allow).await;
    let events = until_turn_ends(&session).await;
    let all = began.elapsed().as_millis() as u64;
    let took = events.iter().find_map(|event| match event.body {
        EventBody::TurnFinished { duration_ms, .. } => Some(duration_ms),
        _ => None,
    });
    assert!(took.is_some_and(|took| took + 690 <= all), "{took:?} of {all}");
}

/// While a question is open, a link can come to lead elsewhere. The yes was for the place it
/// was asked about, so the new one is a new question.
#[tokio::test]
async fn a_yes_is_for_what_was_asked_about() {
    let stage = Stage::new([call(&[("a", "Bash", "{}")]), say("done")])
        .with(FakeTool::new("Bash", |_, context| {
            let Confinement::Sandbox { writable, .. } = &context.confinement else { panic!() };
            Ok(ToolOutput::text(writable[0].display().to_string()))
        }))
        .asks_about("Bash");
    let opens = |place: &str| *stage.rules.opens.lock().unwrap() = Some(place.into());
    opens("/project/a");
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let first = wait_for(&session, "the question", is_question).await;
    opens("/home/me/.ssh");
    answer(&session, request_id(&first), Decision::Allow).await;
    let second = wait_for(&session, "a new question", is_question).await;
    assert_eq!(stage.tools[0].count(), 0);
    answer(&session, request_id(&second), Decision::Allow).await;
    assert_eq!(count(&until_turn_ends(&session).await, is_question), 0, "nothing changed since the second");
    assert_eq!(text_of(&results(&stage.requests()[1])[0]), "/home/me/.ssh");
}

/// The journal hears of a yes for the time of the call, however the call ends, and of no other call.
#[tokio::test]
async fn a_yes_opens_places_for_one_call() {
    let writes = |id: &str| call(&[(id, "Write", "{}")]);
    let stage = Stage::new([writes("call_0"), writes("call_0"), call(&[("r", "Read", "{}")]), say("done")])
        .with(
            FakeTool::new("Write", |_, _| Err(blinkcode_api::ToolError::Failed("the disk is full".into())))
                .writes(),
        )
        .with(FakeTool::echo("Read").reads())
        .asks_about("Write");
    let session = stage.start();
    session.send(prompt_of("go")).await;
    for decision in [Decision::Allow, Decision::Deny { feedback: None }] {
        assert_eq!(stage.files.allowed.lock().unwrap().len() % 2, 0, "nothing is open while a question is");
        let question = wait_for(&session, "the question", is_question).await;
        answer(&session, request_id(&question), decision).await;
    }
    until_turn_ends(&session).await;
    let opened =
        |places: &[&str]| (None, "call_0".to_owned(), places.iter().map(Into::into).collect::<Vec<_>>());
    assert_eq!(*stage.files.allowed.lock().unwrap(), [opened(&["/p/a"]), opened(&[])]);
}

#[tokio::test]
async fn a_question_says_when_a_yes_can_destroy_something() {
    for (tool, wanted) in [("Bash", false), ("Delete", true)] {
        let stage =
            Stage::new([call(&[("a", tool, "{}")]), say("done")]).with(FakeTool::echo(tool)).asks_about(tool);
        let session = stage.start();
        session.send(prompt_of("go")).await;
        let question = wait_for(&session, "the question", is_question).await;
        let EventBody::PermissionRequested { destructive, .. } = question.body else { panic!() };
        assert_eq!(destructive, wanted, "{tool}");
    }
}

#[tokio::test]
async fn a_no_reaches_the_model_with_the_words_of_the_person() {
    let stage = Stage::new([call(&[("a", "Bash", "{}")]), say("Then I won't.")])
        .with(FakeTool::echo("Bash"))
        .asks_about("Bash");
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let question = wait_for(&session, "the question", is_question).await;
    let decision = Decision::Deny { feedback: Some("use make instead".into()) };
    answer(&session, request_id(&question), decision).await;
    until_turn_ends(&session).await;
    let sent = results(&stage.requests()[1]);
    assert!(sent[0].is_error && text_of(&sent[0]).contains("They said: use make instead"));
    assert_eq!(stage.tools[0].count(), 0);
}

/// AGENT-021: one yes opens one door, also when two calls have the same id in their answers.
#[tokio::test]
async fn an_answer_counts_for_one_question_only() {
    let stage =
        Stage::new([call(&[("a", "Bash", r#"{"n":1}"#)]), call(&[("a", "Bash", r#"{"n":2}"#)]), say("done")])
            .with(FakeTool::echo("Bash"))
            .asks_about("Bash");
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let first = request_id(&wait_for(&session, "the first question", is_question).await);
    answer(&session, first.clone(), Decision::Allow).await;
    let second = request_id(&wait_for(&session, "the second question", is_question).await);
    assert_ne!(first, second);
    answer(&session, first, Decision::Allow).await;
    answer(&session, "nonsense".into(), Decision::Allow).await;
    answer(&session, second, Decision::Deny { feedback: None }).await;
    until_turn_ends(&session).await;
    assert_eq!(stage.tools[0].count(), 1);
}

#[tokio::test]
async fn always_answers_the_other_open_questions_too() {
    let stage = Stage::new([
        call(&[("a", "Read", r#"{"n":1}"#), ("b", "Read", r#"{"n":2}"#), ("c", "Read", r#"{"n":3}"#)]),
        say("done"),
    ])
    .with(FakeTool::echo("Read").reads())
    .asks_about("Read");
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let mut last = None;
    for _ in 0..3 {
        last = Some(request_id(&wait_for(&session, "three questions", is_question).await));
    }
    let decision = Decision::AllowAlways { rule: "Read".into(), scope: RuleScope::Session };
    answer(&session, last.unwrap(), decision).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(stage.tools[0].count(), 3);
    assert_eq!(count(&events, |body| matches!(body, EventBody::PermissionResolved { allowed: true, .. })), 3);
    assert_eq!(*stage.rules.remembered.lock().unwrap(), [("Read".to_owned(), RuleScope::Session)]);
}

#[tokio::test]
async fn a_new_mode_settles_an_open_question() {
    let mut stage = Stage::new([call(&[("a", "Bash", "{}")]), say("done")])
        .with(FakeTool::echo("Bash"))
        .asks_about("Bash");
    // Only a session that began without limits can go back to that.
    stage.mode = PermissionMode::Bypass;
    let session = stage.start();
    session.send(Command::SetPermissionMode { mode: PermissionMode::Default }).await;
    session.send(prompt_of("go")).await;
    wait_for(&session, "the question", is_question).await;
    session.send(Command::SetPermissionMode { mode: PermissionMode::Bypass }).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    assert_eq!(stage.tools[0].count(), 1);
}

/// MODEL-312
#[tokio::test]
async fn without_a_person_a_question_is_a_no_at_once() {
    let mut stage = Stage::new([call(&[("a", "Bash", "{}"), ("b", "Rm", "{}")]), say("done")])
        .with(FakeTool::echo("Bash"))
        .with(FakeTool::echo("Rm"))
        .asks_about("Bash");
    stage.attended = false;
    Arc::get_mut(&mut stage.rules).unwrap().denies.push("Rm".into());
    let events = stage.play("go").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert_eq!(count(&events, is_question), 0);
    assert_eq!(count(&events, |body| matches!(body, EventBody::PermissionDenied { .. })), 2);
    let sent = results(&stage.requests()[1]);
    assert!(text_of(&sent[0]).contains("this run can't ask for it"));
    assert!(text_of(&sent[1]).contains("A rule forbids Rm."));
    assert_eq!(stage.tools[0].count() + stage.tools[1].count(), 0);
}

/// MODEL-126: done, running and waiting calls all have a result before the next message.
#[tokio::test]
async fn an_interrupt_leaves_a_history_every_provider_accepts() {
    let gate = Arc::new(Notify::new());
    let stage =
        Stage::new([call(&[("a", "Fast", "{}"), ("b", "Slow", "{}"), ("c", "Ask", "{}")]), say("What now?")])
            .with(FakeTool::echo("Fast"))
            .with(FakeTool::echo("Slow").waits_for(&gate))
            .with(FakeTool::echo("Ask"))
            .asks_about("Ask");
    let session = stage.start();
    session.send(prompt_of("go")).await;
    wait_for(
        &session,
        "the slow tool",
        |body| matches!(body, EventBody::ToolStarted { call, .. } if call.name == "Slow"),
    )
    .await;
    session.send(Command::Interrupt).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Interrupted);
    assert_eq!(stopped(&events), ["b", "c"], "the screen doesn't call them failed");
    session.send(prompt_of("something else")).await;
    until_turn_ends(&session).await;
    let request = &stage.requests()[1];
    let tools = &request.messages[2];
    assert_eq!(tools.role, Role::Tool);
    let texts: Vec<String> = tools
        .parts
        .iter()
        .map(|part| match part {
            blinkcode_protocol::Part::ToolResult(result) => text_of(result),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(texts[0], "{}");
    assert_eq!(texts[1], "Interrupted by the user; it may have partly run: 2 of 5 files were written");
    assert_eq!(texts[2], "Interrupted by the user before it ran.");
    let last = request.messages.last().unwrap();
    assert!(last.role == Role::User && last.plain_text().ends_with("something else"));
    assert!(last.plain_text().contains("interrupted"));
}

/// MODEL-039, MODEL-021: a dead connection does not hold the prompt, and the words stay.
#[tokio::test]
async fn an_interrupt_in_a_silent_stream_is_instant() {
    let stage = Stage::new([Script::raw([thought("hm"), words("Let me look")]).then_hang(), say("ok")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    wait_for(&session, "the first words", |body| matches!(body, EventBody::ReasoningDelta { .. })).await;
    session.send(Command::Interrupt).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Interrupted);
    assert_eq!(messages(&events).last().unwrap().plain_text(), "Let me look");
    assert_eq!(stage.model.open_streams.load(Ordering::SeqCst), 0, "the call was hung up");
    // MODEL-260: it is counted although no price ever came.
    assert_eq!(
        count(
            &events,
            |body| matches!(body, EventBody::UsageUpdated { cost: Some(cost), .. } if cost.usd > 0.0 && !cost.reported)
        ),
        1
    );
}

/// MODEL-321
#[tokio::test]
async fn an_interrupt_at_any_moment_leaves_every_call_with_one_result() {
    for step in 0..60u64 {
        let stage =
            Stage::new([call(&[("a", "Read", "{}"), ("b", "Edit", "{}")]), say("done"), say("after")])
                .with(FakeTool::echo("Read").reads().takes(Duration::from_micros(300)))
                .with(FakeTool::echo("Edit").takes(Duration::from_micros(300)));
        let session = stage.start();
        session.send(prompt_of("go")).await;
        tokio::time::sleep(Duration::from_micros(step * 40)).await;
        session.send(Command::Interrupt).await;
        session.send(prompt_of("go on")).await;
        let mut events = until_turn_ends(&session).await;
        let first = outcome(&events);
        // An interrupt before the first request leaves the scripted calls to the second turn.
        let was_read = |stage: &Stage| {
            let requests = stage.requests();
            requests.iter().flat_map(|r| &r.messages).any(|m| m.plain_text().contains("go on"))
        };
        while !was_read(&stage) {
            events.extend(until_turn_ends(&session).await);
        }
        assert!(matches!(first, TurnOutcome::Done | TurnOutcome::Interrupted));
        for request in stage.requests() {
            let calls: Vec<String> =
                request.messages.iter().flat_map(|m| m.tool_calls()).map(|call| call.id.clone()).collect();
            let answered: Vec<String> = request
                .messages
                .iter()
                .flat_map(|m| &m.parts)
                .filter_map(|part| match part {
                    blinkcode_protocol::Part::ToolResult(result) => Some(result.call_id.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(calls, answered, "interrupted after step {step}");
        }
    }
}

/// MODEL-130: words typed while a tool runs come behind its result.
#[tokio::test]
async fn words_in_the_middle_of_the_work_are_read_at_the_next_call() {
    let gate = Arc::new(Notify::new());
    let stage = Stage::new([call(&[("a", "Bash", "{}")]), say("Both done.")])
        .with(FakeTool::echo("Bash").waits_for(&gate));
    let session = stage.start();
    session.send(prompt_of("run it")).await;
    wait_for(&session, "the tool", |body| matches!(body, EventBody::ToolStarted { .. })).await;
    session.send(prompt_of("also fix the tests")).await;
    session.send(Command::SetModel { model: "main".into() }).await;
    gate.notify_one();
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let requests = stage.requests();
    assert_eq!(requests.len(), 2);
    let roles: Vec<Role> = requests[1].messages.iter().map(|message| message.role).collect();
    assert_eq!(roles, [Role::User, Role::Assistant, Role::Tool, Role::User]);
    assert_eq!(requests[1].messages[3].plain_text(), "also fix the tests");
}

/// MODEL-040
#[tokio::test]
async fn an_interrupt_gives_unread_words_back() {
    let stage = Stage::new([Script::raw([words("hm")]).then_hang(), say("never")]);
    let session = stage.start();
    session.send(prompt_of("one")).await;
    wait_for(&session, "the message", |body| matches!(body, EventBody::MessageAdded { .. })).await;
    session.send(prompt_of("two")).await;
    session.send(prompt_of("three")).await;
    session.send(Command::Interrupt).await;
    let returned =
        wait_for(&session, "the words", |body| matches!(body, EventBody::PromptsReturned { .. })).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Interrupted);
    let EventBody::PromptsReturned { prompts, .. } = returned.body else { panic!() };
    assert_eq!(prompts.len(), 2);
    assert_eq!(stage.requests().len(), 1, "nothing new is sent");
}

#[tokio::test]
async fn words_right_after_an_interrupt_start_the_next_turn() {
    let stage = Stage::new([Script::raw([words("hm")]).then_hang(), say("Something else, then.")]);
    let session = stage.start();
    session.send(prompt_of("one")).await;
    wait_for(&session, "the message", |body| matches!(body, EventBody::MessageAdded { .. })).await;
    session.send(Command::Interrupt).await;
    session.send(prompt_of("do something else")).await;
    let first = until_turn_ends(&session).await;
    assert_eq!(outcome(&first), TurnOutcome::Interrupted);
    assert_eq!(count(&first, |body| matches!(body, EventBody::PromptsReturned { .. })), 0);
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    assert!(stage.requests()[1].messages.last().unwrap().plain_text().ends_with("do something else"));
}

/// MODEL-021, MODEL-044, MODEL-048, MODEL-056
#[tokio::test]
async fn a_failing_call_is_sent_again_and_only_the_last_answer_counts() {
    let stage = Stage::new([
        refuse(busy("503 from the provider")),
        Script::raw([words("forty words that were cut")]).then_fail(busy("the connection was reset")),
        Script::raw([words("no reason at the end")]),
        say("The answer."),
    ]);
    let events = stage.play("go").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let messages = messages(&events);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].plain_text(), "The answer.");
    let attempts: Vec<(u32, String)> = events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::Retrying { attempt, max_attempts: 3, reason, .. } => Some((*attempt, reason.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(attempts.len(), 3);
    assert_eq!(attempts[0], (1, "503 from the provider".into()));
    let requests = stage.requests();
    assert!(requests.windows(2).all(|pair| pair[0] == pair[1]));
}

/// MODEL-057: the network is away for longer than all attempts would last. The person is told,
/// and the work goes on by itself.
#[tokio::test]
async fn work_goes_on_when_the_network_is_back() {
    let offline =
        || refuse(blinkcode_api::ModelError::Offline { message: "This computer has no network.".into() });
    let stage = Stage::new((0..12).map(|_| offline()).chain([say("Back again.")]));
    let events = stage.play("go").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert_eq!(messages(&events).last().unwrap().plain_text(), "Back again.");
    let told = count(
        &events,
        |body| matches!(body, EventBody::Retrying { reason, max_attempts: 0, .. } if reason == "This computer has no network."),
    );
    assert_eq!(told, 12, "four times as often as a call is tried here");
}

/// 3N1: somebody sits there, so it ends soon and says so, and an empty prompt sends the same once more. Whoever
/// works on a goal, or where nobody can answer, goes on looking for a network.
#[tokio::test]
async fn whoever_waits_without_a_network_can_send_it_again() {
    let offline =
        || refuse(blinkcode_api::ModelError::Offline { message: "This computer is offline".into() });
    let stage = |attended| {
        let mut stage = Stage::new((0..12).map(|_| offline()).chain([say("Back again.")]));
        stage.attended = attended;
        stage.retry.offline_with_a_person = std::time::Duration::from_millis(5);
        stage
    };
    let watched = stage(true);
    let session = watched.start();
    session.send(prompt_of("hello")).await;
    let mut ended = until_turn_ends(&session).await;
    let error = ended.iter().find_map(|event| match &event.body {
        EventBody::Error { kind: ErrorKind::Offline, message, .. } => Some(message.clone()),
        _ => None,
    });
    assert_eq!(error.as_deref(), Some("This computer is offline. When it is back, “go on” is enough."));
    while outcome(&ended) == TurnOutcome::Failed {
        session.send(Command::Prompt { parts: Vec::new() }).await;
        ended = until_turn_ends(&session).await;
    }
    assert_eq!(messages(&ended).last().unwrap().plain_text(), "Back again.");
    let requests = watched.requests();
    assert!(requests.iter().all(|request| *request == requests[0]), "nothing was said twice");

    assert_eq!(outcome(&stage(false).play("go").await), TurnOutcome::Done);
}

/// MODEL-245, MODEL-248, MODEL-021
#[tokio::test]
async fn when_retries_end_the_words_are_kept_and_can_be_sent_again() {
    let cut = || Script::raw([words("Half an")]).then_fail(busy("the network failed"));
    let stage = Stage::new([cut(), cut(), cut(), cut(), say("whole")]);
    let session = stage.start();
    session.send(prompt_of("a long message")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Failed);
    assert_eq!(stage.requests().len(), 4, "one call and three more");
    let error = events.iter().find_map(|event| match &event.body {
        EventBody::Error { kind: ErrorKind::Unavailable, message, .. } => Some(message.clone()),
        _ => None,
    });
    assert_eq!(error.as_deref(), Some("the network failed. It was sent 4 times."));
    assert_eq!(messages(&events).last().unwrap().plain_text(), "Half an");
    session.send(Command::Prompt { parts: Vec::new() }).await;
    until_turn_ends(&session).await;
    assert_eq!(stage.requests().last().unwrap().messages[0].plain_text(), "a long message");
}

/// MODEL-242
#[tokio::test]
async fn an_error_that_can_not_get_better_is_not_repeated() {
    let errors = [
        ModelError::SignIn { message: "sign in".into() },
        ModelError::Payment { message: "no money".into(), url: None },
        ModelError::Refused { message: "no".into(), about_content: false },
        ModelError::BadRequest { message: "bad".into() },
    ];
    for error in errors {
        let stage = Stage::new([refuse(error), say("never")]);
        assert_eq!(outcome(&stage.play("go").await), TurnOutcome::Failed);
        assert_eq!(stage.requests().len(), 1);
    }
}

/// MODEL-246
#[tokio::test]
async fn a_long_wait_ends_with_escape_or_with_try_now() {
    let limited = || {
        let retry_after = Some(Duration::from_secs(300));
        refuse(ModelError::RateLimited { message: "slow down".into(), retry_after, status: None })
    };
    let stage = Stage::new([limited(), say("ok")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let waiting = |body: &EventBody| matches!(body, EventBody::Retrying { delay_ms: 300_000.., .. });
    wait_for(&session, "the wait", waiting).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    session.send(Command::RetryNow).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);

    let stage = Stage::new([limited(), say("ok")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    wait_for(&session, "the wait", waiting).await;
    session.send(Command::Interrupt).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Interrupted);
}

#[tokio::test]
async fn a_new_model_takes_over_a_call_that_waits() {
    let retry_after = Some(Duration::from_secs(300));
    let down = refuse(ModelError::Unavailable { message: "down".into(), retry_after, status: None });
    let stage = Stage::new([down, say("ok")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    wait_for(&session, "the wait", |body| matches!(body, EventBody::Retrying { .. })).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    session.send(Command::SetModel { model: "second".into() }).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    assert_eq!(stage.requests()[1].model, "second");
    assert_eq!(session.spent().calls, 1, "MODEL-044: an error instead of an answer costs nothing");
}

/// MODEL-221: in the middle of the work somebody chooses a model that reads less at once. Room is
/// made before it is asked, and it gets the tools that were made for it.
#[tokio::test]
async fn a_model_with_a_smaller_window_is_asked_only_after_room_was_made() {
    let gate = Arc::new(Notify::new());
    // One step that was read, so that there is something to sum up, and one that was not.
    let read = call(&[("a", "Edit", "{}")]);
    let long = call(&[("b", "Bash", "{}")]).counts(60_000);
    let stage = Stage::new([read, long, say("Done by the small one.")])
        .with(FakeTool::echo("Bash").waits_for(&gate))
        .with(FakeTool::echo("Edit"))
        .with(FakeTool::echo("apply_patch"));
    *stage.model.summaries.lock().unwrap() = [say("What was done so far.")].into();
    let session = stage.start();
    session.send(prompt_of("run it")).await;
    let is_bash =
        |body: &EventBody| matches!(body, EventBody::ToolStarted { call, .. } if call.name == "Bash");
    wait_for(&session, "the tool", is_bash).await;
    session.send(Command::SetModel { model: SMALL.into() }).await;
    gate.notify_one();
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let place = |wanted: fn(&EventBody) -> bool| events.iter().position(|event| wanted(&event.body)).unwrap();
    let changed = place(|body| matches!(body, EventBody::ModelChanged { .. }));
    let made = place(|body| matches!(body, EventBody::Compacted { .. }));
    let answered =
        events.iter().rposition(|event| matches!(event.body, EventBody::UsageUpdated { .. })).unwrap();
    assert!(changed < made && made < answered, "{changed} {made} {answered}");
    let requests = stage.requests();
    assert_eq!(
        requests.iter().map(|request| request.model.as_str()).collect::<Vec<_>>(),
        ["main", "main", SMALL]
    );
    let text: String = requests[2].messages.iter().map(|message| message.plain_text()).collect();
    assert!(text.contains("What was done so far.") && text.contains("run it"), "{text}");
    let tools = |at: usize| requests[at].tools.iter().map(|tool| tool.name.clone()).collect::<Vec<_>>();
    assert_eq!(
        (tools(1), tools(2)),
        (vec!["Bash".into(), "Edit".into()], vec!["Bash".into(), "apply_patch".into()])
    );
}

/// MODEL-024, MODEL-025: the price may come after the end, or the end may never come.
#[tokio::test(start_paused = true)]
async fn an_answer_is_done_soon_after_its_reason_even_if_the_line_stays_open() {
    let open = Script::new([words("done")], FinishReason::Stop).then_hang();
    let stage = Stage::new([open]);
    let began = tokio::time::Instant::now();
    let events = stage.play("go").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert!(began.elapsed() <= Duration::from_secs(5));
    assert_eq!(
        count(&events, |body| matches!(body, EventBody::UsageUpdated { cost: Some(c), .. } if c.usd == 0.01)),
        1
    );
}

/// MODEL-247: whoever waits hears after some seconds whether it is the line or the model, once each.
#[tokio::test(start_paused = true)]
async fn a_silent_call_says_what_it_waits_for() {
    let second = Duration::from_secs(1);
    for (slow, expected) in [
        ((second * 5, second * 5), vec![true, false]),
        ((second, second * 5), vec![false]),
        ((second, second), vec![]),
    ] {
        let stage = Stage::new([say("done")]);
        *stage.model.slow.lock().unwrap() = Some(slow);
        let events = stage.play("go").await;
        assert_eq!(outcome(&events), TurnOutcome::Done);
        let said: Vec<bool> = events
            .iter()
            .filter_map(|event| match &event.body {
                EventBody::Waiting { provider, is_connecting } if provider == "Fake" => Some(*is_connecting),
                _ => None,
            })
            .collect();
        assert_eq!(said, expected, "{slow:?}");
        assert_eq!(count(&events, |body| matches!(body, EventBody::CallTimed { .. })), 1);
    }
}

/// MODEL-026, MODEL-185
#[tokio::test]
async fn a_price_that_comes_twice_counts_once() {
    let usage = |usd| ModelEvent::Usage {
        usage: blinkcode_protocol::Usage { input: 10, output: 5, ..Default::default() },
        cost: Some(blinkcode_protocol::Cost::reported(usd)),
    };
    let twice = Script::raw([
        words("ok"),
        usage(0.005),
        ModelEvent::Finish { reason: FinishReason::Stop },
        usage(0.01),
        ModelEvent::Finish { reason: FinishReason::Stop },
        usage(0.01),
    ]);
    let stage = Stage::new([twice]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(messages(&events).len(), 2);
    assert_eq!(session.spent().usd, 0.01);
    assert_eq!(session.spent().usage.output, 5);
}

/// MODEL-304
#[tokio::test]
async fn a_slow_reader_gets_everything_and_the_pieces_are_merged() {
    let whole: String = (0..50_000).map(|n| format!("{n} ")).collect();
    let long = Script::new((0..50_000).map(|n| words(&format!("{n} "))), FinishReason::Stop);
    let stage = Stage::new([long]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (mut seen, mut pieces) = (String::new(), 0);
    for event in until_turn_ends(&session).await {
        if let EventBody::TextDelta { text } = event.body {
            seen.push_str(&text);
            pieces += 1;
        }
    }
    assert_eq!(seen, whole);
    assert!(pieces < 25_000, "{pieces}");
}

/// A command that goes on after its call, and says "it ended" when the gate opens.
fn background_tool(gate: &Arc<Notify>) -> FakeTool {
    let gate = Arc::clone(gate);
    FakeTool::new("Bash", move |_, context| {
        context.session.background_started("b1", "make serve");
        let (gate, session) = (Arc::clone(&gate), Arc::clone(&context.session));
        tokio::spawn(async move {
            gate.notified().await;
            session.background_event("b1", "it ended with exit code 0".into(), true);
        });
        Ok(blinkcode_api::ToolOutput::text("started as b1"))
    })
}

/// AGENT-057: the model is woken, and the notice is never taken for the person's words.
#[tokio::test]
async fn a_background_command_that_ends_wakes_the_model() {
    let gate = Arc::new(Notify::new());
    let stage = Stage::new([call(&[("a", "Bash", "{}")]), say("Shall I delete it?"), say("It ended.")])
        .with(background_tool(&gate));
    let session = stage.start();
    session.send(prompt_of("serve")).await;
    until_turn_ends(&session).await;
    session.idle().await;
    assert_eq!(stage.requests().len(), 2);
    gate.notify_one();
    let events = until_turn_ends(&session).await;
    assert_eq!(count(&events, |body| matches!(body, EventBody::BackgroundFinished { .. })), 1);
    let note = stage.requests()[2].messages.last().unwrap().plain_text();
    assert!(note.contains("Background command b1: it ended with exit code 0"));
    assert!(note.contains("not from the person"));
    session.idle().await;
}

#[tokio::test]
async fn after_an_interrupt_a_notice_waits_for_the_person() {
    let gate = Arc::new(Notify::new());
    let hangs = Script::raw([words("Let me ")]).then_hang();
    let stage = Stage::new([call(&[("a", "Bash", "{}")]), hangs, say("Right.")]).with(background_tool(&gate));
    let session = stage.start();
    session.send(prompt_of("serve")).await;
    wait_for(&session, "the second answer", |body| matches!(body, EventBody::TextDelta { .. })).await;
    session.send(Command::Interrupt).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Interrupted);
    gate.notify_one();
    wait_for(&session, "the end", |body| matches!(body, EventBody::BackgroundFinished { .. })).await;
    session.idle().await;
    assert_eq!(stage.requests().len(), 2, "nothing started by itself");
    session.send(prompt_of("what happened?")).await;
    until_turn_ends(&session).await;
    let last = stage.requests()[2].messages.last().unwrap().plain_text();
    assert!(last.contains("it ended with exit code 0") && last.ends_with("what happened?"), "{last}");
}

/// The front end may ask before the turn has even begun.
#[tokio::test]
async fn idle_means_that_everything_sent_before_is_done() {
    let stage = Stage::new([say("one"), say("two")]);
    let session = stage.start();
    session.idle().await;
    session.send(prompt_of("a")).await;
    session.idle().await;
    assert_eq!(stage.requests().len(), 1);
    session.send(Command::Shutdown).await;
    session.idle().await;
}

/// AGENT-237: a loop has a budget of its own, and what would need the person is refused, because
/// nobody may be there. The session goes on without it.
#[tokio::test]
async fn a_loop_ends_at_its_budget_and_asks_nobody() {
    let push = call(&[("p", "Push", "{}")]);
    let stage = Stage::new([push, say("not pushed"), say("still here")])
        .with(FakeTool::echo("Push"))
        .asks_about("Push");
    let session = stage.start();
    // Each call costs a cent, and at least one more is set aside before the next.
    session.send(Command::Loop { words: "1s max $0.03 push the work".into() }).await;
    let made = wait_for(&session, "the plan", |body| matches!(body, EventBody::Scheduled { .. })).await;
    let EventBody::Scheduled { schedule } = made.body else { unreachable!() };
    assert_eq!((schedule.budget_usd, schedule.rounds), (0.03, 0));
    assert!(schedule.until.is_some(), "it has an end");
    let gone = wait_for(&session, "the end of the loop", |body| {
        // Nobody would answer it.
        assert!(!matches!(body, EventBody::PermissionRequested { .. }));
        matches!(body, EventBody::Unscheduled { .. })
    })
    .await;
    let EventBody::Unscheduled { reason, .. } = gone.body else { unreachable!() };
    assert!(
        reason.starts_with("its limit of $0.03 doesn't allow the next call. The limit of $0.03 is reached"),
        "{reason}"
    );
    assert_eq!((stage.requests().len(), stage.tools[0].count()), (2, 0));
    let refused = text_of(&results(&stage.requests()[1])[0]);
    assert!(refused.contains("this run can't ask for it"), "{refused}");
    session.send(prompt_of("are you there?")).await;
    until_turn_ends(&session).await;
    assert_eq!(stage.requests().len(), 3);
}

/// 4S2: somebody who left in a stricter mode comes back in it before anything can run, also work that is due in a moment. The
/// file says so when it ended with another one, and the person can still go to what this start gave them.
#[tokio::test]
async fn a_session_goes_on_in_its_own_mode_from_the_first_moment() {
    // What was due while the program was closed doesn't come any more.
    let now = || SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as u64;
    let due = |after| Schedule {
        id: "s1".into(),
        prompt: "push the work".into(),
        when: When::Once,
        next: Some(now() + after),
        rounds: 0,
        spent_usd: 0.0,
        budget_usd: 1.0,
        own_budget: false,
        until: None,
    };
    let modes = |events: &[EventBody]| -> Vec<PermissionMode> {
        let mode = |event: &EventBody| match event {
            EventBody::PermissionModeChanged { mode } => Some(*mode),
            _ => None,
        };
        events.iter().filter_map(mode).collect()
    };
    for left in [PermissionMode::Default, PermissionMode::Bypass, PermissionMode::AcceptEdits] {
        let push = call(&[("p", "Push", "{}")]);
        let mut stage = Stage::new([push, say("not pushed"), call(&[("q", "Push", "{}")]), say("pushed")])
            .with(FakeTool::echo("Push"))
            .asks_about("Push");
        (stage.mode, stage.goes_on_in) = (PermissionMode::Bypass, Some(PermissionMode::Default));
        let messages = vec![Message::user("a"), Message::assistant("b")];
        stage.resume = Some(Resume {
            messages,
            turn: 1,
            mode: Some(left),
            schedules: vec![due(300)],
            ..Resume::default()
        });
        let session = stage.start();
        let mut heard = Vec::new();
        while let Some(event) = session.next_event().await {
            let is_over = matches!(event.body, EventBody::TurnFinished { .. });
            heard.push(event.body);
            if is_over {
                break;
            }
        }
        assert_eq!(modes(&heard), [PermissionMode::Default], "{heard:?}");
        assert_eq!(stage.tools[0].count(), 0, "it ran before the mode was there");
        let judged = stage.rules.modes.lock().unwrap().clone();
        assert!(
            !judged.is_empty() && judged.iter().all(|mode| *mode == PermissionMode::Default),
            "{judged:?}"
        );
        session.send(Command::SetPermissionMode { mode: PermissionMode::Bypass }).await;
        session.send(prompt_of("now push")).await;
        until_turn_ends(&session).await;
        assert_eq!(stage.tools[0].count(), 1);
    }
    // One that began and ended in the same mode has nothing to say about it.
    let mut stage = Stage::new([say("x")]);
    stage.resume = Some(Resume { mode: Some(PermissionMode::Default), ..Resume::default() });
    let events: Vec<EventBody> = stage.play("go").await.into_iter().map(|event| event.body).collect();
    assert!(modes(&events).is_empty(), "{events:?}");
}

/// For a person the work is done when the answer is there. Going back then waits for the last
/// moments of the turn, and in the middle of the work it is refused at once.
#[tokio::test]
async fn going_back_right_after_the_answer_is_not_refused() {
    let gate = Arc::new(Notify::new());
    let stage =
        Stage::new([call(&[("a", "Bash", "{}")]), say("done")]).with(FakeTool::echo("Bash").waits_for(&gate));
    let (end, waits) = std::sync::mpsc::channel();
    *stage.files.slow_count.lock().unwrap() = Some(waits);
    let session = stage.start();
    let back = || Command::Rewind { to_event: 1, files: true, conversation: true, overwrite: Vec::new() };
    let is_notice = |body: &EventBody| matches!(body, EventBody::Notice { .. });
    let said = |event: Event| match event.body {
        EventBody::Notice { text } => text,
        other => panic!("{other:?}"),
    };
    session.send(prompt_of("go")).await;
    wait_for(&session, "the command", |body| matches!(body, EventBody::ToolStarted { .. })).await;
    session.send(back()).await;
    assert_eq!(said(wait_for(&session, "a no", is_notice).await), "Stop the work first, then go back.");
    gate.notify_one();
    let is_answer = |body: &EventBody| matches!(body, EventBody::MessageAdded { message } if message.plain_text() == "done");
    wait_for(&session, "the answer", is_answer).await;
    session.send(back()).await;
    end.send(()).unwrap();
    // These files keep nothing, so they say no themselves: it got as far as asking them.
    assert_eq!(said(wait_for(&session, "the files", is_notice).await), "There is no undo in this session.");
}

/// Nobody counts for a list that is closed, for one that was opened again, or for a session that is over.
#[tokio::test(flavor = "multi_thread")]
async fn counting_ends_when_nobody_waits_for_it() {
    let stage = Stage::new([]);
    let session = stage.start();
    let ended = async |count: usize| {
        let all = async {
            while stage.files.counts_ended.load(Ordering::SeqCst) < count {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(HANGS, all).await.expect("it still counts");
        assert_eq!(stage.files.counts_ended.load(Ordering::SeqCst), count);
    };
    let begins = async |prompt: u64| {
        session.send(Command::CountRewinds { prompts: vec![prompt] }).await;
        let is_it = |body: &EventBody| matches!(body, EventBody::RewindCounted { to_event, .. } if *to_event == prompt);
        wait_for(&session, "a number", is_it).await;
    };
    begins(1).await;
    session.send(Command::CountRewinds { prompts: vec![] }).await;
    ended(1).await;
    begins(2).await;
    begins(3).await;
    ended(2).await;
    session.send(Command::Shutdown).await;
    ended(3).await;
}

/// AGENT-267: the program ended while a question was open. Whoever goes on with the session is asked
/// again at once, and the answer goes to the same call. What had run beside it doesn't run again.
#[tokio::test]
async fn an_open_question_is_asked_again_for_the_same_call() {
    let made = ["a", "b", "c"].map(|id| ToolCall {
        id: id.into(),
        name: if id == "b" { "Bash" } else { "Read" }.into(),
        arguments: json!({ "path": id }).to_string(),
    });
    let result = |id: &str, text: &str| ToolResult {
        call_id: id.into(),
        content: vec![ToolContent::Text { text: text.into() }],
        is_error: false,
    };
    let answered = made.each_ref().map(|call| Part::ToolResult(result(&call.id, "Not run")));
    let resume = Resume {
        messages: vec![
            Message::user("go"),
            Message { role: Role::Assistant, parts: made.clone().map(Part::ToolCall).into() },
            Message { role: Role::Tool, parts: answered.into() },
        ],
        waiting: Some(WaitingCalls {
            calls: made[1..].to_vec(),
            asked: vec!["b".into()],
            results: vec![result("a", "found")],
        }),
        turn: 1,
        ..Resume::default()
    };
    let stage = || {
        let tools = [FakeTool::echo("Read").reads(), FakeTool::echo("Bash")];
        let mut stage = Stage::new([say("done")]).asks_about("Bash");
        stage.resume = Some(resume.clone());
        tools.into_iter().fold(stage, Stage::with)
    };
    let attended = stage();
    let session = attended.start();
    let question = wait_for(&session, "the question", is_question).await;
    assert!(attended.requests().is_empty(), "to ask again costs nothing");
    answer(&session, request_id(&question), Decision::Allow).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    let sent = results(&attended.requests()[0]);
    let ids: Vec<&str> = sent.iter().map(|result| result.call_id.as_str()).collect();
    assert_eq!((ids, text_of(&sent[0]).as_str()), (vec!["a", "b", "c"], "found"));
    assert_eq!((attended.tools[0].count(), attended.tools[1].count()), (1, 1), "the first ran before");

    // A freer mode is no answer to it, neither now nor while it is open. What nobody was asked about goes by the mode.
    {
        let mut freer = stage();
        freer.mode = PermissionMode::Bypass;
        let session = freer.start();
        let question = wait_for(&session, "the question", is_question).await;
        let EventBody::PermissionRequested { reason, .. } = &question.body else { panic!("{question:?}") };
        assert_eq!(reason, "It waited for your answer when the program ended");
        session.send(Command::SetPermissionMode { mode: PermissionMode::Plan }).await;
        session.send(Command::SetPermissionMode { mode: PermissionMode::Bypass }).await;
        session.send(Command::Usage).await;
        wait_for(&session, "what was sent before", |body| matches!(body, EventBody::Usage { .. })).await;
        assert_eq!((freer.tools[1].count(), freer.requests().len()), (0, 0));
        answer(&session, request_id(&question), Decision::Allow).await;
        assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
        assert_eq!((freer.tools[0].count(), freer.tools[1].count()), (1, 1));
    }

    // With nobody there nothing starts by itself, and the model reads that it never ran.
    let mut alone = stage();
    alone.attended = false;
    let session = alone.start();
    session.idle().await;
    assert!(alone.requests().is_empty());
    session.send(prompt_of("go on")).await;
    until_turn_ends(&session).await;
    assert!(format!("{:?}", alone.requests()[0].messages).contains("Not run"));
    assert_eq!((alone.tools[0].count(), alone.tools[1].count()), (0, 0));
}
