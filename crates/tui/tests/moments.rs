//! Moments of a conversation: what comes while somebody reads, types or is asked.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, PermissionMode};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect, Input, Key, Look, Mouse, MouseKind};
use serde_json::{Value, json};
use support::*;

fn shift(code: Code) -> Key {
    Key { shift: true, ..Key::new(code) }
}

fn working() -> Person {
    Person::with_agents(0)
}

/// AGENT-250: 400 lines in a normal window, and then in a tiny one.
#[test]
fn a_plan_can_be_read_and_answered_in_any_window() {
    let mut person = working();
    let plan: String = (1..=400).map(|n| format!("{n}. Step {n}\n")).collect();
    person.sees(None, message("assistant", "Here is what I found."));
    person.sees(None, json!({"type": "plan_proposed", "request_id": "p", "plan": plan}));
    for size in [(80, 24), (40, 10)] {
        person.size = size;
        let screen = person.screen();
        assert!(screen.contains("Yes, and ask before") && screen.contains("go on planning"), "{screen}");
        person.waits(1_000);
        let before = person.screen();
        assert_ne!(person.press(Code::PageDown), before, "it scrolls at {size:?}");
    }
    person.size = (80, 24);
    let above = person.screen() + &(0..3).map(|_| person.press(shift(Code::PageUp))).collect::<String>();
    assert!(above.contains("Here is what I found."), "{above}");
}

/// AGENT-255
#[test]
fn the_steps_go_on_after_a_summary() {
    let mut person = working();
    let steps = |done: usize| {
        let step = |n: usize| {
            let status = if n < done { "done" } else { "pending" };
            json!({"text": format!("step {n}"), "status": status})
        };
        json!({"type": "todos_changed", "todos": (0..8).map(step).collect::<Vec<_>>()})
    };
    person.size = (80, 40);
    person.sees(None, steps(3));
    person.sees(None, json!({"type": "compacted", "before_tokens": 90, "after_tokens": 9, "summary": "s"}));
    for done in 4..=8 {
        person.sees(None, steps(done));
    }
    let screen = person.screen();
    assert_eq!(screen.matches('✓').count(), 8, "{screen}");
    assert_eq!(screen.matches("step 5").count(), 1, "{screen}");
}

/// AGENT-260, AGENT-263: nobody answers for ten minutes, and the turn even ends.
#[test]
fn a_question_of_the_model_waits_for_as_long_as_it_takes() {
    let mut person = working();
    let options =
        [json!({"label": "Yes", "description": "All rows go"}), json!({"label": "No", "description": ""})];
    let question = json!({"question": "Drop the table?", "header": "Table", "options": options});
    person.sees(None, json!({"type": "question_asked", "request_id": "q", "questions": [question]}));
    person.screen();
    for _ in 0..600 {
        person.waits(1_000);
        person.screen();
    }
    person.turn_ends();
    assert!(person.screen().contains("Drop the table?"));
    assert_eq!(person.sent(), []);
    person.press(Code::Char('2'));
    assert_eq!(person.sent(), [Command::Answer { request_id: "q".into(), answers: vec!["No".into()] }]);
}

/// AGENT-262, TUI-264: forty lines of findings stand above the question and can be read while it
/// is open.
#[test]
fn what_was_said_before_a_question_can_be_read() {
    let mut person = working();
    let findings: String = (1..=40).map(|n| format!("- finding {n}\n")).collect();
    person.sees(None, message("assistant", &findings));
    person.asks(None, "p", "make");
    let mut seen = person.screen();
    assert!(seen.contains("finding 40"));
    for _ in 0..45 {
        let screen = person.press(shift(Code::PageUp));
        assert!(screen.contains("Run this command?"), "{screen}");
        seen += &screen;
    }
    assert!((1..=40).all(|n| seen.contains(&format!("finding {n}"))));
    assert_eq!(person.sent(), []);
}

/// AGENT-266: many lines of one's own, and Esc as "not answered".
#[test]
fn an_answer_in_ones_own_words_can_be_long() {
    let ask = |person: &mut Person, id: &str| {
        let options =
            [json!({"label": "Postgres", "description": ""}), json!({"label": "SQLite", "description": ""})];
        let question = json!({"question": "Which database?", "header": "Database", "options": options});
        person.sees(None, json!({"type": "question_asked", "request_id": id, "questions": [question]}));
        person.screen();
        person.waits(1_000);
    };
    let mut person = working();
    ask(&mut person, "q");
    let lines: Vec<String> = (1..=30).map(|n| format!("reason {n}")).collect();
    person.app.input(Input::Paste(lines.join("\n")));
    person.waits(1_000);
    person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::Answer { request_id: "q".into(), answers: vec![lines.join("\n")] }]);
    ask(&mut person, "r");
    person.press(Code::Escape);
    assert_eq!(person.sent(), [Command::Interrupt]);
}

/// AGENT-415: no file is called like that, so Enter sends.
#[test]
fn a_name_that_fits_no_file_is_sent_as_it_is() {
    let mut person = Person::new();
    person.types("ask @bob");
    let asked = person.app.take_effects().into_iter().rev().find_map(|effect| match effect {
        Effect::FindFiles { asked, .. } => Some(asked),
        _ => None,
    });
    person.app.found(asked.unwrap(), Vec::new(), true);
    person.press(Code::Enter);
    assert!(
        matches!(&person.sent()[..], [Command::Prompt { parts }] if format!("{parts:?}").contains("ask @bob"))
    );
}

