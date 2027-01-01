//! Writing, reading and going on with sessions.

#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a panic is a failed test")]

mod common;

use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    time::Duration,
};

use blinkcode_protocol::{
    ErrorKind, EventBody, HookOutcome, Message, Part, Role, Todo, TodoStatus, ToolCall, ToolResult,
};
use blinkcode_store::{
    EventKind, ExportFormat, ExportOptions, ForkPoint, ListQuery, NewSession, RecordBody, SessionId,
    SessionWriter, Store, StoreError,
};
use common::*;

/// The conversation as one line for each message.
fn said(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .map(|m| {
            let parts = m.parts.iter().map(|p| match p {
                Part::Text { text } => text.chars().take(40).collect(),
                Part::ToolCall(call) => format!("call {}", call.id),
                Part::ToolResult(r) if r.is_error => format!("error {}", r.call_id),
                Part::ToolResult(r) => format!("result {}: {}", r.call_id, text_of(r)),
                other => format!("{other:?}"),
            });
            format!("{:?}: {}", m.role, parts.collect::<Vec<_>>().join(", "))
        })
        .collect()
}

/// CC-731, CX-197.
#[test]
fn a_session_is_a_header_and_one_event_a_line() {
    let place = Place::new();
    let session = place.store.create(new_in(&place.project)).unwrap();
    assert!(!place.store.data().join("sessions").join("index").exists());
    add(&session, started(&place.project));
    add(&session, user("two\nlines"));
    let live = session.append(None, EventBody::TextDelta { text: "x".into() }).unwrap();
    assert_eq!(live.event.seq, 2, "a live piece takes no number");

    let text = fs::read_to_string(file_of(&place, &session)).unwrap();
    let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert_eq!(lines[0]["blinkcode_session"], 1);
    assert_eq!(lines[0]["id"], session.id().as_str());
    assert_eq!(lines[1]["seq"], 1);
    assert_eq!(lines[2]["message"]["parts"][0]["text"], "two\nlines", "STATE-019");
}

/// CC-733, CX-197, STATE-172, STATE-186.
#[test]
fn resuming_goes_on_where_it_stopped() {
    let place = Place::new();
    let session = place.start();
    let id = session.id().clone();
    add(&session, EventBody::TurnStarted { turn: 1 });
    add(&session, user("hello"));
    add(&session, assistant("hi"));
    add(&session, spent("model-a", 5, Some(0.25)));
    add(&session, EventBody::ModelChanged { model: "model-b".into() });
    let helper = |name: &str| EventBody::AgentStarted {
        id: name.into(),
        name: name.into(),
        model: "model-c".into(),
        task: "help".into(),
        kind: Some("general".into()),
        folder: None,
    };
    add(&session, helper("helper"));
    let agent = session.append(Some("helper"), spent("model-c", 7, None)).unwrap();
    assert_eq!(agent.unsaved, None);
    let _ = session.append(Some("helper"), assistant("from the helper")).unwrap();
    drop(session);

    let session = place.store.resume(&id).unwrap();
    assert_eq!(session.last_seq(), 9);
    assert_eq!(add(&session, user("again")), 10);
    let reader = session.reader().unwrap();
    assert_eq!(reader.recovery(), &Default::default());
    let state = reader.replay(None).unwrap();
    assert_eq!(said(&state.messages), ["User: hello", "Assistant: hi", "User: again"]);
    assert_eq!((state.model.as_deref(), state.turn), (Some("model-b"), 1));
    assert_eq!(state.cwd.unwrap(), place.project);
    assert_eq!((state.spent["model-a"].usd, state.spent["model-a"].reported), (0.25, true));
    assert_eq!((state.spent["model-c"].usage.output, state.spent["model-c"].reported), (7, false));
    assert_eq!(said(&reader.replay(Some("helper")).unwrap().messages), ["Assistant: from the helper"]);
    let prompts: Vec<_> = reader.prompts().unwrap().into_iter().map(|p| (p.seq, p.text)).collect();
    assert_eq!(prompts, [(3, "hello".into()), (10, "again".into())]);
    assert_eq!(state.agents, 1, "STATE-190: the next agent gets a name of its own");
}

/// STATE-151, STATE-157: a finished call keeps its result, a cut off one says so.
#[test]
fn every_call_has_a_result_after_a_crash() {
    let place = Place::new();
    let session = place.start();
    let made = [call("a", "ls"), call("b", "make"), call("c", "rm x")];
    add(&session, user("go"));
    add(&session, calls(&made));
    add(&session, tool_started(&made[0]));
    add(&session, tool_finished("a", "files"));
    add(&session, tool_started(&made[1]));
    let state = session.reader().unwrap().replay(None).unwrap();
    assert_eq!(said(&state.messages)[2..], ["Tool: result a: files, error b, error c"]);
    let Part::ToolResult(cut) = &state.messages[2].parts[1] else { panic!() };
    assert!(text_of(cut).contains("may have partly run"));
    let Part::ToolResult(never) = &state.messages[2].parts[2] else { panic!() };
    assert!(text_of(never).contains("Not run"));
    assert_eq!(state.interrupted, [made[1].clone()]);

    // Whole turns are left as they are, and a result without a call is not sent.
    add(
        &session,
        results(vec![ToolResult::ok("a", "1"), ToolResult::ok("b", "2"), ToolResult::ok("c", "3")]),
    );
    add(&session, results(vec![ToolResult::ok("nobody", "?")]));
    let state = session.reader().unwrap().replay(None).unwrap();
    assert_eq!(said(&state.messages)[2..], ["Tool: result a: 1, result b: 2, result c: 3"]);
    assert!(state.interrupted.is_empty());
}

/// A plan or a question that waited for the person when the program stopped ran nothing, so there is nothing to look
/// after.
#[test]
fn what_waited_for_the_person_ran_nothing() {
    for name in ["ExitPlanMode", "AskUserQuestion"] {
        let place = Place::new();
        let session = place.start();
        let asked = ToolCall { name: name.into(), ..call("a", "") };
        add(&session, user("go"));
        add(&session, calls(std::slice::from_ref(&asked)));
        add(&session, tool_started(&asked));
        let state = session.reader().unwrap().replay(None).unwrap();
        let Part::ToolResult(told) = &state.messages[2].parts[0] else { panic!() };
        let told = text_of(told);
        assert!(told.contains("before the person answered") && told.contains("Nothing was run"), "{told}");
        assert!(!told.contains("partly") && state.interrupted.is_empty(), "{told}");
    }
}

