//! One Esc does one thing (4P11). After one that has closed or stopped something, the next one begins a new count.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Decision};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::Code;
use serde_json::json;
use support::*;

const CLEARS: &str = "esc again clear prompt";
const GOES_BACK: &str = "esc again return to an earlier prompt";

/// Closing the list that came with `/` or `@` is all that Esc does. What was written stays until two more, and a command
/// that was only begun until one more.
#[test]
fn closing_a_list_empties_nothing() {
    for words in ["/mod", "fix the bug in @app"] {
        let mut person = Person::with_agents(0);
        person.turn_ends();
        person.types(words);
        let screen = person.press(Code::Escape);
        assert!(screen.marks(words) && !screen.contains("esc again"), "{words}: {screen}");
        if words != "/mod" {
            let screen = person.press(Code::Escape);
            assert!(screen.marks(words) && screen.contains(CLEARS), "{words}: {screen}");
        }
        let screen = person.press(Code::Escape);
        assert!(!screen.marks(words) && screen.contains("Cleared"), "{words}: {screen}");
    }
}

/// Whoever presses it until the work stops doesn't ask for the earlier prompts, and doesn't lose what they write.
#[test]
fn pressing_it_until_the_work_stops_is_one_stop() {
    for words in ["", "and then the tests"] {
        let mut person = Person::with_agents(0);
        person.types(words);
        person.press(Code::Escape);
        person.press(Code::Escape);
        person.turn_ends();
        for _ in 0..4 {
            let screen = person.press(Code::Escape);
            assert!(!screen.contains("esc again"), "{words:?}: {screen}");
        }
        assert!(person.sent().iter().all(|command| *command == Command::Interrupt));
        // After a moment it is a key of its own again.
        person.waits(1_000);
        let screen = person.press(Code::Escape);
        assert!(screen.contains(if words.is_empty() { GOES_BACK } else { CLEARS }), "{words:?}: {screen}");
        assert!(screen.marks(words) || words.is_empty(), "{screen}");
    }
}

fn asked(kind: &str) -> Person {
    let mut person = Person::with_agents(1);
    asks(&mut person, kind);
    person.screen();
    person.waits(600);
    person.screen();
    person
}

fn asks(person: &mut Person, kind: &str) {
    let option = |label: &str| json!({"label": label, "description": ""});
    let question =
        json!({"question": "Which one?", "header": "Color", "options": [option("Red"), option("Blue")]});
    match kind {
        "command" => person.asks(None, "r1", "make test"),
        "plan" => {
            person.sees(None, json!({"type": "plan_proposed", "request_id": "r1", "plan": "1. Rename it."}))
        }
        _ => {
            person.sees(None, json!({"type": "question_asked", "request_id": "r1", "questions": [question]}))
        }
    }
}

/// At whatever the agent asks Esc stops the work, and the row says so. No model is asked once more what to do instead.
#[test]
fn at_a_question_it_stops_the_work() {
    for kind in ["command", "plan", "question"] {
        let mut person = asked(kind);
        let screen = person.screen();
        assert!(screen.contains("esc stop"), "{kind}: {screen}");
        let screen = person.press(Code::Escape);
        assert_eq!(person.sent(), [Command::Interrupt], "{kind}: {screen}");
    }
}

/// The row says so in every window, also beside words in the prompt. They are for afterwards, and stay.
#[test]
fn the_row_says_that_it_stops_and_the_words_stay() {
    for kind in ["command", "plan", "question"] {
        for size in [(120, 36), (80, 24), (60, 20), (40, 24)] {
            let mut person = Person::with_agents(0);
            person.size = size;
            asks(&mut person, kind);
            person.screen();
            person.waits(600);
            let screen = person.screen();
            assert!(screen.contains("esc stop"), "{kind} {size:?}: {screen}");
            person.size = (40, 14);
            let screen = person.screen();
            assert!(screen.contains("esc stop"), "{kind} in the lowest window: {screen}");

            let mut person = Person::with_agents(0);
            person.size = size;
            person.types("then the tests");
            asks(&mut person, kind);
            let screen = person.screen();
            assert!(screen.contains("↑↓ answer") && screen.contains("esc stop"), "{kind} {size:?}: {screen}");
            person.press(Code::Escape);
            assert_eq!(person.sent(), [Command::Interrupt], "{kind}");
            person.sees(
                None,
                json!({"type": "permission_resolved", "request_id": "r1", "allowed": false, "by": "interrupt"}),
            );
            person.turn_ends();
            let screen = person.screen();
            assert!(screen.marks("then the tests"), "{kind} {size:?}: {screen}");
        }
    }
}

/// What makes a command risky goes before the keys. Then the way out stands in the empty row above the choices.
#[test]
fn a_small_window_keeps_the_risk_and_the_way_out() {
    let mut person = Person::with_agents(0);
    person.size = (40, 16);
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r1", "destructive": true,
            "reason": "It deletes the folder dist and everything in it, and that can't be undone",
            "call": {"id": "c1", "name": "Bash", "arguments": "{}"},
            "access": {"kind": "execute", "command": "rm -rf dist", "cwd": "/work/shop"}}),
    );
    let screen = person.screen();
    assert!(screen.lines().any(|row| row.trim() == "esc stop"), "{screen}");
    assert!(screen.contains("everything in it") && screen.contains("can't be"), "{screen}");
}

/// After a plan the next words go where they always go: a command runs, and is no remark about the plan.
#[test]
fn after_a_plan_a_command_is_a_command() {
    let mut person = asked("plan");
    person.press(Code::Escape);
    person.turn_ends();
    person.sent();
    person.waits(1_000);
    person.types("/view verbose");
    person.press(Code::Enter);
    assert_eq!(person.sent(), [], "nothing is sent as an answer: {}", person.screen());
}

/// The work isn't what stops when another agent asks, so there Esc is the no that the row names.
#[test]
fn at_the_question_of_another_agent_it_is_a_no() {
    let mut person = Person::with_agents(1);
    person.asks(Some("a1"), "r1", "make test");
    let screen = person.screen();
    person.waits(600);
    assert!(person.screen().contains("esc no"), "{screen}");
    person.press(Code::Escape);
    let no = Decision::Deny { feedback: None };
    assert_eq!(person.sent(), [Command::Permission { request_id: "r1".into(), decision: no }]);
}

/// Answers that were chosen already aren't lost with one key.
#[test]
fn chosen_answers_need_a_second_one() {
    let mut person = Person::with_agents(0);
    let question = |header: &str| {
        let option = |label: &str| json!({"label": label, "description": ""});
        json!({"question": "Which one?", "header": header, "options": [option("Red"), option("Blue")]})
    };
    let questions = json!([question("Color"), question("Size")]);
    person.sees(None, json!({"type": "question_asked", "request_id": "r1", "questions": questions}));
    person.screen();
    person.waits(600);
    person.screen();
    person.press(Code::Char('1'));
    let screen = person.press(Code::Escape);
    assert!(screen.contains("esc again discard answers"), "{screen}");
    assert_eq!(person.sent(), []);
    person.press(Code::Escape);
    assert_eq!(person.sent(), [Command::Interrupt]);
}