/// TUI-110: a window that is made narrow and wide again shows the same message at its top.
#[test]
fn a_resize_keeps_the_place() {
    let mut person = Person::new();
    for n in 0..300 {
        let words = "some more words ".repeat(n % 13);
        person.sees(None, message("assistant", &format!("message {n}. {words}")));
    }
    person.size = (120, 30);
    person.screen();
    (0..20).for_each(|_| drop(person.press(Code::PageUp)));
    let top = |screen: &str| {
        screen.lines().find_map(|row| Some(row.split_once("message ")?.1.split('.').next()?.to_owned()))
    };
    let before = top(&person.screen()).unwrap();
    for cols in [60, 120, 35, 120] {
        person.size.0 = cols;
        let now = top(&person.screen()).unwrap();
        let (a, b): (i64, i64) = (before.parse().unwrap(), now.parse().unwrap());
        // The rows of the message at the top may themselves be above the window.
        assert!((a - b).abs() <= 1, "{before} was at the top, and at {cols} columns {now}");
    }
}

/// TUI-115: what is above the window grows, and the text in it stays.
#[test]
fn text_in_view_stays_when_something_above_it_grows() {
    let mut person = working();
    for n in 0..60 {
        person.sees(None, message("assistant", &format!("line {n}")));
    }
    let call = json!({"id": "c", "name": "Bash", "arguments": "{\"command\":\"make\"}"});
    person.sees(
        None,
        json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": "make"}),
    );
    person.sees(None, json!({"type": "text_delta", "text": "| a | b |\n|---|---|\n"}));
    person.screen();
    (0..2).for_each(|_| drop(person.press(Code::PageUp)));
    let view = |screen: String| screen.lines().take(12).map(str::to_owned).collect::<Vec<_>>();
    let before = view(person.screen());
    for n in 0..40 {
        person.sees(
            None,
            json!({"type": "tool_output_delta", "call_id": "c", "text": format!("output {n}\n")}),
        );
        person.sees(None, json!({"type": "text_delta", "text": format!("| {n} | x |\n")}));
        assert_eq!(view(person.screen()), before, "after piece {n}");
    }
}

/// TUI-117: a trackpad sends hundreds of events for one move, and the last one is the end of it.
#[test]
fn five_hundred_wheel_events_end_with_the_finger() {
    let mut person = Person::new();
    for n in 0..2_000 {
        person.sees(None, message("assistant", &format!("line {n}")));
    }
    person.screen();
    for _ in 0..500 {
        person.app.input(Input::Mouse(Mouse { kind: MouseKind::WheelUp, col: 20, row: 5 }));
    }
    let after = person.screen();
    person.waits(500);
    assert_eq!(person.screen(), after, "nothing goes on by itself");
    assert_eq!(person.app.wakes_at(), None);
}

/// 3W1: a notch of the wheel moves three rows, however many events the terminal sends for it, in the conversation, on a
/// page and in all of an output. Rows that somebody has chosen count for each event.
#[test]
fn a_notch_of_the_wheel_moves_three_rows_everywhere() {
    let rows_moved = |person: &mut Person, events: usize| {
        let number = |screen: &str| {
            let row = screen.lines().find_map(|row| row.trim().strip_prefix("line ")?.parse::<usize>().ok());
            row.unwrap_or_else(|| panic!("no line in {screen}"))
        };
        let before = number(&person.screen());
        for _ in 0..events {
            person.app.input(Input::Mouse(Mouse { kind: MouseKind::WheelUp, col: 20, row: 9 }));
        }
        before - number(&person.screen())
    };
    let lines: String = (0..300).map(|n| format!("line {n}\n")).collect();
    for (events, chosen, moved) in [(1, None, 3), (3, None, 3), (3, Some(2), 6), (1, Some(1), 1)] {
        let mut person = Person::new();
        person.app.set_wheel(events);
        person.app.set_look(Look { wheel_rows: chosen, ..Look::default() });
        person.sees(None, message("assistant", &format!("```\n{lines}```")));
        assert_eq!(rows_moved(&mut person, events), moved, "the conversation, {events} {chosen:?}");

        person.app.open_words("Lines", &format!("```\n{lines}```"));
        person.screen();
        person.press(Code::End);
        assert_eq!(rows_moved(&mut person, events), moved, "a page, {events} {chosen:?}");
        person.press(Code::Escape);

        person.sees(None, json!({"type": "own_started", "id": "o", "command": "cat lines"}));
        person.sees(
            None,
            json!({"type": "own_finished", "id": "o", "how": "ended", "exit_code": 0, "output": lines,
                "duration_ms": 5}),
        );
        person.ctrl('o');
        person.press(Code::End);
        assert_eq!(rows_moved(&mut person, events), moved, "ctrl+o, {events} {chosen:?}");
    }
}

/// TUI-118, TUI-119: the first of 5,000 messages is there, also after a summary.
#[test]
fn everything_that_was_said_can_be_reached() {
    let mut person = Person::new();
    for n in 0..5_000 {
        person.sees(None, message(if n % 2 == 0 { "user" } else { "assistant" }, &format!("message {n}.")));
    }
    person.sees(
        None,
        json!({"type": "compacted", "before_tokens": 90_000, "after_tokens": 900, "summary": "s"}),
    );
    let end = person.screen();
    assert!(end.contains("message 4999.") && end.contains("Summarised the conversation"), "{end}");
    let top = person.press(Key { ctrl: true, ..Key::new(Code::Home) });
    assert!(top.contains("message 0."), "{top}");
}