/// AGENT-267: which calls can be made again after the program stopped at a question. One that had
/// begun is none of them, unless all it does is ask.
#[test]
fn what_waited_for_the_person_can_be_asked_again() {
    use blinkcode_protocol::ToolCall;
    let ask = |id: &str, call: &ToolCall| EventBody::PermissionRequested {
        request_id: id.into(),
        call: call.clone(),
        access: blinkcode_protocol::Access::None,
        reason: "why".into(),
        suggested_rule: None,
        destructive: false,
        by_mode: false,
    };
    let place = Place::new();
    let session = place.start();
    let made = [call("a", "ls"), call("b", "make"), call("c", "rm x"), call("d", "ls y")];
    add(&session, EventBody::TurnStarted { turn: 1 });
    add(&session, user("go"));
    add(&session, calls(&made));
    let waiting = || session.reader().unwrap().replay(None).unwrap().waiting;
    assert_eq!(waiting(), None, "nothing was asked");
    add(&session, tool_started(&made[0]));
    add(&session, tool_finished("a", "files"));
    add(&session, tool_started(&made[1]));
    add(&session, ask("1", &made[2]));
    let open = waiting().unwrap();
    assert_eq!((&open.calls[..], &open.asked[..]), (&made[2..], &["c".to_owned()][..]));
    let ids: Vec<&str> = open.results.iter().map(|result| result.call_id.as_str()).collect();
    assert_eq!(
        (ids, open.results[1].is_error),
        (vec!["a", "b"], true),
        "nobody knows how far the second came"
    );
    add(
        &session,
        EventBody::PermissionResolved { request_id: "1".into(), allowed: true, by: "person".into() },
    );
    assert_eq!(waiting(), None, "it was answered, and may have begun");

    let session = place.start();
    let question = ToolCall { name: "AskUserQuestion".into(), ..call("q", "") };
    add(&session, user("go"));
    // Some models count their calls from the start in every answer.
    let earlier = call("q", "ls");
    add(&session, calls(std::slice::from_ref(&earlier)));
    add(&session, tool_started(&earlier));
    add(&session, tool_finished("q", "files"));
    add(&session, results(vec![ToolResult::ok("q", "files")]));
    add(&session, calls(std::slice::from_ref(&question)));
    add(&session, tool_started(&question));
    add(&session, EventBody::QuestionAsked { request_id: "1".into(), questions: vec![] });
    let waiting = || session.reader().unwrap().replay(None).unwrap().waiting;
    assert_eq!(waiting().unwrap().calls, [question]);
    let outcome = blinkcode_protocol::TurnOutcome::Interrupted;
    add(&session, EventBody::TurnFinished { turn: 1, outcome, duration_ms: 1 });
    assert_eq!(waiting(), None, "the person stopped it");
}

/// Some models count the ids of their calls from the start in every answer. A call that was cut off never gets the
/// result of an earlier one with its id.
#[test]
fn a_cut_call_never_gets_the_result_of_an_earlier_one() {
    let place = Place::new();
    let session = place.start();
    let first = call("call_0", "ls");
    add(&session, user("go"));
    add(&session, calls(std::slice::from_ref(&first)));
    add(&session, tool_started(&first));
    add(&session, tool_finished("call_0", "the old files"));
    add(&session, results(vec![ToolResult::ok("call_0", "the old files")]));
    let second = call("call_0", "make");
    add(&session, calls(std::slice::from_ref(&second)));
    let last = || {
        let state = session.reader().unwrap().replay(None).unwrap();
        let Some(Part::ToolResult(result)) = state.messages.last().and_then(|message| message.parts.first())
        else {
            panic!()
        };
        (text_of(result).to_owned(), state.interrupted)
    };
    let (told, cut) = last();
    assert!(told.contains("Not run") && cut.is_empty(), "{told}");
    add(&session, tool_started(&second));
    let (told, cut) = last();
    assert!(told.contains("may have partly run") && cut == [second], "{told}");
    add(&session, tool_finished("call_0", "built"));
    assert_eq!(last().0, "built");
}

/// Which background commands nobody has said the end of. Those of an agent are its own.
#[test]
fn background_commands_without_an_end_are_known() {
    let place = Place::new();
    let session = place.start();
    let begin = |id: &str| EventBody::BackgroundStarted { id: id.into(), title: "serve".into(), late: false };
    for id in ["shell_1", "shell_2", "shell_3"] {
        add(&session, begin(id));
    }
    let _ = session.append(Some("a1"), begin("shell_4")).unwrap();
    add(&session, EventBody::BackgroundFinished { id: "shell_1".into(), note: "over".into() });
    add(&session, EventBody::BackgroundLeft { id: "shell_3".into() });
    let left = session.reader().unwrap().replay(None).unwrap().commands;
    let left: Vec<_> = left.iter().map(|command| (command.id.as_str(), command.goes_on)).collect();
    assert_eq!(left, [("shell_2", false), ("shell_3", true)]);
}

/// STATE-173: a question that was open is still open.
#[test]
fn an_open_permission_question_survives() {
    let place = Place::new();
    let session = place.start();
    let ask = |id: &str| EventBody::PermissionRequested {
        request_id: id.into(),
        call: call("a", "rm -rf build"),
        access: blinkcode_protocol::Access::None,
        reason: "it deletes".into(),
        suggested_rule: None,
        destructive: true,
        by_mode: false,
    };
    add(&session, ask("p1"));
    add(&session, ask("p2"));
    add(
        &session,
        EventBody::PermissionResolved { request_id: "p1".into(), allowed: true, by: "person".into() },
    );
    let state = session.reader().unwrap().replay(None).unwrap();
    assert_eq!(state.open_permissions, [ask("p2")]);
}

