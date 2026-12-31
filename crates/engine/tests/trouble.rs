//! What goes wrong in the middle of a turn, and what is left afterwards.

mod support;

use std::sync::atomic::Ordering;

use blinkcode_api::{ModelError, ToolOutput};
use blinkcode_models::estimate_request;
use blinkcode_protocol::{
    Command, Decision, EventBody, ModelRequest, Part, PermissionMode, ToolContent, TurnOutcome,
};
use support::*;

fn pictures(request: &ModelRequest) -> usize {
    let parts = request.messages.iter().flat_map(|message| &message.parts);
    parts
        .map(|part| match part {
            Part::Image { .. } => 1,
            Part::ToolResult(result) => {
                result.content.iter().filter(|content| matches!(content, ToolContent::Image { .. })).count()
            }
            _ => 0,
        })
        .sum()
}

fn with_picture(text: &str) -> Command {
    let picture = Part::Image { media_type: "image/png".into(), data: "aGVsbG8=".into() };
    Command::Prompt { parts: vec![Part::Text { text: text.into() }, picture] }
}

/// AGENT-418, MODEL-229: one bad picture doesn't break every request after it, and a good one
/// that came before stays.
#[tokio::test]
async fn a_picture_that_is_refused_is_left_out() {
    let no = ModelError::BadRequest { message: "400: could not process image".into() };
    let stage = Stage::new([say("A cat."), refuse(no), say("I see only one."), say("Hello.")]);
    let session = stage.start();
    session.send(with_picture("what is it?")).await;
    until_turn_ends(&session).await;
    session.send(with_picture("and this?")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let said =
        |body: &EventBody| matches!(body, EventBody::Notice { text } if text.contains("refused a picture"));
    assert_eq!(count(&events, said), 1);
    session.send(prompt_of("hello")).await;
    until_turn_ends(&session).await;
    let asked = stage.requests();
    assert_eq!(asked.iter().map(pictures).collect::<Vec<_>>(), [1, 2, 1, 1]);
    assert!(asked[2].messages.last().unwrap().plain_text().contains("The provider could not read it"));
    assert_eq!(asked[1].messages[0], asked[2].messages[0], "what was accepted is sent as it was");
}

/// MODEL-232: more pictures than a provider reads. The older half goes at once, so that not every
/// new one changes the start, and the newest is always there.
#[tokio::test]
async fn old_pictures_make_room_for_new_ones() {
    let looks: Vec<Script> = (0..90).map(|n| call(&[("p", "Read", &format!("{{\"n\":{n}}}"))])).collect();
    let picture = |size: usize| {
        FakeTool::new("Read", move |_, _| {
            let image = ToolContent::Image { media_type: "image/png".into(), data: "A".repeat(size) };
            Ok(ToolOutput { content: vec![image], ..ToolOutput::text("") })
        })
        .reads()
    };
    let mut stage = Stage::new([looks, vec![say("Seen.")]].concat()).with(picture(100));
    stage.info.context_window = 10_000_000;
    let events = stage.play("look at all").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let sent: Vec<usize> = stage.requests().iter().map(pictures).collect();
    assert_eq!((sent[80], sent[81], sent[90]), (80, 40, 49));
    let said =
        |body: &EventBody| matches!(body, EventBody::Notice { text } if text.contains("more pictures"));
    assert_eq!(count(&events, said), 1);

    // By their size, too. One that is too large alone is still sent: the provider says so itself.
    let three = (0..3).map(|n| call(&[("p", "Read", &format!("{{\"n\":{n}}}"))]));
    let mut stage = Stage::new(three.chain([say("Seen.")])).with(picture(10 << 20));
    stage.info.context_window = 100_000_000;
    stage.play("look at all").await;
    assert_eq!(stage.requests().iter().map(pictures).collect::<Vec<_>>(), [0, 1, 2, 1]);
}

/// MODEL-160: what a tool read is taken out when a provider refuses it. When that wasn't it, it
/// comes back, and a refusal of whoever asks takes nothing out.
#[tokio::test]
async fn a_result_that_is_refused_does_not_block_the_session() {
    let no =
        |about_content: bool| refuse(ModelError::Refused { message: "403: not this".into(), about_content });
    let log = || call(&[("log", "Read", r#"{"file":"exploit.log"}"#)]);
    let read = || FakeTool::new("Read", |_, _| Ok(ToolOutput::text("shell code"))).reads();
    let sent = |stage: &Stage| -> Vec<bool> {
        let has = |request: &blinkcode_protocol::ModelRequest| {
            format!("{:?}", request.messages).contains("shell code")
        };
        stage.requests().iter().map(has).collect()
    };
    let is_said = |body: &EventBody| matches!(body, EventBody::Notice { text } if text.contains("what Read had returned"));

    let stage = Stage::new([log(), no(true), say("I can't read it."), say("Hello.")]).with(read());
    let session = stage.start();
    session.send(prompt_of("look")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!((outcome(&events), count(&events, is_said)), (TurnOutcome::Done, 1));
    session.send(prompt_of("hello")).await;
    until_turn_ends(&session).await;
    assert_eq!(sent(&stage), [false, true, false, false]);
    let told = format!("{:?}", stage.requests()[2].messages.last());
    assert!(told.contains("The provider refused to pass this result on to you"), "{told}");

    for (about_content, asked) in [(true, vec![false, true, false, true]), (false, vec![false, true, true])] {
        let mut scripts = vec![log(), no(about_content)];
        scripts.extend(about_content.then(|| no(true)));
        let stage = Stage::new([scripts, vec![say("Hello.")]].concat()).with(read());
        let session = stage.start();
        session.send(prompt_of("look")).await;
        let events = until_turn_ends(&session).await;
        assert_eq!((outcome(&events), count(&events, is_said)), (TurnOutcome::Failed, 0));
        session.send(prompt_of("hello")).await;
        until_turn_ends(&session).await;
        assert_eq!(sent(&stage), asked, "about content: {about_content}");
    }
}

/// MODEL-049: the connection breaks after a call was complete, and the next answer has the same
/// call with another id.
#[tokio::test]
async fn a_call_of_a_broken_answer_never_runs() {
    let whole = call(&[("one", "Bash", r#"{"command":"rm a"}"#)]);
    let broken = Script::raw([]).followed_by(whole).then_fail(busy("connection reset"));
    // The reason never came, so the answer has not ended.
    let broken = broken.without_end();
    let stage = Stage::new([broken, call(&[("two", "Bash", r#"{"command":"rm a"}"#)]), say("Gone.")])
        .with(FakeTool::echo("Bash"));
    let events = stage.play("remove a").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert_eq!(stage.tools[0].count(), 1);
    assert_eq!(count(&events, |body| matches!(body, EventBody::Retrying { .. })), 1);
}

/// MODEL-189: six long results at once don't fit any more. The next request does.
#[tokio::test]
async fn results_that_are_too_long_together_never_leave_too_long() {
    let six: Vec<(String, String)> = (0..6).map(|n| (format!("r{n}"), format!("{{\"n\":{n}}}"))).collect();
    let six: Vec<(&str, &str, &str)> =
        six.iter().map(|(id, input)| (id.as_str(), "Read", input.as_str())).collect();
    let long = FakeTool::new("Read", |_, _| Ok(ToolOutput::text("word ".repeat(4_000)))).reads();
    let one = |n: usize| call(&[("w", "Read", &format!("{{\"warm\":{n}}}"))]).counts(0);
    let mut stage = Stage::new([one(1), one(2), call(&six).counts(0), say("Read.")])
        .summarises((0..3).map(|_| say("Two files were read.")))
        .with(long);
    stage.info.context_window = 40_000;
    stage.info.max_output_tokens = Some(2_000);
    let events = stage.play("read all").await;
    assert_eq!(outcome(&events), TurnOutcome::Done, "{:?}", events.last());
    for request in stage.requests() {
        let size = estimate_request(&request);
        assert!(size < 40_000, "{size} tokens in a window of 40,000");
    }
}

/// MODEL-194, MODEL-198: a beginning that fills the window is named, without a circle of
/// summaries.
#[tokio::test]
async fn a_beginning_that_fills_the_window_is_named() {
    let mut stage = Stage::new((0..20).map(|_| say("ok"))).summarises((0..20).map(|_| say("Nothing yet.")));
    stage.opening = Some("Rule. ".repeat(60_000));
    stage.info.context_window = 32_000;
    let events = stage.play("hello").await;
    assert_eq!(outcome(&events), TurnOutcome::Failed);
    let summaries = stage.model.summary_requests.lock().unwrap().len();
    assert!(stage.requests().is_empty() && summaries <= 2, "{summaries} summaries");
}

/// MODEL-319: the answer to a question may take an hour. No connection stays open for it.
#[tokio::test]
async fn nothing_is_held_open_while_a_question_waits() {
    let stage = Stage::new([call(&[("b", "Bash", "{}")]), say("done")])
        .with(FakeTool::echo("Bash"))
        .asks_about("Bash");
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let is_open = |body: &EventBody| matches!(body, EventBody::PermissionRequested { .. });
    let question = wait_for(&session, "the question", is_open).await;
    assert_eq!(stage.model.open_streams.load(Ordering::SeqCst), 0);
    let EventBody::PermissionRequested { request_id, .. } = question.body else { unreachable!() };
    session.send(Command::Permission { request_id, decision: Decision::Allow }).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert_eq!(
        count(&events, |body| matches!(body, EventBody::Error { .. } | EventBody::Retrying { .. })),
        0
    );
}

/// MODEL-203: what a person set stays set through a summary.
#[tokio::test]
async fn a_summary_changes_no_mode() {
    let mut stage = Stage::new([say("Seen."), call(&[("e", "Edit", "{}")]), say("ok")])
        .summarises([say("It was looked at.")])
        .with(FakeTool::echo("Edit").writes());
    stage.mode = PermissionMode::Plan;
    let session = stage.start();
    session.send(prompt_of("look")).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: None }).await;
    wait_for(&session, "the summary", |body| matches!(body, EventBody::Compacted { .. })).await;
    session.send(prompt_of("go on")).await;
    until_turn_ends(&session).await;
    assert_eq!(*stage.rules.modes.lock().unwrap(), [PermissionMode::Plan]);
    let first = stage.requests()[1].messages[0].plain_text();
    assert!(
        first.contains("It was looked at.")
            && format!("{:?}", stage.requests()[1]).contains("Plan mode is on")
    );
}