/// TUI-269: each command says or does something at once, and none becomes a message.
#[test]
fn commands_during_a_turn_are_never_messages() {
    for (line, sends) in [
        ("/compact", Some(Command::Compact { instructions: None })),
        ("/model a/other", Some(Command::SetModel { model: "a/other".into() })),
        ("/mode plan", Some(Command::SetPermissionMode { mode: PermissionMode::Plan })),
        ("/usage", None),
        // Who wants a new chat doesn't wait for this answer. It is stopped, and then the new one opens.
        ("/clear", Some(Command::Interrupt)),
        ("/exit", None),
    ] {
        let mut person = working();
        // Otherwise Enter waits for the models.
        person.app.set_models(Vec::new(), false);
        person.screen();
        let before = person.screen();
        person.types(line);
        let after = person.press(Code::Enter);
        let sent = person.sent();
        assert_eq!(sent, Vec::from_iter(sends.clone()), "{line}");
        assert!(sends.is_some() || after != before, "{line} says nothing:\n{after}");
    }
}

/// TUI-278, MODEL-247: what is waited for, and since when.
#[test]
fn the_state_line_says_what_it_waits_for() {
    let mut person = working();
    person.waits(45_000);
    let screen = person.screen();
    assert!(screen.contains("Nothing from the model for 45s"), "{screen}");
    // The line, or the model? Neither word is from the model, so the time goes on.
    for (is_connecting, words) in
        [(true, "Connecting to Blink for 45s"), (false, "Sent to Blink, nothing back for 45s")]
    {
        person.sees(None, json!({"type": "waiting", "provider": "Blink", "is_connecting": is_connecting}));
        assert!(person.screen().contains(words), "{}", person.screen());
    }
    person.sees(
        None,
        json!({"type": "retrying", "attempt": 3, "max_attempts": 10, "delay_ms": 8_000, "reason": "The service is overloaded (529). The fault is at the provider, not here"}),
    );
    let screen = person.screen();
    assert!(screen.contains("Trying again in 8s, 3 of 10    esc"), "{screen}");
    let words = |screen: &str| screen.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words(&screen).contains("(529). The fault is at the provider, not here"), "{screen}");
    assert!(screen.contains("esc stop    enter retry now"), "{screen}");
    person.sent();
    let screen = person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::RetryNow]);
    // From here on it is a call like any other, and its silence is measured from here.
    assert!(!screen.contains("Trying again"), "{screen}");
    person.press(Code::Enter);
    assert!(person.sent().is_empty(), "once is enough");
    person.waits(12_000);
    let screen = person.screen();
    assert!(screen.contains("Nothing from the model for 12s"), "{screen}");
    let call = json!({"id": "c", "name": "Bash", "arguments": "{\"command\":\"make all\"}"});
    person.sees(
        None,
        json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": "make all"}),
    );
    person.waits(300_000);
    let screen = person.screen();
    assert!(screen.contains("Working") && screen.contains("make all") && screen.contains("5m"), "{screen}");
}

/// TUI-278: whoever waits for something else than the model reads that, and never that the model is silent.
#[test]
fn the_state_line_names_what_isnt_the_model() {
    let hook = |status: Option<&str>| json!({"type": "hook_started", "event": "Stop", "name": "scripts/check-all.sh --slow", "status": status});
    let agent = |id: &str, kind: &str| json!({"type": "agent_started", "id": id, "name": id, "model": "b/small", "task": "Look", "kind": kind});
    for (begins, says) in [
        (vec![agent("a1", "review")], "Waiting for the review"),
        (vec![agent("explorer", "explore")], "Waiting for 1 agent"),
        (vec![agent("a1", "explore"), agent("a2", "explore")], "Waiting for 2 agents"),
        (vec![hook(None)], "Waiting for the hook scripts/check-all.sh --slow"),
        (vec![hook(Some("Checking the style"))], "Checking the style"),
        (vec![json!({"type": "compaction_started"})], "Summarising the conversation"),
    ] {
        let mut person = working();
        person.sees(None, message("assistant", "It is done."));
        person.waits(3_000);
        begins.into_iter().for_each(|event| person.sees(None, event));
        person.waits(43_000);
        let screen = person.screen();
        assert!(screen.contains(&format!("{says}    43s    esc stop")), "{says}: {screen}");
        assert!(!screen.contains("Nothing from the model"), "{says}: {screen}");
    }
}

