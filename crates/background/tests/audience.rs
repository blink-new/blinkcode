//! Joining a session in the middle of an answer, and readers of every speed.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

use blinkcode_background::Audience;
use blinkcode_protocol::{Event, EventBody, Message, Role, TurnOutcome};

fn event(seq: u64, agent: Option<&str>, body: EventBody) -> Event {
    Event { seq, at: seq, agent_id: agent.map(str::to_owned), body }
}

fn text(seq: u64, agent: Option<&str>, text: &str) -> Event {
    event(seq, agent, EventBody::TextDelta { text: text.into() })
}

fn output(seq: u64, call: &str, text: &str) -> Event {
    event(seq, None, EventBody::ToolOutputDelta { call_id: call.into(), text: text.into() })
}

fn answer(seq: u64, agent: Option<&str>) -> Event {
    let message = Message { role: Role::Assistant, parts: vec![] };
    event(seq, agent, EventBody::MessageAdded { message })
}

fn note(seq: u64) -> Event {
    event(seq, None, EventBody::Notice { text: format!("note {seq}") })
}

fn finished(seq: u64, call: &str) -> Event {
    let result = blinkcode_protocol::ToolResult { call_id: call.into(), content: vec![], is_error: false };
    event(seq, None, EventBody::ToolFinished { call_id: call.into(), result, duration_ms: 1, display: None })
}

fn words(events: &[Event]) -> Vec<String> {
    let word = |event: &Event| match &event.body {
        EventBody::TextDelta { text } | EventBody::ToolOutputDelta { text, .. } => text.clone(),
        other => format!("{other:?}"),
    };
    events.iter().map(word).collect()
}

/// What was said so far comes joined, for each agent and each command, until the whole is recorded.
#[test]
fn whoever_joins_sees_the_answer_so_far() {
    let audience = Audience::default();
    for event in [
        note(1),
        text(1, None, "Hel"),
        text(1, Some("a1"), "I "),
        output(1, "c1", "one\n"),
        text(1, None, "lo"),
        output(1, "c1", "two\n"),
        text(1, Some("a1"), "look"),
    ] {
        audience.tell(&event);
    }
    let joined = audience.join();
    assert_eq!(joined.upto, 1);
    assert_eq!(words(&joined.pieces), ["Hello", "one\ntwo\n", "I look"]);
    // The answer is there, and the command still runs.
    audience.tell(&answer(2, None));
    assert_eq!(words(&audience.join().pieces), ["one\ntwo\n", "I look"]);
    audience.tell(&finished(3, "c1"));
    audience.tell(&answer(4, Some("a1")));
    let joined = audience.join();
    assert_eq!((joined.upto, joined.pieces.len()), (4, 0));
    // An interrupted turn leaves nothing over either.
    audience.tell(&text(4, None, "half"));
    audience.tell(&event(
        5,
        None,
        EventBody::TurnFinished { turn: 1, outcome: TurnOutcome::Interrupted, duration_ms: 1 },
    ));
    assert!(audience.join().pieces.is_empty());
}

#[test]
fn a_long_output_keeps_its_end() {
    let audience = Audience::default();
    for n in 0..60_000 {
        audience.tell(&output(1, "c", &format!("línea {n}\n")));
    }
    let kept = words(&audience.join().pieces).remove(0);
    assert!(kept.len() <= 128 * 1024 && kept.ends_with("línea 59999\n"), "{}", kept.len());
}

/// Events come from one thread and readers join from others. Between the file, which has all up to
/// `upto`, and what comes after, none is missing and none is there twice.
#[test]
fn nothing_is_missing_or_twice_whenever_somebody_joins() {
    let audience = std::sync::Arc::new(Audience::default());
    let last = 3_000;
    let readers: Vec<_> = (0..8)
        .map(|_| {
            let audience = std::sync::Arc::clone(&audience);
            std::thread::spawn(move || {
                let mut joined = audience.join();
                let mut next = joined.upto + 1;
                while next <= last {
                    let event = joined.events.blocking_recv().expect("it is not over");
                    assert_eq!(event.seq, next);
                    next += 1;
                }
            })
        })
        .collect();
    for seq in 1..=last {
        audience.tell(&note(seq));
    }
    readers.into_iter().for_each(|reader| reader.join().unwrap());
}

/// One that doesn't read is let go and can join again. The others get everything.
#[tokio::test]
async fn a_slow_reader_holds_up_nobody() {
    let audience = Audience::default();
    let (mut slow, mut quick) = (audience.join(), audience.join());
    let mut read = 0;
    for seq in 1..=10_000 {
        audience.tell(&note(seq));
        read += u64::from(quick.events.recv().await.unwrap().seq == seq);
    }
    assert_eq!((read, audience.readers()), (10_000, 1));
    let mut last = 0;
    while let Some(event) = slow.events.recv().await {
        last = event.seq;
    }
    assert!((1..10_000).contains(&last), "it knows where to go on: {last}");
    assert_eq!(audience.join().upto, 10_000);
    audience.end();
    assert!(quick.events.recv().await.is_none());
}
