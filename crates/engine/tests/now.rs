//! What the person writes while the agent works: read at once, taken back, or kept for whoever comes back. Nothing is
//! lost, and nothing is read twice.

#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use blinkcode_api::{GoesOn, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_engine::{RetryPolicy, Session};
use blinkcode_protocol::{
    Access, Command, Decision, Event, EventBody, Message, ModelEvent, ModelRequest, Part, Role, ToolSpec,
    TurnOutcome,
};
use serde_json::{Value, json};
use support::*;
use tokio::sync::Notify;

/// A command that runs until the test lets it end. Whoever doesn't want to wait for it leaves it in the background.
struct Lasting {
    spec: ToolSpec,
    ends: Arc<Notify>,
    runs: Mutex<Vec<String>>,
}

impl Lasting {
    fn new() -> Arc<Self> {
        let input_schema = json!({"type": "object"});
        let spec = ToolSpec { name: "Bash".into(), description: "Runs.".into(), input_schema };
        Arc::new(Self { spec, ends: Arc::default(), runs: Mutex::default() })
    }

    fn runs(&self) -> Vec<String> {
        self.runs.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl Tool for Lasting {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }
    fn access(&self, input: &Value, _: &ToolContext) -> Result<Access, ToolError> {
        let command = input["command"].as_str().unwrap_or_default().to_owned();
        Ok(Access::Execute { command, cwd: "/p".into(), unconfined_reason: None })
    }
    fn title(&self, input: &Value) -> String {
        input["command"].as_str().unwrap_or_default().into()
    }
    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let command = input["command"].as_str().unwrap_or_default().to_owned();
        self.runs.lock().unwrap().push(command.clone());
        tokio::select! {
            () = self.ends.notified() => Ok(ToolOutput::text("it is over")),
            () = context.cancel.cancelled() => Err(ToolError::Interrupted("stopped".into())),
            () = context.session.sent_to_background(&context.call_id) => {
                let id = format!("bg-{command}");
                context.session.background_left(&id, &command);
                let goes_on = Some(GoesOn { id: id.clone(), began_there: false });
                let (ends, session) = (Arc::clone(&self.ends), Arc::clone(&context.session));
                tokio::spawn(async move {
                    ends.notified().await;
                    session.background_ended(&id, format!("{command} ended"), Some(0));
                });
                Ok(ToolOutput { goes_on, ..ToolOutput::text("it goes on in the background") })
            }
        }
    }
}

/// What a front end sends for words that don't wait. Without words it is only for those that wait already.
async fn now(session: &Session, text: &str) {
    if !text.is_empty() {
        session.send(prompt_of(text)).await;
    }
    session.send(Command::ReadNow { agent_id: None }).await;
}

fn all(texts: &[&str]) -> Vec<Vec<Part>> {
    texts.iter().map(|text| vec![Part::Text { text: (*text).into() }]).collect()
}

fn change(was: &[&str], now: &[&str]) -> Command {
    Command::ChangeUnread { request_id: "r1".into(), was: all(was), now: all(now), agent_id: None }
}

/// Whether it was in time, and what waits after that.
async fn unread(session: &Session) -> (bool, Vec<Vec<Part>>) {
    let answer = wait_for(session, "an answer", |body| matches!(body, EventBody::Unread { .. })).await;
    match answer.body {
        EventBody::Unread { request_id, changed, prompts } if request_id == "r1" => (changed, prompts),
        other => panic!("{other:?}"),
    }
}

fn bash(commands: &[&str]) -> Script {
    let calls: Vec<(String, String)> = commands
        .iter()
        .map(|command| (format!("c-{command}"), json!({"command": command}).to_string()))
        .collect();
    let calls: Vec<(&str, &str, &str)> = calls.iter().map(|(id, input)| (&**id, "Bash", &**input)).collect();
    call(&calls)
}

/// A session whose command runs.
async fn with_a_command(scripts: impl IntoIterator<Item = Script>) -> (Stage, Arc<Lasting>, Session) {
    let mut stage = Stage::new(scripts);
    let tool = Lasting::new();
    stage.more_tools.push(tool.clone());
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    wait_for(&session, "the command", |body| matches!(body, EventBody::ToolStarted { .. })).await;
    (stage, tool, session)
}

async fn until_written(session: &Session) {
    wait_for(session, "words of the model", |body| matches!(body, EventBody::TextDelta { .. })).await;
}