/// Who is stopped while a call waits for money never hears that it goes on. The row goes with the turn or the agent all
/// the same, and the next one begins without it.
#[test]
fn a_wait_for_money_ends_with_whoever_waited() {
    const WAITS: &str = "Waiting for another call";
    let begins = || json!({"type": "waits_for_money", "reason": "Only $0.05 of today's $1.00 is left"});
    let mut person = Person::with_agents(1);
    let row = |person: &mut Person| {
        person.waits(3_000);
        person.screen().contains(WAITS)
    };
    // The agent beside waits, and the main one doesn't.
    person.sees(Some("a1"), begins());
    assert!(!row(&mut person));
    let look = |person: &mut Person| {
        person.ctrl('t');
        assert!(person.press(Code::Enter).contains("Message agent 1"), "{}", person.screen());
        let waits = row(person);
        person.press(Code::Escape);
        waits
    };
    assert!(look(&mut person), "{}", person.screen());
    let ended = json!({"type": "agent_finished", "id": "a1", "ok": false, "summary": "x", "stopped": true});
    person.sees(None, ended);
    // Somebody writes to it, and it goes on.
    person.starts("a1", "agent 1", "part 1 of the work");
    assert!(!look(&mut person), "{}", person.screen());

    person.sees(None, message("assistant", "I go on."));
    person.sees(None, begins());
    assert!(row(&mut person), "{}", person.screen());
    person.sees(
        None,
        json!({"type": "turn_finished", "turn": 1, "outcome": "interrupted", "duration_ms": 9_000}),
    );
    assert!(!row(&mut person), "{}", person.screen());
    person.sees(None, json!({"type": "turn_started", "turn": 2}));
    assert!(!row(&mut person), "{}", person.screen());
}

/// What the model has gone on beside is no reason to wait: an agent or a hook in the background.
#[test]
fn nobody_waits_for_what_runs_in_the_background() {
    let mut person = working();
    person.starts("a1", "explorer", "Look around");
    person.sees(None, json!({"type": "hook_started", "event": "PostToolUse", "name": "lint"}));
    person.sees(None, message("user", "The agent has begun."));
    person.waits(20_000);
    let screen = person.screen();
    assert!(screen.contains("Nothing from the model for 20s"), "{screen}");

    // Once it is over, the model has the word again.
    person.sees(None, json!({"type": "compaction_started"}));
    person.waits(5_000);
    assert!(person.screen().contains("Summarising"));
    person.sees(None, json!({"type": "compaction_failed", "reason": "no room"}));
    let screen = person.screen();
    assert!(!screen.contains("Summarising") && screen.contains("Thinking"), "{screen}");
}

/// MODEL-057, TUI-278: without a network two quick tries are nothing to speak of. Then the whole reason stands in
/// the conversation, once, and there it stays when somebody stops.
#[test]
fn the_reason_to_wait_is_whole_and_stays() {
    let reason = "This computer has no network, so api.example.com can't be reached.";
    let words = |screen: &str| screen.split_whitespace().collect::<Vec<_>>().join(" ");
    let fails = |person: &mut Person, delay: u64| {
        person.sees(
            None,
            json!({"type": "retrying", "attempt": 1, "max_attempts": 0, "delay_ms": delay, "reason": reason}),
        );
        let screen = person.screen();
        person.waits(delay);
        screen
    };
    let mut person = working();
    for delay in [500, 1_000] {
        let screen = fails(&mut person, delay);
        assert!(screen.contains("Trying again in 1s    esc") && !screen.contains("no network"), "{screen}");
    }
    for delay in [2_000, 4_000, 8_000] {
        let screen = fails(&mut person, delay);
        assert!(screen.contains("Say more for when it goes on"), "nothing works now: {screen}");
        assert_eq!(words(&screen).matches(reason).count(), 1, "{screen}");
    }
    let mut quick = working();
    fails(&mut quick, 500);
    for person in [&mut person, &mut quick] {
        person.press(Code::Escape);
        person.sees(
            None,
            json!({"type": "turn_finished", "turn": 1, "outcome": "interrupted", "duration_ms": 26_000}),
        );
        let screen = person.screen();
        assert_eq!(words(&screen).matches(reason).count(), 1, "{screen}");
        assert!(screen.contains("Stopped after 26s"), "{screen}");
    }
}

fn loses_the_network(person: &mut Person) {
    for delay in [500, 1_000, 2_000, 4_000, 8_000, 10_000, 10_000] {
        person.sees(
            None,
            json!({"type": "retrying", "attempt": 1, "max_attempts": 0, "delay_ms": delay, "offline": true,
                "reason": "This computer is offline, so it can't reach a.example"}),
        );
        let screen = person.screen();
        assert!(screen.contains("Offline. Trying again in"), "{screen}");
        assert!(!screen.contains("This computer is offline"), "the row over the prompt is enough: {screen}");
        person.waits(delay);
    }
}

fn ends_offline(person: &mut Person) -> String {
    person.sees(None, json!({"type": "error", "kind": "offline", "message": "This computer is offline."}));
    person
        .sees(None, json!({"type": "turn_finished", "turn": 1, "outcome": "failed", "duration_ms": 36_000}));
    person.screen()
}

/// 3N1: one line says it, and what was asked stands in the line again. Enter sends it once more, and it isn't in
/// the conversation twice.
#[test]
fn without_a_network_the_question_comes_back() {
    let mut person = working();
    loses_the_network(&mut person);
    let screen = ends_offline(&mut person);
    assert_eq!(screen.matches("offline").count(), 1, "{screen}");
    assert!(screen.contains("Press Enter to send your message again."), "{screen}");
    assert_eq!(screen.matches("split the work").count(), 2, "above and in the line: {screen}");
    assert!(!screen.contains("Failed after"), "{screen}");
    assert_eq!(person.sent(), []);
    let screen = person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::Prompt { parts: Vec::new() }]);
    assert_eq!(screen.matches("split the work").count(), 1, "{screen}");

    // Changed words are new ones.
    let mut person = working();
    ends_offline(&mut person);
    person.types(" now");
    person.press(Code::Enter);
    let sent = person.sent();
    assert!(matches!(&sent[..], [Command::Prompt { parts }] if parts.len() == 1), "{sent:?}");
}