/// The list and the plan hold on after a summary, and go back with the conversation.
#[test]
fn the_list_and_the_plan_outlive_a_summary() {
    let place = Place::new();
    let session = place.start();
    let list = |text: &str| vec![Todo { text: text.into(), status: TodoStatus::Pending }];
    let propose = |id: &str, plan: &str, approved| {
        add(&session, EventBody::PlanProposed { request_id: id.into(), plan: plan.into() });
        add(&session, EventBody::PlanAnswered { request_id: id.into(), approved, plan: None, by: None });
    };
    add(&session, user("first"));
    add(&session, EventBody::TodosChanged { todos: list("one") });
    propose("1", "1. Test.", true);
    propose("2", "1. Delete all.", false);
    let second = add(&session, user("second"));
    add(&session, EventBody::TodosChanged { todos: list("two") });
    propose("3", "1. Test more.", true);
    let (summary, start) = ("Done.".to_owned(), None);
    add(
        &session,
        EventBody::Compacted {
            before_tokens: 9,
            after_tokens: 1,
            summary,
            start,
            kept_from: None,
            cleared_before: None,
        },
    );
    let now = || {
        let state = session.reader().unwrap().replay(None).unwrap();
        (state.todos[0].text.clone(), state.plan.unwrap())
    };
    assert_eq!(now(), ("two".into(), "1. Test more.".into()));
    add(&session, EventBody::Rewound { to_event: second, files: vec![], conversation: true, count: None });
    assert_eq!(now(), ("one".into(), "1. Test.".into()));
    // What the person changed in it before the yes is the plan.
    add(&session, EventBody::PlanProposed { request_id: "4".into(), plan: "1. Guess.".into() });
    let plan = Some("1. Measure.".to_owned());
    add(&session, EventBody::PlanAnswered { request_id: "4".into(), approved: true, plan, by: None });
    assert_eq!(now().1, "1. Measure.");
}

/// STATE-175, CC-738: only what follows the summary goes to the model; the file keeps all.
#[test]
fn compaction_starts_the_conversation_anew() {
    let place = Place::new();
    let session = place.start();
    let first = add(&session, user("old"));
    add(&session, assistant("old answer"));
    let summary = noise(20_000, 1);
    let compacted = add(
        &session,
        EventBody::Compacted {
            before_tokens: 9,
            after_tokens: 1,
            summary: summary.clone(),
            start: None,
            kept_from: None,
            cleared_before: None,
        },
    );
    add(&session, user("new"));
    let reader = session.reader().unwrap();
    let state = reader.replay(None).unwrap();
    assert_eq!(said(&state.messages), ["User: new"]);
    assert_eq!(state.summary.as_deref(), Some(summary.as_str()));
    assert_eq!(said(&reader.replay_before(compacted, None).unwrap().messages).len(), 2);
    assert!(reader.replay_before(first, None).unwrap().messages.is_empty());

    // Back to before the compaction, and the whole conversation is there again.
    add(&session, EventBody::Rewound { to_event: compacted, files: vec![], conversation: true, count: None });
    let state = session.reader().unwrap().replay(None).unwrap();
    assert_eq!(said(&state.messages), ["User: old", "Assistant: old answer"]);
    assert_eq!(state.summary, None);
}

/// What the engine kept, cleared and put in front is the same after a restart.
#[test]
fn a_compaction_is_replayed_as_it_was_done() {
    let place = Place::new();
    let session = place.start();
    let long = "x".repeat(5_000);
    let work = |id: &str| {
        add(&session, calls(&[call(id, "ls")]));
        add(&session, results(vec![ToolResult::ok(id, long.clone())]));
    };
    let compact = |start: Option<&str>, kept_from, cleared_before| {
        let summary = start.map_or("", |_| "for the person").to_owned();
        let start = start.map(str::to_owned);
        add(
            &session,
            EventBody::Compacted {
                before_tokens: 9,
                after_tokens: 1,
                summary,
                start,
                kept_from,
                cleared_before,
            },
        )
    };
    let now = || {
        let state = session.reader().unwrap().replay(None).unwrap();
        let sizes: Vec<String> = said(&state.messages)
            .iter()
            .map(|line| {
                if line.contains("Cleared to make room") {
                    "cleared".into()
                } else if line.len() > 999 {
                    "long".into()
                } else {
                    line.clone()
                }
            })
            .collect();
        (state.summary, sizes)
    };
    add(&session, user("one"));
    work("a");
    let two = add(&session, user("two"));
    work("b");
    compact(None, None, Some(two));
    assert_eq!(
        now(),
        (
            None,
            ["User: one", "Assistant: call a", "cleared", "User: two", "Assistant: call b", "long"]
                .map(String::from)
                .into()
        )
    );
    let first = compact(Some("start 1"), Some(two), None);
    assert_eq!(
        now(),
        (Some("start 1".into()), ["User: two", "Assistant: call b", "long"].map(String::from).into())
    );
    let three = add(&session, user("three"));
    work("c");
    compact(None, None, Some(three));
    let after = ["User: two", "Assistant: call b", "cleared", "User: three", "Assistant: call c", "long"]
        .map(String::from);
    assert_eq!(now(), (Some("start 1".into()), after.into()));
    // A result that was cleared once is still cleared when a later compaction keeps it.
    let last = compact(Some("start 2"), Some(two), None);
    let after = ["User: two", "Assistant: call b", "cleared", "User: three", "Assistant: call c", "long"]
        .map(String::from);
    assert_eq!(now(), (Some("start 2".into()), after.into()));
    compact(Some("start 3"), None, None);
    assert_eq!(now(), (Some("start 3".into()), vec![]));
    add(&session, EventBody::Rewound { to_event: last, files: vec![], conversation: true, count: None });
    assert_eq!(now().0.as_deref(), Some("start 1"));
    add(&session, EventBody::Rewound { to_event: first, files: vec![], conversation: true, count: None });
    assert_eq!((now().0, now().1.len()), (None, 6));
}

/// A cleared result names the file with what the command said, and does so after a restart too.
#[test]
fn what_a_command_said_is_found_again() {
    let place = Place::new();
    let session = place.start();
    let said_before = "table moved\n".repeat(400);
    add(&session, user("move it"));
    add(&session, calls(&[call("a", "migrate")]));
    add(&session, results(vec![ToolResult::ok("a", said_before.clone())]));
    let kept = session.keep_text(&said_before).unwrap();
    assert_eq!(session.keep_text(&said_before).unwrap(), kept, "once");
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), said_before);
    let next = add(&session, user("next"));
    let cleared = EventBody::Compacted {
        before_tokens: 9,
        after_tokens: 1,
        summary: String::new(),
        start: None,
        kept_from: None,
        cleared_before: Some(next),
    };
    add(&session, cleared);
    let now = || said(&session.reader().unwrap().replay(None).unwrap().messages)[2].clone();
    let line = format!("[Cleared to make room. All of it is in {}.]", kept.display());
    assert!(now().contains(&line), "{}", now());
    std::fs::remove_file(&kept).unwrap();
    assert!(now().contains("not kept"), "a file that is gone is not named: {}", now());
}

