//! Making room in a long conversation, without losing the task, the rules or the money.

mod support;

use blinkcode_api::{ModelError, ToolOutput};
use blinkcode_engine::{Compaction, Resume};
use blinkcode_models::{estimate_message, estimate_request};
use blinkcode_protocol::{Command, ErrorKind, Event, EventBody, Message, Role, TurnOutcome};
use support::*;

/// A model that can read 20,000 tokens and begins to make room at 16,000.
fn small(scripts: impl IntoIterator<Item = Script>) -> Stage {
    // A server that sends no counts, so the sizes here are the real ones.
    let mut stage = Stage::new(scripts.into_iter().map(|script| script.counts(0)));
    stage.info.context_window = 20_000;
    stage.info.max_output_tokens = Some(2_000);
    stage.opening = Some("<environment>\nDate: 2026-12-30\n</environment>\n\nAlways use tabs.".into());
    stage
}

fn compactions(events: &[Event]) -> Vec<EventBody> {
    events
        .iter()
        .map(|event| event.body.clone())
        .filter(|body| matches!(body, EventBody::Compacted { .. } | EventBody::CompactionFailed { .. }))
        .collect()
}

fn read(n: usize) -> Script {
    call(&[("c", "Read", &format!("{{\"offset\":{n}}}"))])
}

fn long_file(tokens: usize) -> FakeTool {
    FakeTool::new("Read", move |input, _| Ok(ToolOutput::text(format!("{input} {}", "word ".repeat(tokens)))))
}

/// The cheap way comes first: old results go, and no model is asked.
#[tokio::test]
async fn old_results_are_cleared_before_anything_is_summarised() {
    let stage = small((0..6).map(read).chain([say("done")])).with(long_file(3_000));
    let events = stage.play("read it all").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let [
        EventBody::Compacted {
            before_tokens,
            after_tokens,
            summary,
            start: None,
            cleared_before: Some(seq),
            ..
        },
    ] = &compactions(&events)[..]
    else {
        panic!("{:?}", compactions(&events));
    };
    assert!(before_tokens > after_tokens && summary.is_empty());
    assert!(stage.model.summary_requests.lock().unwrap().is_empty());
    let requests = stage.requests();
    let last = requests.last().unwrap();
    let texts: Vec<String> =
        last.messages.iter().filter(|m| m.role == Role::Tool).map(|m| format!("{m:?}")).collect();
    assert!(texts[0].contains("Cleared to make room") && !texts.last().unwrap().contains("Cleared"));
    assert_eq!(last.messages[0], requests[0].messages[0], "the task stays as it was");
    // Whoever replays the file clears exactly the messages before this number.
    let replayed = events.iter().filter_map(|event| match &event.body {
        EventBody::MessageAdded { message } => Some((event.seq, message.clone())),
        _ => None,
    });
    let mut before: Option<Message> = None;
    let cleared = replayed
        .map(|(number, mut message)| {
            if number < *seq {
                message.clear_results(before.as_ref(), &mut |_| None);
            }
            before = Some(message.clone());
            message
        })
        .take(last.messages.len());
    assert!(cleared.zip(&last.messages).all(|(replayed, sent)| replayed.parts == sent.parts));
}