/// 4P13: the same when the person ends it, whatever it waited for. With an answer there is nothing to send again.
#[test]
fn whoever_stops_the_waiting_has_their_words_again() {
    let stops = |person: &mut Person| {
        person.press(Code::Escape);
        person.sent();
        person.sees(
            None,
            json!({"type": "turn_finished", "turn": 1, "outcome": "interrupted", "duration_ms": 2_400}),
        );
        person.screen()
    };
    let mut person = working();
    loses_the_network(&mut person);
    let screen = stops(&mut person);
    assert!(screen.contains("Stopped after 2.4s. Press Enter to send your message again."), "{screen}");
    assert_eq!(screen.matches("split the work").count(), 2, "above and in the line: {screen}");
    person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::Prompt { parts: Vec::new() }]);

    let busy =
        json!({"type": "retrying", "attempt": 1, "max_attempts": 5, "delay_ms": 9_000, "reason": "busy"});
    let connects = json!({"type": "waiting", "provider": "a.example", "is_connecting": true});
    for waits in [&busy, &connects] {
        let mut person = working();
        person.sees(None, waits.clone());
        assert!(stops(&mut person).contains("Press Enter to send your message again."), "{waits}");
    }

    let mut person = working();
    person.sees(None, busy.clone());
    person.types("and another thing");
    let screen = stops(&mut person);
    assert!(!screen.contains("Press Enter") && screen.contains("and another thing"), "{screen}");

    let mut person = working();
    person.sees(None, busy);
    person.sees(None, json!({"type": "text_delta", "text": "I see."}));
    let screen = stops(&mut person);
    assert!(!screen.contains("Press Enter") && screen.contains("Ask a follow-up"), "{screen}");
}

/// Whoever has written something else meanwhile keeps that.
#[test]
fn without_a_network_nothing_is_written_over() {
    let mut person = working();
    person.types("and another thing");
    let screen = ends_offline(&mut person);
    assert!(screen.contains("takes the last one along") && screen.contains("and another thing"), "{screen}");
    assert_eq!(screen.matches("split the work").count(), 1, "{screen}");
}

/// 3N6: said where one looks before the first word, and gone when the server runs.
#[test]
fn a_server_that_is_not_running_is_said_on_the_start_page() {
    let words =
        "Ollama isn't running at http://127.0.0.1:11434. Start it with `ollama serve`, or open the app.";
    let mut person = Person::new();
    person.app.server_down(Some(words.into()));
    let screen = person.screen();
    assert!(screen.contains("Ollama isn't running") && !screen.contains('`'), "{screen}");
    person.app.server_down(None);
    assert!(!person.screen().contains("Ollama"));

    // In a conversation it is a line like any other, and a turn says it by itself.
    let mut person = working();
    person.app.server_down(Some(words.into()));
    assert!(!person.screen().contains("Ollama"));
    person.turn_ends();
    person.app.server_down(Some(words.into()));
    assert!(person.screen().contains("Ollama isn't running"));
}

/// TUI-325, TUI-326: titles of any kind take one row each.
#[test]
fn odd_titles_take_one_row_each() {
    let mut person = Person::new();
    person.types("/resume ");
    let asked = person.app.take_effects().into_iter().rev().find_map(|effect| match effect {
        Effect::FindSessions { asked, .. } => Some(asked),
        _ => None,
    });
    let long = "word ".repeat(1_000);
    let titles = ["two\nlines", &long, "\x1b[31mred", "👩‍👩‍👧 family", "שלום עולם", ""];
    let session = |(n, title): (usize, &&str)| blinkcode_tui::Choice {
        value: format!("id{n}"),
        label: Some((*title).to_owned()),
        detail: format!("{n} days ago"),
        ..Default::default()
    };
    person.app.found_sessions(asked.unwrap(), titles.iter().enumerate().map(session).collect());
    let screen = person.screen();
    for n in 0..titles.len() {
        assert_eq!(screen.matches(&format!("{n} days ago")).count(), 1, "{n}:\n{screen}");
    }
    assert!(!screen.contains('\x1b') && screen.contains("two lines"), "{screen}");
}

/// TUI-268: nobody would send it any more, so it doesn't stay above the prompt.
#[test]
fn a_stop_gives_back_what_was_queued() {
    let stopped = |person: &mut Person| {
        person.press(Code::Escape);
        assert_eq!(person.sent(), [Command::Interrupt]);
        person.sees(
            None,
            json!({"type": "turn_finished", "turn": 1, "outcome": "interrupted", "duration_ms": 900}),
        );
        person.screen()
    };
    let queue = |person: &mut Person, text: &str| {
        person.types(text);
        person.press(Code::Tab)
    };
    let mut person = working();
    queue(&mut person, "then run the tests");
    assert!(queue(&mut person, "and say how it went").contains("up takes it back"));
    let screen = stopped(&mut person);
    assert!(!screen.contains("takes it back") && !screen.contains("Next   "), "{screen}");
    assert!(screen.marks("then run the tests") && screen.contains("and say how it went"), "{screen}");
    person.press(Code::Enter);
    let sent = format!("{:?}", person.sent());
    assert!(sent.contains(r"then run the tests\nand say how it went"), "one message, in their order: {sent}");

    // What is being written stays as it is. The other one is put aside, and nothing sends it.
    let mut person = working();
    queue(&mut person, "later");
    person.types("half a tho");
    let screen = stopped(&mut person);
    assert!(screen.marks("half a tho") && screen.contains("Saved the unsent message"), "{screen}");
    assert!(!screen.contains("Next   "), "{screen}");
    person.ctrl('u');
    let screen = person.ctrl('s');
    assert!(screen.marks("later"), "{screen}");
    assert_eq!(person.sent(), []);
}