/// AGENT-259: the to-do list is the one of that moment.
#[test]
fn the_list_goes_back_with_the_conversation() {
    use blinkcode_protocol::{Todo, TodoStatus};
    let place = Place::new();
    let session = place.start();
    let list = |status| vec![Todo { text: "test it".into(), status }];
    add(&session, user("one"));
    add(&session, EventBody::TodosChanged { todos: list(TodoStatus::Pending) });
    let two = add(&session, user("two"));
    add(&session, EventBody::TodosChanged { todos: list(TodoStatus::Done) });
    let now = || session.reader().unwrap().replay(None).unwrap().todos;
    assert_eq!(now(), list(TodoStatus::Done));
    let undo =
        add(&session, EventBody::Rewound { to_event: two, files: vec![], conversation: true, count: None });
    assert_eq!(now(), list(TodoStatus::Pending));
    add(&session, EventBody::Rewound { to_event: undo, files: vec![], conversation: true, count: None });
    assert_eq!(now(), list(TodoStatus::Done));
}

/// STATE-003, STATE-055, STATE-056, STATE-058, OC-052: undo, redo, and undo again.
#[test]
fn the_conversation_goes_back_and_forward() {
    let place = Place::new();
    let session = place.start();
    let one = add(&session, user("one"));
    add(&session, assistant("1"));
    let two = add(&session, user("two"));
    add(&session, assistant("2"));
    let now = || said(&session.reader().unwrap().replay(None).unwrap().messages);
    let back = |to_event, conversation| {
        add(&session, EventBody::Rewound { to_event, files: vec![], conversation, count: None })
    };
    let all = now();

    let undo = back(two, true);
    assert_eq!(now(), ["User: one", "Assistant: 1"]);
    assert_eq!(session.reader().unwrap().prompts().unwrap().len(), 1);
    back(undo, true);
    assert_eq!(now(), all, "redo");
    back(one, true);
    assert!(now().is_empty());
    let three = add(&session, user("three"));
    assert_eq!(now(), ["User: three"]);
    let undo_three = back(three, true);
    back(undo_three, true);
    assert_eq!(now(), ["User: three"], "redo comes back to the branch it left");
    back(one, false);
    assert_eq!(now(), ["User: three"], "files only");
    let state = session.reader().unwrap().replay(None).unwrap();
    assert_eq!(state.model.as_deref(), Some("model-a"));
}

/// CC-735, CX-023, STATE-039, STATE-040: a fork is on its own.
#[test]
fn a_fork_has_the_history_and_leaves_the_original_alone() {
    let place = Place::new();
    let parent = place.start();
    let big = noise(50_000, 2);
    add(&parent, user(&big));
    let second = add(&parent, user("second"));
    add(&parent, assistant("answer"));
    let before = fs::read(file_of(&place, &parent)).unwrap();

    // While the parent is open and being written.
    let child = place.store.fork(parent.id(), ForkPoint::Before(second), new_in(&place.project)).unwrap();
    assert_ne!(child.id(), parent.id());
    assert_eq!(child.last_seq(), 2);
    add(&child, user("another way"));
    let all = place.store.fork(parent.id(), ForkPoint::End, new_in(&place.project)).unwrap();
    assert_eq!(fs::read(file_of(&place, &parent)).unwrap(), before);
    place
        .store
        .erase(&{
            let id = parent.id().clone();
            drop(parent);
            id
        })
        .unwrap();

    let reader = child.reader().unwrap();
    let messages = reader.replay(None).unwrap().messages;
    assert_eq!(messages[0].plain_text(), big, "STATE-176: long texts are the fork's own");
    assert_eq!(messages[1].plain_text(), "another way");
    assert_eq!(all.reader().unwrap().replay(None).unwrap().messages.len(), 3);
    // MODEL-270: what the parent spent is counted there, and only there.
    let _ = child.append(None, spent("m", 1, Some(0.5))).unwrap();
    let grandchild = place.store.fork(child.id(), ForkPoint::End, new_in(&place.project)).unwrap();
    let _ = grandchild.append(None, spent("m", 1, Some(0.25))).unwrap();
    let usd = |session: &blinkcode_store::SessionWriter| {
        session.reader().unwrap().replay(None).unwrap().spent["m"].usd
    };
    assert_eq!((usd(&child), usd(&grandchild)), (0.5, 0.25));
    let missing = place.store.fork(child.id(), ForkPoint::Before(99), new_in(&place.project));
    assert!(matches!(missing, Err(StoreError::NoSuchEvent { event: 99, .. })));
}

/// CX-203, STATE-007, STATE-156, STATE-160, MODEL-322: one writer, any number of readers.
#[test]
fn a_second_program_can_read_and_fork_but_not_write() {
    let place = Place::new();
    let session = place.start();
    let other = blinkcode_store::Store::open(place.store.data()).unwrap();
    assert!(matches!(other.resume(session.id()), Err(StoreError::InUse { .. })));
    let mut reader = other.read(session.id()).unwrap();
    assert_eq!(reader.len(), 1);
    add(&session, user("more"));
    add(&session, user(&noise(30_000, 3)));
    assert_eq!(reader.refresh().unwrap(), 2);
    assert_eq!(reader.refresh().unwrap(), 0);
    let record = &reader.records(2..3).unwrap()[0];
    assert_eq!(record.long.len(), 1);
    assert!(reader.whole(record).unwrap().long.is_empty());
    let id = session.id().clone();
    let clone = session.clone();
    drop(session);
    assert!(other.resume(&id).is_err(), "a clone still holds it");
    drop(clone);
    other.resume(&id).unwrap();
}

/// STATE-007, STATE-013: where locks don't work, a second writer is noticed at once.
#[test]
fn a_writer_stops_when_somebody_else_wrote() {
    let place = Place::new();
    let session = place.start();
    let path = file_of(&place, &session);
    let line = b"{\"seq\":2,\"at\":1,\"type\":\"notice\",\"text\":\"from elsewhere\"}\n";
    OpenOptions::new().append(true).open(&path).unwrap().write_all(line).unwrap();
    assert!(matches!(session.append(None, user("mine")), Err(StoreError::WrittenByOther)));
    assert!(matches!(session.append(None, user("mine")), Err(StoreError::WrittenByOther)));
    let id = session.id().clone();
    drop(session);
    assert_eq!(place.store.read(&id).unwrap().len(), 2);
}

