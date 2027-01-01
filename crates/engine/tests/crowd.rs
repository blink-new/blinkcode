//! Many agents, and what can go wrong between them.

mod support;

use std::{collections::BTreeSet, sync::Arc};

use blinkcode_api::{ModelError, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_engine::{AgentDefinition, CrewLimits, Limits, Session};
use blinkcode_protocol::{
    Access, Command, Decision, Event, EventBody, ModelEvent, PermissionMode, Question, Todo, TodoStatus,
    ToolSpec, TurnOutcome, Usage, model::Effort,
};
use serde_json::{Value, json};
use support::{with_agents as stage, *};
use tokio::sync::Notify;

/// One answer that starts an agent for each task.
fn tasks(prompts: &[String]) -> Script {
    let calls: Vec<(String, String)> =
        prompts.iter().map(|prompt| (format!("t-{prompt}"), json!({"prompt": prompt}).to_string())).collect();
    let calls: Vec<(&str, &str, &str)> =
        calls.iter().map(|(id, input)| (id.as_str(), "Task", input.as_str())).collect();
    call(&calls)
}

fn parts(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("part {n:03}")).collect()
}

fn notice<'a>(words: &'a str) -> impl Fn(&EventBody) -> bool + 'a {
    move |body| matches!(body, EventBody::Notice { text } if text.contains(words))
}

fn runs(tool: &'static str) -> impl Fn(&EventBody) -> bool {
    move |body| matches!(body, EventBody::ToolStarted { call, .. } if call.name == tool)
}

async fn wait_for_many(session: &Session, count: usize, fits: impl Fn(&EventBody) -> bool) -> Vec<Event> {
    let mut found = Vec::new();
    for _ in 0..count {
        found.push(wait_for(session, "all of them", &fits).await);
    }
    found
}

/// AGENT-005
#[tokio::test]
async fn agents_that_fail_at_once_give_their_places_back() {
    let mut stage = stage([tasks(&parts(4)), tasks(&["the fifth".into()]), say("One of five.")]);
    stage.agents.limits = CrewLimits { parallel: 4, ..CrewLimits::default() };
    let refused = ModelError::SignIn { message: "401: the key was refused".into() };
    when(&stage, "part ", (0..4).map(|_| refuse(refused.clone())));
    when(&stage, "the fifth", [say("fine")]);
    let events = stage.play("go").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let main = requests_with(&stage, "go");
    let failed = results(&main[1]);
    assert!(failed.iter().all(|one| one.is_error && text_of(one).contains("401")), "{failed:?}");
    assert!(text_of(&results(&main[2])[0]).contains("fine"));
}

/// AGENT-028, AGENT-029: the same calls in a circle, for ever.
#[tokio::test]
async fn an_agent_that_goes_in_circles_is_told_and_ends_at_a_limit() {
    let mut stage =
        stage([tasks(&["look".into()]), say("It got stuck.")]).with(FakeTool::echo("Read").reads());
    stage.limits = Limits { usd: Some(0.4), ..Limits::default() };
    let look = |name: &str| call(&[("r", "Read", &json!({ "path": name }).to_string())]);
    when(&stage, "look", (0..300).map(|n| look(if n % 2 == 0 { "a" } else { "b" })));
    let events = stage.play("go").await;
    let child = requests_with(&stage, "look");
    let told = child.iter().position(|request| {
        results(request).iter().any(|result| text_of(result).contains("call number 3 to Read"))
    });
    assert_eq!(told, Some(5), "after the third time of the first call");
    assert!(child.len() < 45, "{} calls for 40 cents", child.len());
    assert_eq!(outcome(&events), TurnOutcome::BudgetLimit);
}