/// A list with the prompt to itself says what it is and what the keys do, and never opens empty.
#[test]
fn the_lists_of_prompts_have_a_title_and_keys() {
    let mut person = Person::new();
    let screen = person.ctrl('r');
    assert!(screen.contains("Nothing in the history yet") && !screen.contains("Type to search"), "{screen}");
    person.press(Code::Escape);
    person.press(Code::Escape);
    let screen = person.types("/usa");
    assert!(screen.marks("/usage"), "nothing swallows it: {screen}");

    let mut person = working();
    person.turn_ends();
    person.types("a second question");
    person.press(Code::Enter);
    let mut opens = |keys: &[Key], title: &str| {
        keys.iter().for_each(|key| drop(person.press(*key)));
        let screen = person.screen();
        let row = |words: &str| screen.lines().position(|row| row.contains(words));
        let (title, keys, field) =
            (row(title), row("↑↓ move    enter choose    esc back"), row("Type to search"));
        assert!(title.is_some() && title < keys && keys < field, "{screen}");
        assert!(!screen.contains("@ files"), "they would be searched for: {screen}");
        let screen = person.types("zzz");
        assert!(screen.contains("esc back") && !screen.contains("enter choose"), "nothing fits: {screen}");
        person.ctrl('u');
        // In a low window the prompts themselves come first.
        person.size = (90, 9);
        let screen = person.screen();
        assert!(screen.marks("split the work") || screen.marks("a second question"), "{screen}");
        person.size = (90, 24);
        assert!(person.press(Code::Escape).contains("@ files"));
        person.waits(10_000);
    };
    opens(&[Key { ctrl: true, ..Key::new(Code::Char('r')) }], "Prompts in this folder");
    opens(&[Code::Escape.into(), Code::Escape.into()], "Go back to before a prompt");
}

/// SAFE-070: in a window without room for the question no answer counts, and in the smallest that has it one answer
/// counts once.
#[test]
fn a_question_survives_a_tiny_window() {
    let mut person = working();
    person.asks(None, "p", "make release");
    person.screen();
    person.size = (20, 4);
    let screen = person.screen();
    assert!(screen.contains("Make the window"), "{screen}");
    person.waits(1_000);
    person.press(Code::Enter);
    assert_eq!(person.sent(), []);
    person.size = (20, 9);
    let screen = person.screen();
    assert!(screen.contains("make release") && screen.contains("Yes, run it"), "{screen}");
    person.waits(1_000);
    person.press(Code::Enter);
    person.press(Code::Enter);
    assert_eq!(person.sent(), allowed("p"));
}

/// SAFE-071
#[test]
fn a_paste_of_several_lines_sends_nothing() {
    let mut person = Person::new();
    person.app.input(Input::Paste("line1\nline2\n".into()));
    let screen = person.screen();
    assert!(screen.contains("line1") && screen.contains("line2"), "{screen}");
    assert_eq!(person.sent(), []);
}

/// SAFE-083: a hundred questions, each answered once and with its own answer.
#[test]
fn a_hundred_questions_are_answered_one_by_one() {
    let mut person = working();
    for n in 0..100 {
        person.asks(None, &format!("p{n}"), &format!("make part-{n}"));
    }
    for n in 0..100 {
        let screen = person.screen();
        assert!(screen.contains(&format!("make part-{n}")), "{n}:\n{screen}");
        person.waits(1_000);
        person.press(if n % 2 == 0 { Code::Enter } else { Code::Char('2') });
        let decision = if n % 2 == 0 {
            blinkcode_protocol::Decision::Allow
        } else {
            blinkcode_protocol::Decision::Deny { feedback: None }
        };
        assert_eq!(person.sent(), [Command::Permission { request_id: format!("p{n}"), decision }]);
    }
}

/// SAFE-105: the search in the conversation doesn't take the answer, and the answer isn't searched.
#[test]
fn a_question_comes_before_a_search() {
    let mut person = working();
    person.sees(None, message("assistant", "a yes in the text"));
    person.ctrl('o');
    person.types("/yes");
    person.asks(None, "p", "make");
    person.screen();
    person.waits(1_000);
    person.press(Code::Enter);
    assert_eq!(person.sent(), allowed("p"));
}