/// STATE-001, STATE-018, STATE-048, STATE-191: cut the file anywhere, and what was whole is
/// still there and can be added to.
#[test]
fn a_file_cut_at_any_byte_opens_and_goes_on() {
    let place = Place::new();
    let session = place.start();
    add(&session, user("größe 日本 👩‍💻"));
    add(&session, assistant("ok"));
    let id = session.id().clone();
    let path = file_of(&place, &session);
    drop(session);
    let whole = fs::read(&path).unwrap();
    let header = memchr::memchr(b'\n', &whole).unwrap() + 1;
    for cut in header..whole.len() {
        fs::write(&path, &whole[..cut]).unwrap();
        // Half the time with the offset file of before, which now says too much.
        if cut % 2 == 0 {
            let _ = fs::remove_file(path.with_extension("idx"));
        }
        let complete = whole[header..cut].iter().filter(|&&b| b == b'\n').count();
        // A line that only lacks its line break is complete.
        let complete = complete + usize::from(whole[cut] == b'\n' && whole[cut - 1] != b'\n');
        let reader = place.store.read(&id).unwrap();
        assert_eq!(reader.len(), complete, "cut at {cut}");
        assert!(reader.recovery().missing.is_empty());
        assert!(reader.recovery().broken.iter().all(|line| line.half_written));

        let session = place.store.resume(&id).unwrap();
        assert_eq!(add(&session, user("next")), complete as u64 + 1);
        drop(session);
        let reader = place.store.read(&id).unwrap();
        assert_eq!(reader.len(), complete + 1, "cut at {cut}");
        assert!(reader.recovery().missing.is_empty(), "cut at {cut}");
        assert!(reader.recovery().broken.iter().all(|line| line.half_written), "cut at {cut}");
        assert_eq!(reader.replay(None).unwrap().messages.last().unwrap().plain_text(), "next");
    }
}

/// STATE-020, STATE-021, STATE-028, STATE-049, STATE-180, STATE-181, STATE-182.
#[test]
fn damage_costs_only_what_is_damaged() {
    let place = Place::new();
    let session = place.start();
    for i in 2..=9 {
        add(&session, user(&format!("message {i}")));
    }
    let id = session.id().clone();
    let path = file_of(&place, &session);
    drop(session);
    let text = fs::read_to_string(&path).unwrap();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    lines[3] = "{bad".into();
    lines[4] = r#"{"seq":4,"at":1,"type":"future_event","note":{"x":[1]}}"#.into();
    lines[6] = r#"{"seq":6,"seq":60,"at":1,"type":"notice","text":"two numbers"}"#.into();
    lines[8] = r#"{"seq":18446744073709551616,"at":1,"type":"notice","text":"too large"}"#.into();
    // With a byte order mark and the line ends of Windows.
    fs::write(&path, format!("\u{feff}{}\r\n", lines.join("\r\n"))).unwrap();

    for with_offsets in [false, true] {
        let reader = place.store.read(&id).unwrap();
        assert_eq!(reader.len(), 6);
        let broken = &reader.recovery().broken;
        assert_eq!(broken.len(), 3);
        assert!(broken.iter().all(|line| !line.half_written), "{broken:?}");
        assert_eq!(reader.recovery().missing, [3..4, 6..7, 8..9], "with offsets: {with_offsets}");
        let RecordBody::Unknown(future) = &reader.records(2..3).unwrap()[0].body else { panic!() };
        assert_eq!(future["note"]["x"][0], 1);
        assert_eq!(reader.replay(None).unwrap().messages.len(), 4);
        // Opening it for writing makes the offset file again.
        drop(place.store.resume(&id).unwrap());
    }
}

/// STATE-180: a field called `message` is a text in some events, and only in one a message.
#[test]
fn an_error_in_a_session_is_not_damage() {
    let place = Place::new();
    let session = place.start();
    let hook = EventBody::HookFinished {
        event: "Stop".into(),
        name: "check".into(),
        outcome: HookOutcome::Blocked,
        exit_code: Some(2),
        message: Some("Not done yet".into()),
        duration_ms: 1,
    };
    let error = EventBody::Error { kind: ErrorKind::SignIn, message: "No \"key\".".into(), url: None };
    let all = [hook, error, user("go on")];
    for body in &all {
        add(&session, body.clone());
    }
    let id = session.id().clone();
    drop(session);
    for _ in ["from the lines", "from the offsets"] {
        let reader = place.store.read(&id).unwrap();
        assert_eq!((&reader.recovery().broken, reader.recovery().missing.len()), (&Vec::new(), 0));
        let last = reader.records(reader.len() - 3..reader.len()).unwrap();
        assert!(last.iter().map(|record| record.known().unwrap()).eq(&all));
        assert_eq!(reader.kind(reader.len() - 2), Some(EventKind::Other));
        assert_eq!(reader.prompts().unwrap().len(), 1);
        drop(place.store.resume(&id).unwrap());
    }
}

/// STATE-037, STATE-130, STATE-133: a newer format is read when that is safe, never written.
#[test]
fn a_newer_session_is_not_misread() {
    let place = Place::new();
    let session = place.start();
    let id = session.id().clone();
    let path = file_of(&place, &session);
    drop(session);
    let text = fs::read_to_string(&path).unwrap();
    let newer = text.replacen("\"blinkcode_session\":1", "\"blinkcode_session\":2", 1);
    fs::write(&path, &newer).unwrap();
    assert_eq!(place.store.read(&id).unwrap().len(), 1);
    assert!(matches!(place.store.resume(&id), Err(StoreError::NewerFormat { readable: true, .. })));
    fs::write(&path, newer.replacen("\"read_by\":1", "\"read_by\":2", 1)).unwrap();
    let refused = place.store.read(&id).unwrap_err();
    assert!(refused.to_string().contains("Update Blink Code to read it."), "{refused}");
    assert!(fs::read_to_string(&path).unwrap().contains("\"read_by\":2"), "left as it was");
}

/// STATE-022, STATE-023, STATE-106, STATE-107, STATE-167.
#[test]
fn long_texts_live_beside_the_session() {
    let place = Place::new();
    let session = place.start();
    let long = format!("start {}é日 end", noise(10 << 20, 4));
    add(&session, tool_finished("a", &long));
    add(&session, results(vec![ToolResult::ok("a", long.clone())]));
    let picture = Part::Image { media_type: "image/png".into(), data: noise(40_000, 5) };
    add(
        &session,
        EventBody::MessageAdded { message: Message { role: Role::User, parts: vec![picture.clone()] } },
    );
    let path = file_of(&place, &session);
    assert!(fs::metadata(&path).unwrap().len() < 8_000, "the lines stay short");
    assert!(
        fs::metadata(path.with_extension("big")).unwrap().len() < long.len() as u64,
        "kept once, compressed"
    );

    let reader = session.reader().unwrap();
    let records = reader.records(1..4).unwrap();
    assert_eq!(records[0].long[0].at, "/result/content/0/text");
    let Some(EventBody::ToolFinished { result, .. }) = records[0].known() else { panic!() };
    assert!(long.starts_with(text_of(result)) && text_of(result).len() > 900);
    let whole = reader.whole(&records[0]).unwrap();
    let Some(EventBody::ToolFinished { result, .. }) = whole.known() else { panic!() };
    assert_eq!(text_of(result), long);
    let whole = reader.whole(&records[2]).unwrap();
    let Some(EventBody::MessageAdded { message }) = whole.known() else { panic!() };
    assert_eq!(message.parts, [picture]);

    let text = &records[0].long[0];
    assert_eq!(reader.long_text(text, 0..5).unwrap(), "start");
    let end = text.bytes;
    assert_eq!(reader.long_text(text, end - 9..end + 5).unwrap(), "é日 end");
    assert_eq!(reader.long_text(text, end - 8..end - 5).unwrap(), "", "inside é and 日");
    assert_eq!(reader.long_text(text, end + 5..end + 9).unwrap(), "");
}