/// How often the model got to read this.
fn read(request: &ModelRequest, words: &str) -> usize {
    request.messages.iter().filter(|message| message.plain_text().contains(words)).count()
}

/// Each call has its one result right behind it, and no message is empty. Otherwise a provider refuses the request.
fn is_whole(request: &ModelRequest) {
    let messages: Vec<&Message> = request.messages.iter().map(|message| &**message).collect();
    for (at, message) in messages.iter().enumerate() {
        assert!(!message.parts.is_empty(), "an empty message: {messages:#?}");
        let calls: Vec<&str> = message.tool_calls().map(|call| call.id.as_str()).collect();
        if calls.is_empty() {
            continue;
        }
        let results: Vec<&str> = messages[at + 1]
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::ToolResult(result) => Some(result.call_id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(calls, results);
    }
    assert_ne!(messages.last().unwrap().role, Role::Assistant, "nothing to answer: {messages:#?}");
}

fn returned(events: &[Event]) -> Vec<String> {
    let prompts = events.iter().filter_map(|event| match &event.body {
        EventBody::PromptsReturned { prompts, .. } => Some(prompts.clone()),
        _ => None,
    });
    let text = |parts| Message { role: Role::User, parts }.plain_text();
    prompts.flatten().map(text).collect()
}

fn turns(events: &[Event]) -> usize {
    count(events, |body| matches!(body, EventBody::TurnStarted { .. }))
}

/// F-0202: nobody waits for the command. It goes on, the words are read in the same turn, and its end is told later.
#[tokio::test]
async fn a_command_goes_to_the_background_and_the_words_are_read() {
    let (stage, tool, session) =
        with_a_command([bash(&["npm test"]), say("I do the other thing."), say("The tests are done.")]).await;
    now(&session, "do the other thing first").await;
    let events = until_turn_ends(&session).await;
    assert_eq!((outcome(&events), turns(&events)), (TurnOutcome::Done, 0), "the turn of before");
    let requests = stage.requests();
    assert_eq!(requests.len(), 2);
    assert!(text_of(&results_of(&requests[1])[0]).contains("in the background"));
    assert_eq!(requests[1].messages.last().unwrap().plain_text(), "do the other thing first");
    tool.ends.notify_one();
    until_turn_ends(&session).await;
    let requests = stage.requests();
    assert!(read(&requests[2], "npm test ended") == 1 && read(&requests[2], "do the other thing first") == 1);
    keeps_all(&requests);
    requests.iter().for_each(is_whole);
}

fn results_of(request: &ModelRequest) -> Vec<blinkcode_protocol::ToolResult> {
    let parts = request.messages.iter().flat_map(|message| &message.parts);
    parts
        .filter_map(|part| if let Part::ToolResult(result) = part { Some(result.clone()) } else { None })
        .collect()
}

/// `git commit` behind `npm test` must not begin while the tests still run. The model hears that it didn't.
#[tokio::test]
async fn what_has_not_begun_is_not_run() {
    let (stage, tool, session) =
        with_a_command([bash(&["npm test", "git commit"]), say("Then I wait with the commit.")]).await;
    now(&session, "don't commit yet").await;
    until_turn_ends(&session).await;
    assert_eq!(tool.runs(), ["npm test"]);
    let request = &stage.requests()[1];
    let results = results_of(request);
    assert!(results.len() == 2 && text_of(&results[1]).contains("Not run"), "{results:?}");
    is_whole(request);
}

/// A plain Enter lets go of a command that only waits. One that works stays where it is, and the words wait for it.
#[tokio::test]
async fn a_command_that_only_waits_is_let_go() {
    let (stage, _, session) = with_a_command([bash(&["sleep 600"]), say("I look.")]).await;
    session.send(prompt_of("look at the log")).await;
    until_turn_ends(&session).await;
    assert!(text_of(&results_of(&stage.requests()[1])[0]).contains("in the background"));
    assert_eq!(read(&stage.requests()[1], "look at the log"), 1);

    let (stage, tool, session) = with_a_command([bash(&["npm test && sleep 600"]), say("I look.")]).await;
    session.send(prompt_of("look at the log")).await;
    tokio::time::sleep(Duration::from_millis(2_600)).await;
    assert_eq!(stage.requests().len(), 1, "it works, so it is waited for");
    tool.ends.notify_one();
    until_turn_ends(&session).await;
    assert_eq!(text_of(&results_of(&stage.requests()[1])[0]), "it is over");
}

/// What stands behind it in the same answer counted on the wait. So that doesn't begin either.
#[tokio::test]
async fn what_counted_on_the_wait_is_not_run() {
    let wait = "sleep 600";
    let (stage, tool, session) = with_a_command([bash(&[wait, "./deploy.sh"]), say("I look first.")]).await;
    session.send(prompt_of("is it there?")).await;
    until_turn_ends(&session).await;
    assert_eq!(tool.runs(), [wait]);
    let request = &stage.requests()[1];
    let results = results_of(request);
    assert!(text_of(&results[0]).contains("in the background") && text_of(&results[1]).contains("Not run"));
    assert_eq!(request.messages.last().unwrap().plain_text(), "is it there?");
    is_whole(request);
}

/// Ctrl+B leaves the same gap. What only looks at something may go on.
#[tokio::test]
async fn ctrl_b_holds_back_what_comes_after() {
    let all = [
        ("c1", "Bash", r#"{"command": "sleep 600"}"#),
        ("c2", "Look", "{}"),
        ("c3", "Bash", r#"{"command": "./deploy.sh"}"#),
        ("c4", "Task", r#"{"description": "a", "prompt": "deploy it"}"#),
    ];
    let mut stage =
        with_agents([call(&all), call(&[("c5", "Bash", r#"{"command": "./again.sh"}"#)]), say("So.")]);
    let tool = Lasting::new();
    stage.more_tools.push(tool.clone());
    stage.more_tools.push(Arc::new(FakeTool::echo("Look").reads()));
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    wait_for(&session, "the command", |body| matches!(body, EventBody::ToolStarted { .. })).await;
    session.send(Command::ToBackground { id: "c1".into() }).await;
    let held = |body: &EventBody| matches!(body, EventBody::ToolFinished { display: Some(display), .. } if display["held_back"] == true);
    wait_for(&session, "the call that is held back", held).await;
    wait_for(&session, "the next answer", |body| matches!(body, EventBody::ToolStarted { .. })).await;
    let results = results_of(&stage.requests()[1]);
    let texts: Vec<String> = results.iter().map(text_of).collect();
    assert!(texts[0].contains("in the background") && !texts[1].contains("Not run"), "{texts:?}");
    assert!(texts[2].contains("Not run") && texts[2].contains("once that has ended"), "{texts:?}");
    assert!(texts[3].contains("Not run"), "an agent can change files: {texts:?}");
    session.send(Command::ToBackground { id: "c5".into() }).await;
    until_turn_ends(&session).await;
    assert_eq!(tool.runs(), ["sleep 600", "./again.sh"], "the next answer counts on nothing");
}

/// After Esc the next turn is for the person to begin. An order that comes late changes nothing, and begins none for
/// what the program has to tell.
#[tokio::test]
async fn a_late_change_starts_nothing_after_an_interrupt() {
    let hangs = Script::raw([words("Hm")]).then_hang();
    let (stage, tool, session) = with_a_command([bash(&["npm test"]), hangs, say("Right.")]).await;
    now(&session, "go on without it").await;
    until_written(&session).await;
    session.send(Command::Interrupt).await;
    until_turn_ends(&session).await;
    tool.ends.notify_one();
    wait_for(&session, "the end", |body| matches!(body, EventBody::BackgroundFinished { .. })).await;
    for (was, changed) in [(&["gone"][..], false), (&[], true)] {
        session.send(change(was, &[])).await;
        assert_eq!(unread(&session).await, (changed, vec![]));
    }
    session.idle().await;
    assert_eq!(stage.requests().len(), 2, "nothing started by itself");
}

/// What was sent before with Enter goes along, in its order. Without words of its own the order hurries only those.
#[tokio::test]
async fn what_waits_already_is_hurried_too() {
    for words in ["third", ""] {
        let (stage, _, session) = with_a_command([bash(&["npm test"]), say("Yes.")]).await;
        session.send(prompt_of("first")).await;
        session.send(prompt_of("second")).await;
        now(&session, words).await;
        until_turn_ends(&session).await;
        let last = stage.requests()[1].messages.last().unwrap().plain_text();
        assert_eq!(last, ["first", "second", words].join("\n").trim_end());
    }
}

/// With nothing that waits it changes nothing: the command stays where it is.
#[tokio::test]
async fn nothing_is_hurried_for_nothing() {
    let (stage, tool, session) = with_a_command([bash(&["npm test"]), say("Done.")]).await;
    now(&session, "").await;
    // Answered after it, so the order before was carried out.
    session.send(change(&[], &[])).await;
    assert_eq!(unread(&session).await, (true, vec![]));
    tool.ends.notify_one();
    until_turn_ends(&session).await;
    assert_eq!(text_of(&results_of(&stage.requests()[1])[0]), "it is over");
}

/// What can't go to the background is waited for: here a tool that knows nothing of it.
#[tokio::test]
async fn an_edit_is_waited_for() {
    let gate = Arc::new(Notify::new());
    let stage = Stage::new([call(&[("e", "Edit", "{}"), ("f", "Edit", r#"{"b":1}"#)]), say("Good.")])
        .with(FakeTool::echo("Edit").writes().waits_for(&gate));
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    wait_for(&session, "the edit", |body| matches!(body, EventBody::ToolStarted { .. })).await;
    now(&session, "use tabs").await;
    gate.notify_one();
    until_turn_ends(&session).await;
    let results = results_of(&stage.requests()[1]);
    assert_eq!(text_of(&results[0]), "{}", "it came to its end");
    assert!(text_of(&results[1]).contains("Not run") && stage.tools[0].count() == 1);
}

/// A question that stands there is waited for, and nobody is asked about what won't run.
#[tokio::test]
async fn a_yes_that_somebody_waits_for_still_counts() {
    let mut stage = Stage::new([bash(&["npm test", "git commit"]), say("Good.")]).asks_about("Bash");
    let tool = Lasting::new();
    stage.more_tools.push(tool.clone());
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    let asked =
        wait_for(&session, "a question", |body| matches!(body, EventBody::PermissionRequested { .. })).await;
    now(&session, "be quick").await;
    let EventBody::PermissionRequested { request_id, .. } = asked.body else { panic!() };
    session.send(Command::Permission { request_id, decision: Decision::Allow }).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(count(&events, |body| matches!(body, EventBody::PermissionRequested { .. })), 0);
    assert_eq!(tool.runs(), ["npm test"], "it was allowed, so it runs, and nobody waits for it");
    assert_eq!(read(&stage.requests()[1], "be quick"), 1);
}

/// The answer ends where it is, stays in the conversation, and the same turn goes on.
#[tokio::test]
async fn an_answer_is_cut_and_the_turn_goes_on() {
    let stage = Stage::new([Script::raw([words("The first half of ")]).then_hang(), say("Shorter.")]);
    let session = stage.start();
    session.send(prompt_of("explain")).await;
    until_written(&session).await;
    now(&session, "shorter, please").await;
    let events = until_turn_ends(&session).await;
    assert_eq!((outcome(&events), turns(&events)), (TurnOutcome::Done, 0));
    let order: Vec<&str> = events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::AnswerCut => Some("cut"),
            EventBody::MessageAdded { message } if message.role == Role::User => Some("words"),
            EventBody::MessageAdded { .. } => Some("answer"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["answer", "cut", "words", "answer"]);
    let requests = stage.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].messages[1].plain_text(), "The first half of ");
    assert!(
        read(&requests[1], "shorter, please") == 1 && read(&requests[1], "did not wait for the end") == 1
    );
    keeps_all(&requests);
    is_whole(&requests[1]);
}

/// Half a call and thinking without its end never get into the history: a provider would refuse every request after.
#[tokio::test]
async fn nothing_half_is_left_of_an_answer() {
    let begun = [
        vec![ModelEvent::ToolCallStart { index: 0, id: "h".into(), name: "Bash".into() }, half_an_argument()],
        vec![thought("Let me think about"), words("")],
    ];
    for events in begun {
        let stage = Stage::new([Script::raw(events).then_hang(), say("Good.")]).with(FakeTool::echo("Bash"));
        let session = stage.start();
        session.send(prompt_of("begin")).await;
        wait_for(&session, "a beginning", |body| {
            matches!(body, EventBody::ToolCallDelta { .. } | EventBody::ReasoningDelta { .. })
        })
        .await;
        now(&session, "something else").await;
        let events = until_turn_ends(&session).await;
        assert_eq!(
            (outcome(&events), count(&events, |body| *body == EventBody::AnswerCut)),
            (TurnOutcome::Done, 1)
        );
        let requests = stage.requests();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].messages.iter().all(|message| message.role == Role::User), "{requests:#?}");
        assert!(stage.tools[0].count() == 0 && read(&requests[1], "something else") == 1);
        is_whole(&requests[1]);
    }
}

fn half_an_argument() -> ModelEvent {
    ModelEvent::ToolCallDelta { index: 0, arguments: r#"{"command": "rm"#.into() }
}

/// A pause before another try ends, and the words go along with the next one. Nothing is asked twice.
#[tokio::test]
async fn a_pause_before_another_try_is_not_waited_for() {
    let mut stage = Stage::new([refuse(busy("503 from the provider")), say("Here I am.")]);
    let hour = Duration::from_secs(3_600);
    stage.retry = RetryPolicy { first_wait: hour, longest_wait: hour, at_least: hour, ..stage.retry };
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    wait_for(&session, "the pause", |body| matches!(body, EventBody::Retrying { .. })).await;
    now(&session, "are you there?").await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let requests = stage.requests();
    assert_eq!((requests.len(), read(&requests[1], "are you there?")), (2, 1));
    is_whole(&requests[1]);
}

/// A provider refused a result, and the next try without it waits. Nobody knows yet that it was the result, so the
/// model has it again after the person was read.
#[tokio::test]
async fn what_was_left_out_comes_back() {
    let about_content = true;
    let refused = blinkcode_api::ModelError::Refused { message: "403: not this".into(), about_content };
    let scripts = [call(&[("r", "Read", "{}")]), refuse(refused), refuse(busy("503")), say("Good.")];
    let mut stage =
        Stage::new(scripts).with(FakeTool::new("Read", |_, _| Ok(ToolOutput::text("shell code"))).reads());
    let hour = Duration::from_secs(3_600);
    stage.retry = RetryPolicy { first_wait: hour, longest_wait: hour, at_least: hour, ..stage.retry };
    let session = stage.start();
    session.send(prompt_of("look")).await;
    wait_for(&session, "the pause", |body| matches!(body, EventBody::Retrying { .. })).await;
    now(&session, "and the other file").await;
    until_turn_ends(&session).await;
    let has = |request: &ModelRequest| format!("{:?}", request.messages).contains("shell code");
    assert_eq!(stage.requests().iter().map(has).collect::<Vec<_>>(), [false, true, false, true]);
}

/// Esc and "now" in either order, at every moment of a turn: Esc wins over what came before it, and words are read
/// once or given back once, never both and never neither.
#[tokio::test]
async fn esc_and_now_at_the_same_moment() {
    for (step, esc_first) in (0..40).flat_map(|step| [(step, false), (step, true)]) {
        let stage = Stage::new([bash(&["a", "b"]), say("One of many.")])
            .with(FakeTool::echo("Bash").takes(Duration::from_micros(200)));
        stage.model.answer_all_else(say("Good."));
        *stage.model.slow.lock().unwrap() = Some((Duration::from_micros(150), Duration::from_micros(150)));
        let session = stage.start();
        session.send(prompt_of("begin")).await;
        tokio::time::sleep(Duration::from_micros(step * 40)).await;
        let (wanted, hurry) = (prompt_of("wanted"), Command::ReadNow { agent_id: None });
        let orders =
            if esc_first { [Command::Interrupt, wanted, hurry] } else { [wanted, hurry, Command::Interrupt] };
        for order in orders {
            session.send(order).await;
        }
        let mut events = Vec::new();
        tokio::time::timeout(HANGS, session.idle()).await.expect("it comes to rest");
        while let Some(event) = session.try_next_event() {
            events.push(event);
        }
        let given = returned(&events).iter().filter(|text| *text == "wanted").count();
        let was_read =
            messages(&events).iter().filter(|message| message.plain_text().contains("wanted")).count();
        assert_eq!(given + was_read, 1, "step {step}, esc first {esc_first}: {events:#?}");
        assert!(!esc_first || was_read == 1, "what is written after Esc is a new start");
        stage.requests().iter().for_each(is_whole);
    }
}

/// F-0201: edited, moved and removed before anybody has read them. The model reads only what came of it.
#[tokio::test]
async fn what_waits_can_be_changed() {
    let (stage, tool, session) = with_a_command([bash(&["npm test"]), say("Done.")]).await;
    for words in ["one", "two", "three"] {
        session.send(prompt_of(words)).await;
    }
    session.send(change(&["one", "two", "three"], &["three", "ONE", "two"])).await;
    assert_eq!(unread(&session).await, (true, all(&["three", "ONE", "two"])));
    // Somebody else, or the same one too fast, goes by what was before: nothing happens, and they hear what there is.
    session.send(change(&["one", "two", "three"], &[])).await;
    assert_eq!(unread(&session).await, (false, all(&["three", "ONE", "two"])));
    session.send(change(&["three", "ONE", "two"], &["three", "ONE"])).await;
    assert_eq!(unread(&session).await, (true, all(&["three", "ONE"])));
    tool.ends.notify_one();
    until_turn_ends(&session).await;
    let requests = stage.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].messages.last().unwrap().plain_text(), "three\nONE");
    keeps_all(&requests);
}

/// Nothing runs any more when the answer comes: what is put there is read at once, and not forgotten.
#[tokio::test]
async fn what_is_put_back_after_the_turn_starts_the_next_one() {
    let stage = Stage::new([say("One."), say("Two.")]);
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    until_turn_ends(&session).await;
    session.send(change(&[], &["changed"])).await;
    assert_eq!(unread(&session).await, (true, all(&["changed"])));
    until_turn_ends(&session).await;
    assert_eq!(read(&stage.requests()[1], "changed"), 1);
}

/// What another agent wants from one that waits for its place is no word of the person.
#[tokio::test]
async fn a_task_is_not_among_the_unread() {
    let scripts = [
        call(&[
            ("t1", "Task", r#"{"description": "a", "prompt": "the first job", "run_in_background": true}"#),
            ("t2", "Task", r#"{"description": "b", "prompt": "the second job", "run_in_background": true}"#),
        ]),
        say("Both began."),
    ];
    let mut stage = with_agents(scripts);
    stage.agents.limits.parallel = 1;
    for job in ["the first job", "the second job"] {
        when(&stage, job, [Script::raw([words("Hm")]).then_hang()]);
    }
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    until_turn_ends(&session).await;
    for id in ["a1", "a2"] {
        let agent_id = Some(id.to_owned());
        let order = Command::ChangeUnread { request_id: "r1".into(), was: vec![], now: vec![], agent_id };
        session.send(order).await;
        assert_eq!(unread(&session).await.1, all(&[]), "{id}");
    }
}

/// A note of the program between two prompts stays, whatever becomes of them.
#[tokio::test]
async fn all_can_be_taken_back() {
    let (stage, tool, session) = with_a_command([bash(&["npm test"]), say("Done.")]).await;
    session.send(prompt_of("one")).await;
    session.send(prompt_of("two")).await;
    session.send(change(&["one", "two"], &[])).await;
    assert_eq!(unread(&session).await, (true, vec![]));
    tool.ends.notify_one();
    until_turn_ends(&session).await;
    let requests = stage.requests();
    assert!(requests.len() == 2 && read(&requests[1], "one") + read(&requests[1], "two") == 0);
}

/// Changed at the moment it is read: one of the two, whatever the moment, and a turn that lost its words asks no
/// model.
#[tokio::test]
async fn changed_at_the_moment_it_is_read() {
    for step in 0..60 {
        let stage = Stage::new([]);
        stage.model.answer_all_else(say("Good."));
        let session = stage.start();
        session.send(prompt_of("old")).await;
        tokio::time::sleep(Duration::from_micros(step * 15)).await;
        let to: &[&str] = if step % 2 == 0 { &["new"] } else { &[] };
        session.send(change(&["old"], to)).await;
        let mut events = Vec::new();
        tokio::time::timeout(HANGS, session.idle()).await.expect("it comes to rest");
        while let Some(event) = session.try_next_event() {
            events.push(event);
        }
        let changed =
            events.iter().any(|event| matches!(event.body, EventBody::Unread { changed: true, .. }));
        let messages = messages(&events);
        let read = |words: &str| messages.iter().filter(|message| message.plain_text() == words).count();
        assert_eq!(read("old"), usize::from(!changed), "step {step}: {events:#?}");
        assert_eq!(read("new"), usize::from(changed && !to.is_empty()), "step {step}: {events:#?}");
        assert_eq!(stage.requests().len(), read("old") + read("new"), "a model was asked about nothing");
        stage.requests().iter().for_each(is_whole);
    }
}

/// An error of the model gives back what it has not read.
#[tokio::test]
async fn a_failed_turn_gives_back_what_was_not_read() {
    let gate = Arc::new(Notify::new());
    let refusal = blinkcode_api::ModelError::BadRequest { message: "no".into() };
    let stage = Stage::new([call(&[("e", "Edit", "{}")]), refuse(refusal)])
        .with(FakeTool::echo("Edit").writes().waits_for(&gate));
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    wait_for(&session, "the edit", |body| matches!(body, EventBody::ToolStarted { .. })).await;
    session.send(prompt_of("was read")).await;
    gate.notify_one();
    let mut events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Failed);
    session.idle().await;
    events.extend(std::iter::from_fn(|| session.try_next_event()));
    // It stands in the conversation, and the next request has it.
    assert_eq!((returned(&events).len(), read(&stage.requests()[1], "was read")), (0, 1));
}

/// The window is closed: the session's file has what nobody has read, for whoever opens it again.
#[tokio::test]
async fn a_closed_window_keeps_unread_words() {
    let (stage, _, session) = with_a_command([bash(&["npm test"])]).await;
    session.send(prompt_of("and then the docs")).await;
    session.send(Command::Shutdown).await;
    let mut events = Vec::new();
    while let Some(event) = tokio::time::timeout(HANGS, session.next_event()).await.expect("it ends") {
        events.push(event);
    }
    assert_eq!(returned(&events), ["and then the docs"]);
    assert_eq!(stage.requests().len(), 1);
}

/// Making room is paid, so it comes to its end. What was written meanwhile is read right after it.
#[tokio::test]
async fn making_room_is_not_cut() {
    let stage = Stage::new([say("One."), say("Two.")]).summarises([say("All of it, in short.")]);
    *stage.model.slow.lock().unwrap() = Some((Duration::from_millis(20), Duration::ZERO));
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: None }).await;
    now(&session, "go on").await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert_eq!(stage.model.summary_requests.lock().unwrap().len(), 1);
    assert_eq!(read(stage.requests().last().unwrap(), "go on"), 1);
}

/// An agent that somebody waits for goes on, and what it finds comes later.
#[tokio::test]
async fn an_agent_goes_to_the_background() {
    let stage = with_agents([
        task(json!({"description": "look", "prompt": "look around"})),
        say("Fine."),
        say("Ah."),
    ]);
    when(&stage, "look around", [Script::raw([words("I look at ")]).then_hang()]);
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    wait_for(&session, "the agent", |body| matches!(body, EventBody::AgentStarted { .. })).await;
    now(&session, "something else").await;
    let events = until_turn_ends(&session).await;
    assert_eq!(count(&events, |body| matches!(body, EventBody::AgentFinished { .. })), 0, "it goes on");
    let last = stage.requests().into_iter().rfind(|request| read(request, "begin") == 1).unwrap();
    assert_eq!(read(&last, "something else"), 1);
    is_whole(&last);
}

/// The same for the agent whose page is open. What another agent wants from it, nobody takes back.
#[tokio::test]
async fn an_agent_hears_at_once_too() {
    let stage = with_agents([
        task(json!({"description": "look", "prompt": "look around", "run_in_background": true})),
        say("Fine."),
    ]);
    when(&stage, "look around", [Script::raw([words("I look at ")]).then_hang(), say("Only there, then.")]);
    stage.model.answer_all_else(say("Ah."));
    let session = stage.start();
    session.send(prompt_of("begin")).await;
    let started =
        wait_for(&session, "the agent", |body| matches!(body, EventBody::AgentStarted { .. })).await;
    let EventBody::AgentStarted { id, .. } = started.body else { panic!() };
    while stage
        .requests()
        .iter()
        .all(|request| read(request, "look around") == 0 || request.messages.len() > 1)
    {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let text = "only in src".into();
    session.send(Command::AgentMessage { agent_id: id.clone(), text }).await;
    session.send(Command::ReadNow { agent_id: Some(id) }).await;
    let finished =
        wait_for(&session, "its end", |body| matches!(body, EventBody::AgentFinished { .. })).await;
    assert!(matches!(finished.body, EventBody::AgentFinished { ok: true, .. }));
    let of_agent: Vec<ModelRequest> = requests_with(&stage, "look around");
    let last = of_agent.last().unwrap();
    assert_eq!((of_agent.len(), read(last, "only in src")), (2, 1));
    is_whole(last);
}