/// STATE-200: 10,000 lines arrive while somebody reads above them, and the window changes too.
#[test]
fn reading_above_is_left_alone_while_lines_arrive() {
    let mut person = working();
    for n in 0..200 {
        person.sees(None, message("assistant", &format!("early {n}.")));
    }
    person.screen();
    (0..4).for_each(|_| drop(person.press(Code::PageUp)));
    let top = |screen: String| screen.lines().find(|row| row.contains("early")).unwrap().to_owned();
    let before = top(person.screen());
    for n in 0..10_000 {
        person.sees(None, json!({"type": "text_delta", "text": format!("late{n} ")}));
        if n % 1_000 == 0 {
            person.size.1 = if person.size.1 == 24 { 30 } else { 24 };
            assert_eq!(top(person.screen()), before, "at line {n}");
        }
    }
    let screen = person.types("still here");
    assert!(screen.marks("still here"), "{screen}");
    assert!(person.press(Code::Escape).contains("late9999"));
}

/// TUI-340: ten errors in a second, one of them long. The prompt stays where it is, and all of
/// them can be read later.
#[test]
fn errors_stay_and_do_not_move_the_prompt() {
    let mut person = working();
    person.types("my words");
    let place = |screen: &str| screen.lines().position(|row| row.marks("my words")).unwrap();
    let before = place(&person.screen());
    let long = "The disk is full. ".repeat(17);
    for n in 0..10 {
        let text = if n == 4 { long.clone() } else { format!("Problem {n}") };
        person.sees(None, json!({"type": "error", "kind": "internal", "message": text}));
        assert_eq!(place(&person.screen()), before);
    }
    person.waits(60_000);
    person.size = (90, 60);
    let screen = person.screen();
    assert!((0..10).filter(|n| *n != 4).all(|n| screen.contains(&format!("Problem {n}"))), "{screen}");
    assert!(screen.contains("The disk is full."), "{screen}");
}

/// F-0689 without a terminal: back from the last page, and another answer.
#[test]
fn a_form_can_be_changed_from_its_last_page() {
    let mut person = working();
    let options =
        |a: &str, b: &str| [json!({"label": a, "description": ""}), json!({"label": b, "description": ""})];
    let question = |header: &str, a: &str, b: &str| json!({"question": format!("Which {header}?"), "header": header, "options": options(a, b)});
    let questions = [question("base", "Postgres", "SQLite"), question("style", "Round", "Square")];
    person.sees(None, json!({"type": "question_asked", "request_id": "q", "questions": questions}));
    person.screen();
    person.waits(1_000);
    person.press(Code::Char('1'));
    let last = person.press(Code::Char('2'));
    assert!(last.contains("Your answers"), "{last}");
    // A key that was meant for the page before sends nothing.
    person.press(Code::Enter);
    assert_eq!(person.sent(), []);
    person.waits(1_000);
    person.press(Code::Left);
    let first = person.press(Code::Left);
    assert!(first.contains("○ SQLite"), "{first}");
    person.press(Code::Char('2'));
    person.waits(1_000);
    person.press(Code::Enter);
    let answers = vec!["SQLite".to_owned(), "Square".to_owned()];
    assert_eq!(person.sent(), [Command::Answer { request_id: "q".into(), answers }]);
}

/// Servers start and files are read while somebody already looks at the list. It shows how things are now,
/// and the mark stays where it was put.
#[test]
fn an_open_list_follows_what_it_lists() {
    let servers = |state: serde_json::Value| -> Vec<blinkcode_tui::Server> {
        let one =
            |name: &str, state| json!({"name": name, "scope": "yours", "target": "run it", "state": state});
        serde_json::from_value(json!([one("first", json!("ready")), one("second", state)])).unwrap()
    };
    let mut person = Person::new();
    person.app.set_servers(servers(json!("starting")));
    person.types("/mcp");
    person.press(Code::Enter);
    assert!(person.press(Code::Down).marks("second   starting"), "{}", person.screen());
    person.app.set_servers(servers(json!({"failed": "It ended"})));
    assert!(person.screen().marks("second   It ended"), "{}", person.screen());

    let mut person = Person::new();
    person.types("/theme ");
    assert!(person.press(Code::Down).marks("dark"), "{}", person.screen());
    let mine =
        |name: &str| blinkcode_tui::ThemeFile { name: name.into(), place: "yours".into(), text: "{}".into() };
    person.app.set_themes(&[mine("night"), mine("fog")]);
    assert!(person.screen().marks("dark"), "{}", person.screen());
    let is_there = (0..8).any(|_| person.press(Code::Down).marks("night"));
    assert!(is_there, "{}", person.screen());
}

/// Whoever types faster than the files are read gets their theme all the same. When there is none, Enter says so,
/// and a second one doesn't wait.
#[test]
fn a_theme_named_before_the_files_were_read_is_found() {
    let chosen = |person: &mut Person| {
        let saves = |effect: &Effect| matches!(effect, Effect::Save { value, .. } if value == "sea");
        person.app.take_effects().iter().any(saves)
    };
    let asks = || {
        let mut person = Person::new();
        person.types("/theme sea");
        let screen = person.press(Code::Enter);
        assert!(!chosen(&mut person) && !screen.contains("There is no theme"), "{screen}");
        person
    };
    let mut person = asks();
    let text = r##"{"theme": {"background": "#101a2a", "text": "#e0e8f0", "textMuted": "#8890a8"}}"##;
    let sea = blinkcode_tui::ThemeFile { name: "sea".into(), place: "yours".into(), text: text.into() };
    person.app.set_themes(&[sea]);
    assert!(chosen(&mut person), "{}", person.screen());
    let mut person = asks();
    person.app.set_themes(&[]);
    assert!(!chosen(&mut person) && person.screen().contains("There is no theme sea"), "{}", person.screen());
    assert!(asks().press(Code::Enter).contains("There is no theme sea"));
}