#[test]
fn a_session_without_its_long_texts_says_what_is_missing() {
    let place = Place::new();
    let session = place.start();
    add(&session, user(&noise(20_000, 6)));
    add(&session, assistant("fine"));
    let id = session.id().clone();
    let path = file_of(&place, &session);
    drop(session);
    fs::remove_file(path.with_extension("big")).unwrap();
    let reader = place.store.read(&id).unwrap();
    let state = reader.replay(None).unwrap();
    assert_eq!((state.messages.len(), state.shortened), (2, 1));
    assert!(noise(20_000, 6).starts_with(&state.messages[0].plain_text()));
    let error = reader.whole(&reader.records(1..2).unwrap()[0]).unwrap_err();
    assert!(error.to_string().contains("missing"), "{error}");
}

/// STATE-044, STATE-183.
#[test]
fn values_json_cannot_hold_do_not_break_the_line() {
    let place = Place::new();
    let session = place.start();
    for usd in [f64::NAN, f64::INFINITY, -1.0] {
        add(&session, spent("m", 1, Some(usd)));
    }
    let reader = session.reader().unwrap();
    assert!(reader.records(0..9).unwrap().iter().all(|r| r.known().is_some()));
    let state = reader.replay(None).unwrap();
    assert_eq!((state.spent["m"].usd, state.spent["m"].usage.output), (0.0, 3));
}

/// STATE-081, STATE-090, AGENT-103: the folder of the project goes away while it is open.
#[test]
fn a_session_outlives_its_project_folder() {
    let place = Place::new();
    let session = place.start();
    let project = place.store.project(&place.project).unwrap();
    fs::remove_dir(&place.project).unwrap();
    add(&session, user("still saved"));
    let id = session.id().clone();
    drop(session);
    let session = place.store.resume(&id).unwrap();
    assert_eq!(session.reader().unwrap().len(), 2);
    assert_eq!(place.store.project_path(&project.id), Some(project.path), "to say where it was");
    assert!(place.store.create(new_in(&place.project)).is_err());
}

/// AGENT-427: a picture is stored once, however often it comes, also after a resume.
#[test]
fn a_picture_is_stored_once() {
    let place = Place::new();
    let session = place.start();
    let picture = || Part::Image { media_type: "image/png".into(), data: noise(1 << 20, 12) };
    let message =
        || EventBody::MessageAdded { message: Message { role: Role::User, parts: vec![picture()] } };
    add(&session, message());
    let size = |session: &blinkcode_store::SessionWriter| {
        fs::metadata(file_of(&place, session).with_extension("big")).unwrap().len()
    };
    let once = size(&session);
    add(&session, message());
    let id = session.id().clone();
    drop(session);
    let session = place.store.resume(&id).unwrap();
    add(&session, message());
    let fork = place.store.fork(&id, ForkPoint::End, new_in(&place.project)).unwrap();
    let _ = fork.append(None, message()).unwrap();
    assert_eq!((size(&session), size(&fork)), (once, once));
    let messages = fork.reader().unwrap().replay(None).unwrap().messages;
    assert!(messages.len() == 4 && messages.iter().all(|m| m.parts == [picture()]));
}

/// STATE-006: what streams by is not written, and neither is anything while nothing happens.
#[test]
fn live_pieces_cost_no_disk() {
    let place = Place::new();
    let session = place.start();
    session.sync().unwrap();
    let path = file_of(&place, &session);
    let before = (fs::read(&path).unwrap(), fs::metadata(&path).unwrap().modified().unwrap());
    for i in 0..100_000 {
        let text = format!("piece {i}");
        assert_eq!(session.append(None, EventBody::TextDelta { text }).unwrap().event.seq, 1);
    }
    assert_eq!((fs::read(&path).unwrap(), fs::metadata(&path).unwrap().modified().unwrap()), before);
}

/// STATE-047, STATE-191: a reader beside a busy writer sees whole events, in order.
#[test]
fn reading_while_somebody_writes_sees_only_whole_events() {
    let place = Place::new();
    let session = place.start();
    let mut reader = place.store.read(session.id()).unwrap();
    let count = 3000;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for i in 0..count {
                add(
                    &session,
                    if i % 100 == 0 { user(&noise(20_000, i)) } else { user(&format!("message {i}")) },
                );
            }
        });
        let mut seen = reader.len();
        while seen < count as usize + 1 {
            reader.refresh().unwrap();
            for record in reader.records(seen..reader.len()).unwrap() {
                seen += 1;
                assert_eq!(record.seq, seen as u64);
                assert!(reader.whole(&record).unwrap().known().is_some());
            }
        }
    });
    assert!(reader.recovery().broken.is_empty() && reader.recovery().missing.is_empty());
}

/// CC-058, CC-749, STATE-046.
#[test]
fn a_chosen_id_is_used_once() {
    let place = Place::new();
    let id: SessionId = "3F2504E0-4F89-41D3-9A0C-0305E82C3301".parse().unwrap();
    let new = || NewSession { id: Some(id.clone()), ..new_in(&place.project) };
    let session = place.store.create(new()).unwrap();
    add(&session, user("x"));
    assert!(matches!(place.store.create(new()), Err(StoreError::SessionExists(_))));
    drop(session);
    assert!(matches!(place.store.create(new()), Err(StoreError::SessionExists(_))));
}