/// AGENT-036
#[tokio::test]
async fn an_agent_whose_summaries_fail_goes_on_without_paying_for_more() {
    let too_long = || refuse(ModelError::ContextTooLong { message: "prompt is too long".into() });
    let mut stage = stage([tasks(&["read all".into()]), say("It is done.")])
        .summarises((0..50).map(|_| too_long()))
        .with(FakeTool::new("Write", |_, _| Ok(ToolOutput::text("ok"))));
    stage.info.context_window = 20_000;
    let long = json!({"text": "word ".repeat(2_500)}).to_string();
    let steps = (0..60).map(|_| call(&[("w", "Write", &long)]).counts(0));
    when(&stage, "read all", steps.chain([say("All is written.").counts(0)]));
    let events = stage.play("go").await;
    assert_eq!(outcome(&events), TurnOutcome::Done, "the main agent goes on");
    let main = requests_with(&stage, "go");
    let report = &results(main.last().unwrap())[0];
    assert!(!report.is_error && text_of(report).contains("All is written."), "{report:?}");
    let last = requests_with(&stage, "read all").pop().unwrap();
    let record = last.messages[0].plain_text();
    assert!(record.contains("read all") && record.contains("- Write"), "its task and its steps: {record}");
    let tried = stage.model.summary_requests.lock().unwrap().len();
    // Three of them, and each is asked for once more when it is a call and no summary.
    assert!((1..=6).contains(&tried), "{tried} tries");
}

/// Asks the person, as the real tool does.
struct Ask(ToolSpec);

impl Ask {
    fn new() -> Self {
        let input_schema = json!({"type": "object"});
        Self(ToolSpec { name: "Ask".into(), description: "Asks.".into(), input_schema })
    }
}

#[async_trait::async_trait]
impl Tool for Ask {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    fn access(&self, _: &Value, _: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }
    fn title(&self, _: &Value) -> String {
        "a question".into()
    }
    async fn run(&self, _: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let question = Question {
            question: "Which color?".into(),
            header: "Color".into(),
            options: vec![],
            multi_select: false,
        };
        Ok(ToolOutput::text(context.session.ask(vec![question]).await?.join(", ")))
    }
}