/// MODEL-201, MODEL-202, MODEL-195, MODEL-259, AGENT-035
#[tokio::test]
async fn a_summary_takes_the_place_of_the_start() {
    let long = |n: usize| {
        call(&[("c", "Write", &format!("{{\"n\":{n},\"text\":\"{}\"}}", "word ".repeat(2_500)))]).counts(0)
    };
    let stage = small((0..7).map(long).chain([say("All done.")]))
        .summarises([say("Files 0 to 4 are written.")])
        .with(FakeTool::new("Write", |_, _| Ok(ToolOutput::text("ok"))));
    let session = stage.start();
    session.send(prompt_of("Write seven files. Don't touch api/.")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert_eq!(stage.tools[0].count(), 7, "nothing is done twice");
    let [EventBody::Compacted { summary, start: Some(start), kept_from, before_tokens, after_tokens, .. }] =
        &compactions(&events)[..]
    else {
        panic!("{:?}", compactions(&events));
    };
    assert_eq!(summary, "Files 0 to 4 are written.");
    assert!(after_tokens < before_tokens);
    let request = stage.requests().last().unwrap().clone();
    let first = request.messages[0].plain_text();
    assert_eq!(first, *start);
    assert!(first.contains("Always use tabs."), "the instructions are there whole");
    assert!(first.contains("Write seven files. Don't touch api/."), "and so are the person's words");
    assert!(first.contains("Files 0 to 4 are written.") && first.contains("not a new order"));
    // What came while the summary was written is still there word for word.
    if let Some(number) = kept_from {
        let kept = events.iter().find(|event| event.seq == *number).unwrap();
        let EventBody::MessageAdded { message } = &kept.body else { panic!("{kept:?}") };
        assert_eq!(request.messages[1].parts, message.parts);
    }
    assert_eq!(session.spent().calls, 9, "the summary is counted too");
    // The question for the summary began like the request before it, so the cache is used.
    let asked = stage.model.summary_requests.lock().unwrap()[0].clone();
    assert_eq!((&asked.system, &asked.tools), (&request.system, &request.tools));
    assert_eq!(asked.messages[0], stage.requests()[0].messages[0]);
}

/// MODEL-197, MODEL-200
#[tokio::test]
async fn a_failed_summary_leaves_everything_as_it_was() {
    let mut stage = small([say("one"), say("two"), say("three")])
        .summarises(std::iter::repeat_with(|| refuse(busy("the provider is down"))).take(20));
    stage.info.context_window = 40_000;
    stage.compaction = Compaction { at_percent: Some(20), ..Compaction::default() };
    let session = stage.start();
    session.send(prompt_of(&"word ".repeat(9_000))).await;
    until_turn_ends(&session).await;
    session.send(prompt_of("and now?")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done, "there is still room, so the work goes on");
    let [EventBody::CompactionFailed { reason }] = &compactions(&events)[..] else { panic!("{events:?}") };
    assert!(reason.contains("the provider is down"));
    let requests = stage.requests();
    assert_eq!(requests[1].messages[..2], [requests[0].messages[0].clone(), requests[1].messages[1].clone()]);
    session.send(prompt_of("and now?")).await;
    let events = until_turn_ends(&session).await;
    assert!(compactions(&events).is_empty(), "it is not tried again at the same size");
}

/// MODEL-204
#[tokio::test]
async fn a_call_in_place_of_a_summary_is_not_run() {
    let push = call(&[("x", "Bash", r#"{"command":"git push"}"#)]);
    let stage =
        small([say("one"), say("two")]).summarises([push, say("We talked.")]).with(FakeTool::echo("Bash"));
    let session = stage.start();
    session.send(prompt_of("hello")).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: Some("keep the port number".into()) }).await;
    session.idle().await;
    assert_eq!(stage.tools[0].count(), 0);
    let asked = stage.model.summary_requests.lock().unwrap().len();
    assert_eq!(asked, 2);
    session.send(prompt_of("go on")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(compactions(&events).len(), 1);
    assert!(stage.requests()[1].messages[0].plain_text().contains("We talked."));
}

/// Some models write a call as text when no tool is offered. That is no summary either.
#[tokio::test]
async fn a_call_as_text_is_no_summary() {
    let scrap = "<｜DSML｜ calls>\n<｜DSML｜ invoke name=\"bash\">\ncat notes.md";
    let stage = small([say("one"), say("two")]).summarises([say(scrap), say("We talked.")]);
    let session = stage.start();
    session.send(prompt_of("hello")).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: None }).await;
    session.idle().await;
    let asked: Vec<String> = stage.model.summary_requests.lock().unwrap().iter().map(last_words).collect();
    let is_told = |text: &String| text.contains("There are no tools here");
    assert_eq!(asked.iter().map(is_told).collect::<Vec<_>>(), [false, true]);
    session.send(prompt_of("go on")).await;
    until_turn_ends(&session).await;
    let start = stage.requests()[1].messages[0].plain_text();
    assert!(start.contains("We talked.") && !start.contains("DSML"), "{start}");
}

fn last_words(request: &blinkcode_protocol::ModelRequest) -> String {
    request.messages.last().map(|message| message.plain_text()).unwrap_or_default()
}

/// CC-738, MODEL-208
#[tokio::test]
async fn the_person_can_ask_for_it_and_say_what_to_keep() {
    let stage = small([say("Shall I go on?"), say("Good.")]).summarises([say("A question is open.")]);
    let session = stage.start();
    session.send(Command::Compact { instructions: None }).await;
    wait_for(
        &session,
        "a word",
        |body| matches!(body, EventBody::Notice { text } if text.contains("nothing to summarise")),
    )
    .await;
    session.send(prompt_of("hello")).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: Some("keep the port number".into()) }).await;
    session.idle().await;
    let asked = stage.model.summary_requests.lock().unwrap()[0].messages.last().unwrap().plain_text();
    assert!(asked.ends_with("The person asks for this in the summary: keep the port number"));
    assert_eq!(stage.requests().len(), 1, "it starts no turn");
    session.send(prompt_of("yes")).await;
    until_turn_ends(&session).await;
    let messages = &stage.requests()[1].messages;
    assert_eq!(messages.len(), 2);
    assert!(!messages[0].plain_text().contains("in the middle of the work"));
    assert_eq!(messages[1].plain_text(), "yes");
}