/// CC-020, CC-748: the complete output of a tool is a plain file that goes with the session.
#[test]
fn tool_output_files_are_beside_the_session_and_go_with_it() {
    let place = Place::new();
    let session = place.start();
    let mut first = session.output_file("../../call 1").unwrap();
    first.write_all(b"all of it").unwrap();
    let second = session.output_file("../../call 1").unwrap();
    assert_ne!(first.path(), second.path());
    let outputs = file_of(&place, &session).with_extension("out");
    assert_eq!(first.path().parent(), Some(outputs.as_path()));
    let mut text = String::new();
    fs::File::open(first.path()).unwrap().read_to_string(&mut text).unwrap();
    assert_eq!(text, "all of it");
    let id = session.id().clone();
    drop((first, second));
    assert!(matches!(place.store.erase(&id), Err(StoreError::InUse { .. })));
    drop(session);
    place.store.erase(&id).unwrap();
    assert!(!outputs.exists());
    assert!(matches!(place.store.read(&id), Err(StoreError::NoSuchSession(_))));
}

/// CC-734, STATE-030, STATE-031, STATE-032, STATE-204: names, also while it is open elsewhere.
#[test]
fn names_and_deleting_do_not_touch_the_session_file() {
    let place = Place::new();
    let session = place.start();
    let neighbour = place.start();
    let before = fs::read(file_of(&place, &session)).unwrap();
    let id = session.id().clone();
    place.store.rename(&id, " fix the\nbug ").unwrap();
    place.store.set_tags(&id, &["a".into(), "a".into(), " ".into()]).unwrap();
    place.store.delete(&id).unwrap();
    assert_eq!(fs::read(file_of(&place, &session)).unwrap(), before);
    drop(session);
    assert!(matches!(place.store.resume(&id), Err(StoreError::Deleted(_))));
    place.store.undelete(&id).unwrap();
    assert_eq!(place.store.resume(&id).unwrap().last_seq(), 1);
    add(&neighbour, user("still here"));
}

/// STATE-024, STATE-025, STATE-194: nothing but a file is a session.
#[cfg(unix)]
#[test]
fn a_pipe_or_folder_in_place_of_a_session_is_no_session() {
    let place = Place::new();
    let session = place.start();
    let path = file_of(&place, &session);
    drop(session);
    let pipe = path.with_file_name("pipe.jsonl");
    std::process::Command::new("mkfifo").arg(&pipe).status().unwrap();
    fs::create_dir(path.with_file_name("folder.jsonl")).unwrap();
    for id in ["pipe", "folder"] {
        assert!(matches!(place.store.read(&id.parse().unwrap()), Err(StoreError::NoSuchSession(_))));
    }
    fs::write(path.with_file_name("other.jsonl"), "{\"a\":1}\n").unwrap();
    assert!(matches!(place.store.read(&"other".parse().unwrap()), Err(StoreError::NotASession(_))));
}

#[test]
fn an_offset_file_that_lies_is_not_believed() {
    let place = Place::new();
    let session = place.start();
    for i in 0..100 {
        add(&session, user(&format!("message {i}")));
    }
    let id = session.id().clone();
    let path = file_of(&place, &session);
    drop(session);
    let offsets = path.with_extension("idx");
    let good = fs::read(&offsets).unwrap();
    assert_eq!(good.len(), 24 + 24 * 101, "every line is in it");
    let mut lies = vec![Vec::new(), b"nonsense".to_vec(), good[..good.len() - 30].to_vec()];
    for at in [0, 9, 24, 24 * 50 + 3, good.len() - 24, good.len() - 4] {
        let mut lie = good.clone();
        lie[at] ^= 0x55;
        lies.push(lie);
    }
    lies.push([good.clone(), good[24..].to_vec()].concat());
    for lie in lies {
        fs::write(&offsets, lie).unwrap();
        let reader = place.store.read(&id).unwrap();
        assert_eq!(reader.len(), 101);
        assert_eq!(reader.kind(1), Some(EventKind::Prompt));
        assert_eq!(reader.prompts().unwrap().len(), 100);
    }
}

/// F-0520: a session that nobody wanted goes at once, also when others still hold it, and nothing brings
/// it back.
#[test]
fn a_discarded_session_leaves_nothing_whoever_holds_it() {
    let place = Place::new();
    for index_is_there in [false, true] {
        if index_is_there {
            place.store.refresh_index().unwrap();
        }
        let session = place.store.create(new_in(&place.project)).unwrap();
        add(&session, started(&place.project));
        add(&session, user("the webhook"));
        session.keep_text("a long text").unwrap();
        session.sync().unwrap();
        let (id, file, outputs) = (session.id().clone(), session.path(), session.output_folder());
        assert!(file.exists() && outputs.exists());
        let held = session.clone();
        assert!(place.store.erase(&id).is_err(), "from outside it can't go while somebody holds it");

        session.discard().unwrap();
        assert!(!file.exists() && !outputs.exists());
        assert!(matches!(held.append(None, user("late")), Err(StoreError::Discarded)));
        assert!(matches!(held.keep_text("late"), Err(StoreError::Discarded)));
        assert!(held.output_file("late").is_err() && held.sync().is_err() && held.unsaved().is_none());
        session.discard().unwrap();
        drop((session, held));
        let left = fs::read_dir(file.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name());
        let left: Vec<_> = left.filter(|name| name.to_string_lossy().starts_with(id.as_str())).collect();
        assert_eq!(left, Vec::<std::ffi::OsString>::new());
        assert!(place.store.list(&ListQuery::default()).unwrap().sessions.is_empty());
    }
}

/// Somebody waits for the disk, or the list is just being brought up to date, when it goes.
#[test]
fn discarding_races_with_nobody() {
    let place = Place::new();
    place.store.refresh_index().unwrap();
    for round in 0..200 {
        let session = place.store.create(new_in(&place.project)).unwrap();
        add(&session, user("the webhook"));
        std::thread::scope(|scope| {
            scope.spawn(|| (0..20).for_each(|_| drop(session.append(None, user("more")))));
            scope.spawn(|| drop(session.sync()));
            scope.spawn(|| {
                std::thread::sleep(Duration::from_micros(round * 20));
                session.discard().unwrap();
            });
        });
        assert!(!session.path().exists());
    }
    assert!(place.store.list(&ListQuery::default()).unwrap().sessions.is_empty());
}