/// The models come a moment after the start. The page is there for whoever is quicker, and says so; they come
/// into it without another key.
#[test]
fn models_that_come_late_show_without_another_key() {
    let model = |name: &str| blinkcode_tui::Choice { value: name.into(), ..blinkcode_tui::Choice::default() };
    let mut person = Person::new();
    let screen = person.types("/model dee");
    assert!(screen.contains("Choose a model") && screen.contains("Loading models"), "{screen}");
    assert!(!screen.contains("Nothing known fits"), "{screen}");
    person.app.set_models(vec![model("glm-5.4"), model("deepseek-v4.1")], false);
    let screen = person.screen();
    assert!(screen.marks("deepseek-v4.1") && !screen.contains("Loading models"), "{screen}");
    person.press(Code::Escape);
    person.app.set_models(vec![model("deepseek-v4.1"), model("deepseek-v5")], false);
    assert!(!person.screen().contains("Choose a model"), "closed is closed: {}", person.screen());
}

/// The answer to a command stays until the next key, whether somebody looks at the screen at once or later.
#[test]
fn an_answer_to_a_command_waits_for_whoever_asked() {
    let mut person = Person::with_agents(0);
    person.turn_ends();
    person.types("/redo");
    let answer = person.press(Code::Enter);
    let said = "Nothing to redo";
    assert!(answer.contains(said), "{answer}");
    person.waits(600_000);
    assert!(person.screen().contains(said));
    assert!(!person.press(Code::Left).contains(said));
    // What nobody asked for goes by itself.
    person.press(Code::Char('x'));
    assert!(person.press(Code::Escape).contains("esc again clear prompt"));
    person.waits(60_000);
    assert!(!person.screen().contains("esc again"));
}

/// Two things are saved, and their answers can come in any order. The one to the last wish stays.
#[test]
fn an_older_answer_keeps_no_newer_one_out() {
    let (older, newer) = ("Thinking low, also for new sessions", "verbose, from now on");
    for is_in_order in [true, false] {
        let mut person = Person::new();
        let (first, second) = (person.app.wish(), person.app.wish());
        let answers = [(older, first), (newer, second)];
        let order = if is_in_order { [0, 1] } else { [1, 0] };
        order.iter().for_each(|at| person.app.say_unless_newer(answers[*at].0, answers[*at].1));
        let screen = person.screen();
        assert!(screen.contains(newer) && !screen.contains(older), "{is_in_order}: {screen}");

        // What is said at once counts from then on.
        let wish = person.app.wish();
        person.app.say("Copied the selection");
        person.app.say_unless_newer("light, from now on", wish);
        let screen = person.screen();
        assert!(
            screen.contains("Copied the selection") && !screen.contains("light, from now on"),
            "{screen}"
        );
    }
}

/// What the engine asks for a call, such as whether a server may be used. The title says that nothing goes on without an
/// answer, and the clock of that call stands still, or it looks like work that hangs. A command beside it goes on.
#[test]
fn a_call_that_waits_for_an_answer_has_no_clock() {
    let mut person = Person::with_agents(0);
    person.size = (100, 30);
    let starts = |person: &mut Person, id: &str, name: &str, arguments: Value, access: Value| {
        let call = json!({"id": id, "name": name, "arguments": arguments.to_string()});
        person.sees(None, json!({"type": "tool_started", "call": call, "access": access, "title": ""}));
    };
    starts(&mut person, "a", "ToolSearch", json!({"query": "weather"}), json!({"kind": "none"}));
    person.waits(4_000);
    let clock = |person: &mut Person, name: &str| {
        let screen = person.screen();
        let row = screen.lines().find(|row| row.contains(name)).unwrap_or_else(|| panic!("{screen}"));
        row.split_whitespace().last().unwrap().to_owned()
    };
    assert_eq!(clock(&mut person, "Tools"), "4s");

    let options =
        [json!({"label": "Yes", "description": ""}), json!({"label": "Not now", "description": ""})];
    let question = json!({"question": "weather is set up in Claude Code. Use it here too?", "header": "Server",
                          "options": options, "multi_select": false});
    person.sees(None, json!({"type": "question_asked", "request_id": "q", "questions": [question]}));
    for _ in 0..3 {
        person.waits(7_000);
        assert_eq!(clock(&mut person, "Tools"), "weather");
        let screen = person.screen();
        let title = screen.lines().find(|row| row.contains("Use it here too?")).unwrap();
        assert!(title.trim_end().ends_with("Waiting for you"), "{screen}");
    }
    person.sees(None, json!({"type": "question_answered", "request_id": "q", "answers": ["Yes"]}));
    person.waits(3_000);
    assert_eq!(clock(&mut person, "Tools"), "7s", "only the time in which it worked");
    assert!(!person.screen().contains("Waiting for you"));

    // Something that works meanwhile says for how long.
    let access = json!({"kind": "execute", "command": "make", "cwd": "/work"});
    starts(&mut person, "b", "Bash", json!({"command": "make"}), access);
    person.sees(None, json!({"type": "question_asked", "request_id": "r", "questions": [question]}));
    person.waits(5_000);
    assert_eq!(clock(&mut person, "Run"), "5s");
}