/// MODEL-205
#[tokio::test]
async fn escape_and_new_words_while_the_summary_is_written() {
    let stage = small([say("one"), say("two")]).summarises([Script::raw([words("The ")]).then_hang()]);
    let session = stage.start();
    session.send(prompt_of("hello")).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: None }).await;
    wait_for(&session, "the start", |body| matches!(body, EventBody::CompactionStarted)).await;
    session.send(Command::Interrupt).await;
    session.send(prompt_of("also fix the tests")).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    let request = &stage.requests()[1];
    assert_eq!(request.messages.len(), 3, "the whole history is there");
    assert!(request.messages[2].plain_text().ends_with("also fix the tests"));
}

/// MODEL-192, MODEL-171
#[tokio::test]
async fn a_provider_that_says_too_long_leads_to_a_summary_and_one_more_try() {
    let too_long = || refuse(ModelError::ContextTooLong { message: "prompt is too long".into() });
    let stage = small([say("one"), too_long(), say("two")]).summarises([say("We said hello.")]);
    let session = stage.start();
    session.send(prompt_of("hello")).await;
    until_turn_ends(&session).await;
    session.send(prompt_of("more")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    assert_eq!(compactions(&events).len(), 1);
    // A first message that is too long can't be made shorter by a summary.
    let stage = small([too_long(), say("never")]);
    let events = stage.play("hello").await;
    assert_eq!(outcome(&events), TurnOutcome::Failed);
    assert_eq!(stage.requests().len(), 1);
}

/// MODEL-221: who read all of it writes the summary, and the new model begins with that.
#[tokio::test]
async fn the_old_model_writes_the_summary_for_a_smaller_one() {
    let long = |n: usize| call(&[("c", "Read", &format!("{{\"n\":{n}}}"))]).counts(0);
    let mut stage = small((0..5).map(long).chain([say("Read.").counts(0), say("Here I am.").counts(0)]))
        .summarises([say("Five files were read.")])
        .with(long_file(6_000));
    stage.info.context_window = 100_000;
    stage.windows.insert("small".into(), 20_000);
    let session = stage.start();
    session.send(prompt_of("read all")).await;
    until_turn_ends(&session).await;
    session.send(Command::SetModel { model: "small".into() }).await;
    session.send(prompt_of("and now?")).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    let asked = stage.model.summary_requests.lock().unwrap().clone();
    let last = stage.requests().last().unwrap().clone();
    assert_eq!((asked.len(), last.model.as_str()), (1, "small"));
    assert_eq!(asked[0].model, stage.requests()[0].model, "the old model writes it");
    let results = asked[0].messages.iter().filter(|message| message.role == Role::Tool);
    assert!(
        results.clone().count() == 5 && results.clone().all(|m| estimate_message(m) > 5_000),
        "it reads all"
    );
    assert!(last.messages[0].plain_text().contains("Five files were read."));
    assert!(estimate_request(&last) < 16_000);
}

/// A refusal without a number is one step down that is remembered, not the first of many.
#[tokio::test]
async fn a_window_nobody_names_is_learned_from_one_refusal() {
    let too_long = refuse(ModelError::ContextTooLong { message: "Input is too long.".into() });
    let steps = (0..12).map(|n| say(&format!("{n} {}", "word ".repeat(1_500))).counts(0));
    let mut stage = small([too_long].into_iter().chain(steps)).summarises((0..9).map(|_| say("So far.")));
    stage.resume = Some(Resume {
        messages: vec![Message::user("Go."), Message::assistant("word ".repeat(11_000))],
        turn: 1,
        ..Resume::default()
    });
    let session = stage.start();
    for _ in 0..12 {
        session.send(prompt_of("more")).await;
        assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    }
    let sizes: Vec<u64> = stage.requests().iter().map(estimate_request).collect();
    let after = sizes[1..].iter().max().unwrap();
    assert!(*after < sizes[0] * 9 / 10, "never again as long as what was refused: {sizes:?}");
}

/// Also when it is the first message, and only the provider knows that it is too long.
#[tokio::test]
async fn a_first_message_that_is_refused_is_sent_shorter() {
    let too_long = refuse(ModelError::ContextTooLong { message: "Input is too long.".into() });
    let stage = small([too_long, say("I see.")]);
    let log = format!("Here is the log.\n{}\nWhat broke?", "word ".repeat(12_000));
    let events = stage.play(&log).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let sizes: Vec<u64> = stage.requests().iter().map(estimate_request).collect();
    assert!(sizes.len() == 2 && sizes[1] < sizes[0] * 3 / 4, "{sizes:?}");
    assert!(stage.requests()[1].messages[0].plain_text().ends_with("What broke?"));
}

/// MODEL-193
#[tokio::test]
async fn a_first_message_that_can_not_fit_loses_its_middle() {
    let stage = small([say("I see.")]);
    let log = format!("Here is the log.\n{}\nWhat broke?", "word ".repeat(30_000));
    let events = stage.play(&log).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let said = stage.requests()[0].messages[0].plain_text();
    assert!(said.contains("Here is the log.") && said.ends_with("What broke?"));
    assert!(said.contains("left out") && said.contains("Always use tabs."));
    let notice = events.iter().find_map(|event| match &event.body {
        EventBody::Notice { text } => Some(text.clone()),
        _ => None,
    });
    assert!(notice.unwrap().contains("the start and the end"), "the person is told");
}

/// MODEL-199: a result is shortened, and an answer of the model can't be.
#[tokio::test]
async fn what_fills_the_context_again_and_again_is_named() {
    let long = |n: usize| {
        call(&[("c", "Write", &format!("{{\"n\":{n},\"text\":\"{}\"}}", "word ".repeat(12_000)))]).counts(0)
    };
    let stage = small((0..40).map(long))
        .summarises((0..20).map(|_| say("Writing.")))
        .with(FakeTool::new("Write", |_, _| Ok(ToolOutput::text("ok"))));
    let events = stage.play("write").await;
    assert_eq!(outcome(&events), TurnOutcome::Failed);
    let error = events.iter().find_map(|event| match &event.body {
        EventBody::Error { kind: ErrorKind::ContextTooLong, message, .. } => Some(message.clone()),
        _ => None,
    });
    assert!(error.as_ref().unwrap().contains("an answer of the model"), "{error:?}");
    assert!(stage.requests().len() < 20);

    // The same with files that are read goes on to its end.
    let steps = (0..12).map(read).chain([say("done")]);
    let stage = small(steps).summarises((0..20).map(|_| say("Reading."))).with(long_file(9_000));
    assert_eq!(outcome(&stage.play("read").await), TurnOutcome::Done);
}

/// MODEL-207: a long session that was left alone is not touched by itself.
#[tokio::test]
async fn nothing_happens_without_a_prompt_or_when_it_is_switched_off() {
    let mut stage = small([say("one"), say("two")]);
    stage.compaction.auto = false;
    let session = stage.start();
    session.send(prompt_of(&"word ".repeat(16_500))).await;
    until_turn_ends(&session).await;
    session.idle().await;
    session.send(prompt_of("more")).await;
    let events = until_turn_ends(&session).await;
    assert!(compactions(&events).is_empty() && stage.model.summary_requests.lock().unwrap().is_empty());
}

/// AGENT-272: the words of the person live through a second summary and a restart.
#[tokio::test]
async fn words_survive_a_restart_and_another_summary() {
    let stage = small([say("one")]).summarises([say("First.")]);
    let session = stage.start();
    session.send(prompt_of("Never push to main.")).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: None }).await;
    let done = wait_for(&session, "the summary", |body| matches!(body, EventBody::Compacted { .. })).await;
    let EventBody::Compacted { start: Some(start), .. } = done.body else { panic!() };

    let mut again = small([say("two"), say("three")]).summarises([say("Second.")]);
    let (messages, words) = (vec![Message::user(start)], vec!["Never push to main.".into()]);
    again.resume = Some(Resume { messages, words, turn: 1, ..Resume::default() });
    let session = again.start();
    session.send(prompt_of("Now fix it.")).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: None }).await;
    session.idle().await;
    session.send(prompt_of("Go.")).await;
    until_turn_ends(&session).await;
    let first = again.requests()[1].messages[0].plain_text();
    assert!(first.contains("Never push to main.") && first.contains("Now fix it."));
    assert!(first.contains("Second.") && !first.contains("First."));
    assert_eq!(first.matches("Always use tabs.").count(), 1);
}

/// A session of 20,000 messages that is far larger than the window. Work that grows with the
/// square of them would take minutes before the first request leaves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_huge_session_is_summarised_before_anybody_gives_up() {
    let mut stage = Stage::new([say("Here I am.")]).summarises([say("A long story.")]);
    let words = "a few words of a long story that nobody reads to its end ".repeat(4);
    let messages = (0..10_000)
        .flat_map(|n| [Message::user(format!("{n} {words}")), Message::assistant(format!("{n} {words}"))]);
    stage.resume = Some(Resume { messages: messages.collect(), turn: 10_000, ..Resume::default() });
    let session = stage.start();
    session.send(prompt_of("go on")).await;
    let answered = async {
        while let Some(event) = session.next_event().await {
            if matches!(event.body, EventBody::TurnFinished { .. }) {
                return;
            }
        }
    };
    // Far more than it needs. It only ends a test that would go on for ever.
    tokio::time::timeout(HANGS, answered).await.expect("it is done in time");
    assert_eq!(stage.requests().len(), 1);
    let summary = stage.model.summary_requests.lock().unwrap()[0].messages.len();
    assert!(summary > 1 && summary < 20_000, "{summary}");
}