/// One point for a goal: where it was set. Its rounds, its state and its end are none.
#[test]
fn a_goal_is_one_point_to_go_back_to() {
    use blinkcode_protocol::{Goal, GoalEnd};
    let place = Place::new();
    let session = place.start();
    let goal = |text: &str, rounds: u32| Goal {
        text: text.into(),
        rounds,
        spent_usd: 0.0,
        budget_usd: 3.0,
        own_budget: text == "second",
        until: 1,
    };
    let at = |goal: Goal, begins: bool| add(&session, EventBody::Goal { goal, begins });
    at(goal("first", 0), true);
    at(goal("first", 0), false);
    at(goal("first", 1), false);
    add(
        &session,
        EventBody::GoalEnded {
            goal: goal("first", 1),
            end: GoalEnd::Stopped,
            reason: "x".into(),
            proved: false,
        },
    );
    add(&session, user("hello"));
    at(goal("second", 0), true);

    let reader = session.reader().unwrap();
    let points: Vec<String> = reader.prompts().unwrap().into_iter().map(|point| point.text).collect();
    assert_eq!(points, ["/goal first", "hello", "/goal max $3 second"]);
    assert_eq!(reader.replay(None).unwrap().goal, Some(goal("second", 0)), "the state has it as before");
}

/// The last swarm comes back with its long texts and what it has cost, applying its result is a
/// point to go back to, and a fork doesn't take the copies of the first session as its own.
#[test]
fn a_session_remembers_its_swarm_and_a_fork_has_none() {
    use blinkcode_protocol::{Cost, SwarmPlan, SwarmStep, SwarmTask, Usage, swarm::Attempt};
    let place = Place::new();
    let session = place.start();
    let step = |step: SwarmStep| add(&session, EventBody::Swarm(step));
    add(&session, user("hello"));
    step(SwarmStep::Planning { id: "s1".into(), job: "all".into(), agent: "a1".into() });
    let tasks = vec![SwarmTask { name: "a".into(), ..SwarmTask::default() }];
    let plan = SwarmPlan { tasks, budget_usd: 3.0, ..SwarmPlan::default() };
    step(SwarmStep::Started { plan, home: "/copies".into(), base: "b0".into(), left_out: vec![] });
    let (task, model) = ("a".to_owned(), "m".to_owned());
    step(SwarmStep::TaskStarted { task: task.clone(), agent: "a2".into(), model, attempt: Attempt::First });
    let cost = Some(Cost::reported(0.25));
    let paid =
        EventBody::UsageUpdated { model: "m".into(), usage: Usage::default(), cost, context_window: 1 };
    assert!(session.append(Some("a2"), paid).unwrap().unsaved.is_none());
    let output = "every line of a long output\n".repeat(2_000);
    step(SwarmStep::TaskReturned { task, reason: "it failed".into(), output: output.clone() });
    step(SwarmStep::Applying);

    let reader = session.reader().unwrap();
    let swarm = reader.replay(None).unwrap().swarm.unwrap();
    assert_eq!((swarm.home.as_str(), swarm.usd), ("/copies", 0.25));
    assert_eq!(swarm.progress[0].problem.as_ref().unwrap().1, output);
    let points: Vec<String> = reader.prompts().unwrap().into_iter().map(|point| point.text).collect();
    assert_eq!(points, ["hello", "/swarm apply"]);

    let fork = place.store.fork(session.id(), ForkPoint::End, new_in(&place.project)).unwrap();
    assert_eq!(fork.reader().unwrap().replay(None).unwrap().swarm, None);
}

/// A planned prompt comes in the session it was planned in and nowhere else: not in a copy, which can
/// plan its own, and not from a file that somebody else may have written. A swarm of theirs neither.
#[test]
fn a_planned_prompt_stays_in_its_session() {
    use blinkcode_protocol::{Schedule, SwarmStep, When};
    let place = Place::new();
    let plan = |prompt: &str| {
        let (id, prompt, when, next) = ("s1".to_owned(), prompt.to_owned(), When::Once, Some(u64::MAX));
        let schedule = Schedule {
            id,
            prompt,
            when,
            next,
            rounds: 0,
            spent_usd: 0.0,
            budget_usd: 5.0,
            own_budget: false,
            until: None,
        };
        EventBody::Scheduled { schedule }
    };
    let planned = |session: &SessionWriter| -> Vec<String> {
        let known = session.reader().unwrap().replay(None).unwrap().schedules;
        known.into_iter().map(|schedule| schedule.prompt).collect()
    };
    let session = place.start();
    add(&session, user("hello"));
    add(&session, plan("call them"));
    let step = SwarmStep::Planning { id: "s1".into(), job: "all".into(), agent: "a1".into() };
    add(&session, EventBody::Swarm(step));
    assert_eq!(planned(&session), ["call them"]);

    let fork = place.store.fork(session.id(), ForkPoint::End, new_in(&place.project)).unwrap();
    assert_eq!(planned(&fork), [""; 0]);
    add(&fork, plan("its own"));
    assert_eq!((planned(&fork), planned(&session)), (vec!["its own".into()], vec!["call them".into()]));

    let json = ExportOptions { format: ExportFormat::Json, ..ExportOptions::default() };
    let file = place.project.join("session.json");
    place.store.export_to(session.id(), &json, &file).unwrap();
    assert!(fs::read_to_string(&file).unwrap().contains("call them"));
    let imported = place.store.import_export(&file, new_in(&place.project)).unwrap();
    let replay = imported.reader().unwrap().replay(None).unwrap();
    assert_eq!(
        (said(&replay.messages), replay.schedules, replay.swarm),
        (vec!["User: hello".into()], vec![], None)
    );
}

/// Two programs copy two sessions under the same id at the same moment. One of them gets it, whole, and the
/// other one hears that it is taken.
#[test]
fn two_copies_under_one_id_never_mix() {
    let place = Place::new();
    let from: Vec<SessionId> = (0..2)
        .map(|n| {
            let session = place.start();
            for _ in 0..50 {
                add(&session, user(&format!("said in {n}")));
            }
            session.id().clone()
        })
        .collect();
    for round in 0..40 {
        let id: SessionId = format!("copy-{round}").parse().unwrap();
        let start = std::sync::Barrier::new(2);
        let copy = |from: &SessionId| {
            let store = Store::open(place.store.data()).unwrap();
            let new = NewSession { id: Some(id.clone()), ..new_in(&place.project) };
            start.wait();
            store.fork(from, ForkPoint::End, new)
        };
        let copies: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = from.iter().map(|from| scope.spawn(|| copy(from))).collect();
            threads.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        let won: Vec<usize> = (0..2).filter(|n| copies[*n].is_ok()).collect();
        assert_eq!(won.len(), 1, "{round}");
        let lost = copies[1 - won[0]].as_ref().err().unwrap();
        assert!(matches!(lost, StoreError::SessionExists(_)), "{lost}");
        let said = copies[won[0]].as_ref().unwrap().reader().unwrap().replay(None).unwrap().messages;
        assert!(said.iter().all(|one| one.plain_text() == format!("said in {}", won[0])), "{round}");
    }
}