/// AGENT-044
#[tokio::test]
async fn a_question_of_an_agents_agent_reaches_the_person_and_its_answer_comes_back() {
    let mut stage = stage([tasks(&["upper".into()]), say("done")]);
    stage.more_tools.push(Arc::new(Ask::new()));
    when(&stage, "upper", [tasks(&["lower".into()]), say("above")]);
    when(&stage, "lower", [call(&[("q", "Ask", "{}")]), say("below")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let asked = wait_for(&session, "it", |body| matches!(body, EventBody::QuestionAsked { .. })).await;
    assert_eq!(asked.agent_id.as_deref(), Some("a2"), "it says who asks");
    let EventBody::QuestionAsked { request_id, .. } = asked.body else { unreachable!() };
    session.send(Command::Answer { request_id, answers: vec!["blue".into()] }).await;
    until_turn_ends(&session).await;
    assert_eq!(text_of(&results(requests_with(&stage, "lower").last().unwrap())[0]), "blue");
}

/// The setting can come while the session runs, and the model still has the tool then.
#[tokio::test]
async fn no_question_of_the_agent_waits_where_a_setting_refuses_questions() {
    let mut stage = stage([call(&[("q", "Ask", "{}")]), say("done")]);
    stage.more_tools.push(Arc::new(Ask::new()));
    Arc::get_mut(&mut stage.rules).unwrap().refuses_questions = true;
    let events = stage.play("go").await;
    assert_eq!(count(&events, |body| matches!(body, EventBody::QuestionAsked { .. })), 0);
    let told = text_of(&results(&stage.requests()[1])[0]);
    assert!(
        told.starts_with("Nothing can be asked, because a setting refuses it. Decide by yourself"),
        "{told}"
    );
}

/// AGENT-045, AGENT-046, AGENT-049: an agent is done when what it started is done, and hears of
/// it itself.
#[tokio::test]
async fn an_agent_waits_for_the_agents_it_started_and_gets_their_results() {
    let gate = Arc::new(Notify::new());
    let stage = stage([tasks(&["upper".into()]), say("done")]).with(FakeTool::echo("Bash").waits_for(&gate));
    let below = json!({"prompt": "lower", "run_in_background": true}).to_string();
    when(&stage, "upper", [call(&[("b", "Task", &below)]), say("I wait."), say("It is 42.")]);
    when(&stage, "lower", [call(&[("r", "Bash", "{}")]), say("42")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    wait_for(&session, "the lower one", runs("Bash")).await;
    gate.notify_one();
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let main = requests_with(&stage, "go");
    assert_eq!(main.len(), 2, "only the upper one reports to the main one");
    assert!(text_of(&results(&main[1])[0]).contains("It is 42."));
    let upper = requests_with(&stage, "upper");
    assert!(upper.last().unwrap().messages.last().unwrap().plain_text().contains("42"));
}

/// AGENT-069, AGENT-074
#[tokio::test]
async fn words_reach_only_the_one_they_are_for() {
    let gate = Arc::new(Notify::new());
    let stage = stage([tasks(&parts(3))]).with(FakeTool::echo("Read").reads().waits_for(&gate));
    stage.model.answer_all_else(say("ok"));
    for part in parts(3) {
        when(&stage, &part, [call(&[("r", "Read", "{}")]), say("seen")]);
    }
    let session = stage.start();
    session.send(prompt_of("go")).await;
    wait_for_many(&session, 3, runs("Read")).await;
    session.send(prompt_of("the password is hunter2")).await;
    let huge = "x".repeat(2_000_000);
    session.send(Command::AgentMessage { agent_id: "a1".into(), text: huge }).await;
    wait_for(&session, "a refusal", notice("2000000 bytes, and 400000 are allowed")).await;
    gate.notify_waiters();
    wait_for_many(&session, 3, |body| matches!(body, EventBody::AgentFinished { .. })).await;
    session.idle().await;
    for request in requests_with(&stage, "part ") {
        let all = format!("{request:?}");
        assert!(!all.contains("hunter2") && all.len() < 100_000);
    }
    assert!(format!("{:?}", requests_with(&stage, "go").last().unwrap()).contains("hunter2"));
}

/// AGENT-070
#[tokio::test]
async fn an_agent_that_goes_on_is_the_same_as_before() {
    let mut stage = stage([task(json!({"prompt": "first", "subagent_type": "small"})), say("ok"), say("ok")])
        .with(FakeTool::echo("Read").reads())
        .with(FakeTool::echo("Write").writes());
    stage.agents.definitions = vec![AgentDefinition {
        name: "small".into(),
        model: Some("tiny".into()),
        effort: Some(Effort::Low),
        tools: Some(vec!["Read".into()]),
        ..AgentDefinition::default()
    }];
    when(&stage, "first", [say("one"), call(&[("w", "Write", "{}")]), say("two")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    until_turn_ends(&session).await;
    session.send(Command::AgentMessage { agent_id: "a1".into(), text: "and write".into() }).await;
    until_turn_ends(&session).await;
    let asked = requests_with(&stage, "first");
    assert_eq!(asked.len(), 3);
    for request in &asked {
        let tools: Vec<&str> = request.tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(
            (request.model.as_str(), request.effort, &tools[..]),
            ("tiny", Some(Effort::Low), &["Read"][..])
        );
    }
    assert!(results(&asked[2])[0].is_error, "it still can't write");
    assert_eq!(stage.tools[1].count(), 0);
}

/// AGENT-078, AGENT-079: one of many is stopped, and then all, those that wait for a place too.
#[tokio::test]
async fn one_of_many_is_stopped_and_then_all() {
    let gate = Arc::new(Notify::new());
    let mut stage =
        stage([tasks(&parts(60)), say("stopped")]).with(FakeTool::echo("Read").reads().waits_for(&gate));
    stage.agents.limits = CrewLimits { parallel: 16, ..CrewLimits::default() };
    stage.model.answer_part("part ", call(&[("r", "Read", "{}")]));
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let working: BTreeSet<String> = wait_for_many(&session, 16, runs("Read"))
        .await
        .into_iter()
        .filter_map(|event| event.agent_id)
        .collect();
    let one = working.first().unwrap().clone();
    session.send(Command::AgentStop { agent_id: one.clone() }).await;
    // Its place goes to the next one, maybe before its end is told, and nobody else ends.
    let is_end = |body: &EventBody| matches!(body, EventBody::AgentFinished { .. });
    let both = wait_for_many(&session, 2, |body| is_end(body) || runs("Read")(body)).await;
    let ended: Vec<&EventBody> = both.iter().map(|event| &event.body).filter(|body| is_end(body)).collect();
    assert!(matches!(&ended[..], [EventBody::AgentFinished { id, ok: false, .. }] if *id == one), "{both:?}");
    session.send(Command::AgentStop { agent_id: "*".into() }).await;
    let events = until_turn_ends(&session).await;
    let asked = requests_with(&stage, "part ").len();
    assert_eq!(count(&events, |body| matches!(body, EventBody::AgentFinished { ok: false, .. })), 59);
    assert_eq!(asked, 17, "those that waited never asked a model");
    let main = requests_with(&stage, "go");
    assert!(results(&main[1]).iter().all(|result| text_of(result).contains("stopped by the person")));
}

/// AGENT-089, AGENT-122
#[tokio::test]
async fn a_question_goes_with_the_agent_that_asked() {
    let stage = stage([tasks(&["risky".into()]), say("ok")]).with(FakeTool::echo("Bash")).asks_about("Bash");
    when(&stage, "risky", [call(&[("r", "Bash", "{}")]), say("done")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let is_open = |body: &EventBody| matches!(body, EventBody::PermissionRequested { .. });
    let EventBody::PermissionRequested { request_id, .. } = wait_for(&session, "it", is_open).await.body
    else {
        unreachable!()
    };
    session.send(Command::AgentStop { agent_id: "a1".into() }).await;
    let is_closed = |body: &EventBody| matches!(body, EventBody::PermissionResolved { allowed: false, .. });
    wait_for(&session, "the end of the question", is_closed).await;
    session.send(Command::Permission { request_id, decision: Decision::Allow }).await;
    until_turn_ends(&session).await;
    assert_eq!(stage.tools[0].count(), 0, "a late yes opens nothing");
}

/// AGENT-104: a stricter mode holds for agents that are already at work.
#[tokio::test]
async fn a_new_mode_holds_for_agents_at_work() {
    let gate = Arc::new(Notify::new());
    let mut stage = stage([tasks(&["both".into()]), say("ok")])
        .with(FakeTool::echo("Read").reads().waits_for(&gate))
        .with(FakeTool::echo("Edit").writes());
    stage.mode = PermissionMode::AcceptEdits;
    when(&stage, "both", [call(&[("r", "Read", "{}")]), call(&[("e", "Edit", "{}")]), say("done")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    wait_for(&session, "the reading", runs("Read")).await;
    session.send(Command::SetPermissionMode { mode: PermissionMode::Plan }).await;
    wait_for(&session, "the mode", |body| matches!(body, EventBody::PermissionModeChanged { .. })).await;
    gate.notify_one();
    until_turn_ends(&session).await;
    assert_eq!(stage.rules.modes.lock().unwrap().last(), Some(&PermissionMode::Plan));
}

/// AGENT-118, AGENT-121: ten agents ask for the same thing at once. A yes is for the one that
/// asked.
#[tokio::test]
async fn ten_questions_at_once_and_each_yes_opens_one_door() {
    let stage = stage([tasks(&parts(10)), say("ok")]).with(FakeTool::echo("Bash")).asks_about("Bash");
    for part in parts(10) {
        when(&stage, &part, [call(&[("r", "Bash", r#"{"command":"cargo build"}"#)]), say("done")]);
    }
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let is_open = |body: &EventBody| matches!(body, EventBody::PermissionRequested { .. });
    let mut open: Vec<(String, String)> = Vec::new();
    for event in wait_for_many(&session, 10, is_open).await {
        let EventBody::PermissionRequested { request_id, .. } = event.body else { unreachable!() };
        open.push((event.agent_id.unwrap(), request_id));
    }
    let askers: BTreeSet<&String> = open.iter().map(|(agent, _)| agent).collect();
    assert_eq!(askers.len(), 10, "each question says whose it is");
    for (n, (agent, request_id)) in open.iter().enumerate() {
        assert_eq!(stage.tools[0].count(), n.div_ceil(2), "nobody goes through another one's door");
        let is_yes = n % 2 == 0;
        let decision = if is_yes { Decision::Allow } else { Decision::Deny { feedback: None } };
        session.send(Command::Permission { request_id: request_id.clone(), decision }).await;
        let ended =
            wait_for(&session, "its end", |body| matches!(body, EventBody::AgentFinished { .. })).await;
        assert!(matches!(&ended.body, EventBody::AgentFinished { id, .. } if id == agent), "{ended:?}");
    }
    until_turn_ends(&session).await;
    assert_eq!(stage.tools[0].count(), 5);
}

/// AGENT-181, AGENT-187, AGENT-188: every call counts, also one that was cut off, one that was
/// sent again, and those that end in the same moment.
#[tokio::test]
async fn the_bill_of_two_hundred_agents_is_exact() {
    let mut stage = stage([tasks(&parts(200)), say("all")]);
    stage.agents.limits = CrewLimits { parallel: 200, ..CrewLimits::default() };
    let seen =
        |input| ModelEvent::Usage { usage: Usage { input, output: 7, ..Usage::default() }, cost: None };
    for part in parts(200) {
        let cut = Script::raw([words("half an ans"), seen(1_000)]).then_fail(busy("cut off"));
        when(&stage, &part, [cut, say("whole").costs(0.003)]);
    }
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let events = until_turn_ends(&session).await;
    let used: Vec<f64> = events
        .iter()
        .filter_map(|event| match event.body {
            EventBody::UsageUpdated { cost, .. } => cost.map(|cost| cost.usd),
            _ => None,
        })
        .collect();
    assert_eq!(used.len(), 402);
    // 1,000 tokens in and 7 out, by the price of the model; the main agent paid a cent twice.
    let expected = 200.0 * (0.001 + 7.0 * 5e-6 + 0.003) + 0.02;
    assert!((used.iter().sum::<f64>() - expected).abs() < 1e-9);
    assert!((session.spent().usd - expected).abs() < 1e-9, "{} and {expected}", session.spent().usd);
    session.send(Command::Usage).await;
    let told = wait_for(&session, "the bill", |body| matches!(body, EventBody::Usage { .. })).await;
    let EventBody::Usage { report } = told.body else { unreachable!() };
    assert_eq!(report.parts.len(), 201);
    assert!((report.parts.iter().map(|part| part.usd).sum::<f64>() - expected).abs() < 1e-9);
}

/// AGENT-256
#[tokio::test]
async fn every_agent_has_a_list_of_its_own() {
    let list = |text: &str, status| vec![Todo { text: text.into(), status }];
    let stage = stage([
        call(&[("l", "List", r#"{"of":"main"}"#)]),
        tasks(&["small part".into()]),
        say("Finished."),
        say("The docs stay open."),
    ])
    .with(FakeTool::new("List", move |input, context| {
        let is_main = input["of"] == "main";
        context.session.set_todos(if is_main {
            list("write the docs", TodoStatus::InProgress)
        } else {
            list("count the files", TodoStatus::Done)
        });
        Ok(ToolOutput::text("Saved."))
    }));
    when(&stage, "small part", [call(&[("l", "List", r#"{"of":"agent"}"#)]), say("Counted.")]);
    let events = stage.play("go").await;
    let owners: Vec<Option<&str>> = events
        .iter()
        .filter(|event| matches!(event.body, EventBody::TodosChanged { .. }))
        .map(|event| event.agent_id.as_deref())
        .collect();
    assert_eq!(owners, [None, Some("a1")]);
    let reminded = stage.requests().last().unwrap().messages.last().unwrap().plain_text();
    assert!(reminded.contains("write the docs") && !reminded.contains("count the files"), "{reminded}");
}

/// Words for an agent that has not begun yet are a part of its first request. The order is forced
/// here: the second agent has no place until the first one is let go.
#[tokio::test]
async fn words_that_come_before_the_first_request_go_along_with_it() {
    let gate = Arc::new(Notify::new());
    let mut stage = stage([tasks(&["apples".into(), "pears".into()]), say("ok")])
        .with(FakeTool::echo("Read").reads().waits_for(&gate));
    stage.agents.limits = CrewLimits { parallel: 1, ..CrewLimits::default() };
    for part in ["apples", "pears"] {
        when(&stage, part, [call(&[("r", "Read", "{}")]), say("seen")]);
    }
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let begun = wait_for(&session, "the first at work", runs("Read")).await.agent_id.unwrap();
    let waiting = if begun == "a1" { "a2" } else { "a1" };
    session.send(Command::AgentMessage { agent_id: waiting.into(), text: "only the red ones".into() }).await;
    gate.notify_one();
    wait_for(&session, "the second at work", runs("Read")).await;
    gate.notify_one();
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    let told: Vec<String> = stage
        .requests()
        .iter()
        .filter(|request| format!("{:?}", request.messages).contains("only the red ones"))
        .map(|request| request.messages.last().unwrap().plain_text())
        .collect();
    assert_eq!(told.len(), 2, "its first request and the one after its call");
    assert!(told[0].contains("only the red ones"), "{told:?}");
}
