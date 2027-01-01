//! A plan and a question of the agent in the conversation: what stays of them, and that waiting for a person is no
//! work.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, PermissionMode};
use blinkcode_tui::{App, Code, Input, Options};
use serde_json::{Value, json};
use support::*;

const PLAN: &str = "# Rename the table\n\n1. Change `a.txt`.\n2. Run the tests.";

/// The agent calls a tool that waits for the person.
fn calls(person: &mut Person, name: &str, arguments: &Value) {
    let call = json!({"id": "c1", "name": name, "arguments": arguments.to_string()});
    let part = json!({"type": "tool_call", "id": "c1", "name": name, "arguments": call["arguments"]});
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": [part]}}));
    let access = json!({"kind": "none"});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": access, "title": name}));
}

fn ends(person: &mut Person, is_error: bool, told: &str) {
    let result = json!({"call_id": "c1", "is_error": is_error, "content": [{"type": "text", "text": told}]});
    person.sees(None, json!({"type": "tool_finished", "call_id": "c1", "result": result, "duration_ms": 0}));
}

/// Each way to end a plan leaves the whole of it in the conversation, with what came of it in one word.
#[test]
fn a_plan_stays_whatever_was_said_to_it() {
    let changed = "# Rename the table\n\n1. Keep the old name.";
    for (approved, now, told, said, shown) in [
        (
            true,
            None,
            "The person approved the plan. Carry it out now, step by step.",
            "approved",
            "2. Run the tests.",
        ),
        (
            true,
            Some(changed),
            "The person changed the plan and approved it.",
            "approved",
            "1. Keep the old name.",
        ),
        (
            false,
            None,
            "The person did not approve the plan. They said: keep the name",
            "not approved",
            "keep the name",
        ),
        (
            false,
            None,
            "The person closed the plan and did not approve it.",
            "not approved",
            "2. Run the tests.",
        ),
    ] {
        let mut person = Person::new();
        person.size = (100, 40);
        person.sees(None, json!({"type": "permission_mode_changed", "mode": "plan"}));
        calls(&mut person, "ExitPlanMode", &json!({"plan": PLAN}));
        person.sees(None, json!({"type": "plan_proposed", "request_id": "p1", "plan": PLAN}));
        let screen = person.screen();
        assert_eq!(screen.matches("Run the tests.").count(), 1, "one time while it waits: {screen}");
        person.sees(
            None,
            json!({"type": "plan_answered", "request_id": "p1", "approved": approved, "plan": now}),
        );
        ends(&mut person, !approved, told);
        let screen = person.screen();
        let row = screen.lines().find(|row| row.contains("Plan ") && row.trim_end().ends_with(said));
        assert!(row.is_some_and(|row| row.contains("Rename the table")), "{said}: {screen}");
        assert!(screen.contains(shown) && screen.contains("1. "), "{shown}: {screen}");
        assert!(!screen.contains("failed") && !screen.contains("The person"), "{screen}");
        assert_eq!(screen.contains("Plan mode is still on"), !approved, "{screen}");

        person.types("/plan");
        person.press(Code::Enter);
        let page = person.screen();
        let title = if approved { "The plan you approved" } else { "The last plan, not approved" };
        assert!(page.contains(title) && page.contains("1. "), "{title}: {page}");
    }
}

/// A call that waits for the person has no clock, and says no time afterwards.
#[test]
fn waiting_for_the_person_is_no_work() {
    let questions = json!([{"question": "Which one?", "header": "Pick", "options": [
        {"label": "A", "description": ""}, {"label": "B", "description": ""}], "multi_select": false}]);
    for (is_answered, told, said) in [
        (true, "Which one?\n→ A", "answered"),
        (false, "The person did not answer the question.", "not answered"),
    ] {
        let mut person = Person::new();
        person.size = (100, 40);
        calls(&mut person, "AskUserQuestion", &json!({"questions": questions}));
        person.sees(None, json!({"type": "question_asked", "request_id": "q1", "questions": questions}));
        person.screen();
        person.waits(90_000);
        let screen = person.screen();
        assert!(!screen.contains("1m 30s"), "{screen}");
        if is_answered {
            person.sees(None, json!({"type": "question_answered", "request_id": "q1", "answers": ["A"]}));
        }
        ends(&mut person, !is_answered, told);
        let screen = person.screen();
        let row = screen.lines().find(|row| row.contains("Ask ")).unwrap_or_default();
        assert!(row.trim_end().ends_with(said) && !screen.contains("failed"), "{said}: {screen}");
    }
}

/// However long the text of a call that runs is and however long it runs, two columns stay free before its time.
#[test]
fn the_time_of_a_call_never_touches_its_text() {
    let command = "cargo test --workspace --all-targets ".repeat(6);
    for (width, waits, clock) in [
        (100, 2_000, "2s"),
        (60, 90_000, "1m 30s"),
        (60, 3_599_000, "59m 59s"),
        (100, 360_000_000, "100h 00m"),
    ] {
        for is_own in [false, true] {
            let mut person = Person::new();
            person.size = (width, 30);
            if is_own {
                person.sees(None, json!({"type": "own_started", "id": "own1", "command": command}));
            } else {
                calls(&mut person, "Bash", &json!({"command": command}));
            }
            person.screen();
            person.waits(waits);
            let screen = person.screen();
            let row = screen.lines().find(|row| row.contains("cargo test")).unwrap().trim_end();
            assert!(
                row.ends_with(&format!("…  {clock}")) || row.ends_with(&format!("   {clock}")),
                "{screen}"
            );
        }
    }
}

/// 4P21: `/plan` begins one where there is none, and with words it plans those. Where plans aren't allowed nothing goes
/// out in another mode.
#[test]
fn plan_begins_a_plan() {
    let plans =
        |sent: &[Command]| matches!(sent[0], Command::SetPermissionMode { mode: PermissionMode::Plan });
    let mut person = Person::new();
    person.types("/plan");
    let screen = person.press(Code::Enter);
    let sent = person.sent();
    assert!(plans(&sent) && sent.len() == 1, "{sent:?}");
    assert!(screen.contains("No plan yet. Plan mode is on"), "{screen}");

    person.types("/plan plan the ");
    person.app.input(Input::Paste("one\ntwo\nthree\n".repeat(20)));
    person.press(Code::Enter);
    let sent = person.sent();
    assert!(plans(&sent) && sent.len() == 2, "{sent:?}");
    let Command::Prompt { parts } = &sent[1] else { panic!("{sent:?}") };
    let text = serde_json::to_string(parts).unwrap();
    assert!(text.contains("\"plan the ") && text.contains("three") && !text.contains("/plan"), "{text}");

    let forbidden_modes = vec![PermissionMode::Plan];
    person.app = App::new(Options { forbidden_modes, ..Options::default() });
    person.types("/plan the move");
    let screen = person.press(Code::Enter);
    assert!(person.sent().is_empty());
    assert!(screen.contains("This mode is blocked") && screen.contains("/plan the move"), "{screen}");
}
