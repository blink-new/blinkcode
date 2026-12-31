//! What a person can answer to a question of permission, and what the screen says after it.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_tui::Code;
use serde_json::{Value, json};
use support::*;

fn wants(person: &mut Person, rule: Option<&str>) {
    let call = json!({"id": "c1", "name": "Bash", "arguments": "{\"command\":\"make test\"}"});
    let part = json!({"type": "tool_call", "id": "c1", "name": "Bash", "arguments": call["arguments"]});
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": [part]}}));
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r1", "reason": "no rule", "call": call,
            "access": {"kind": "execute", "command": "make test", "cwd": "/work/shop"}, "suggested_rule": rule}),
    );
}

fn ends(person: &mut Person, by: &str, told: &str) -> String {
    person.sees(None, json!({"type": "permission_resolved", "request_id": "r1", "allowed": false, "by": by}));
    let result: Value =
        json!({"call_id": "c1", "is_error": true, "content": [{"type": "text", "text": told}]});
    person.sees(None, json!({"type": "tool_finished", "call_id": "c1", "result": result, "duration_ms": 0}));
    person.screen()
}

const TOLD: &str = "The person said no to this call, so it was not run.";

/// A no is an answer and no failure. What the model hears about it isn't for the person, what they wrote is.
#[test]
fn a_no_is_quiet() {
    let mut person = Person::new();
    wants(&mut person, None);
    let screen = ends(&mut person, "person", &format!("{TOLD} Don't try the same thing in another way."));
    assert!(screen.contains("declined") && !screen.contains("failed"), "{screen}");
    assert!(!screen.contains("said no") && !screen.contains("another way"), "{screen}");

    let mut person = Person::new();
    wants(&mut person, None);
    let screen = ends(&mut person, "person", &format!("{TOLD} They said: use pnpm for that"));
    assert!(screen.contains("declined") && screen.contains("use pnpm for that"), "{screen}");
    assert!(!screen.contains("said"), "{screen}");

    // Whatever else ends it stays as it was.
    let mut person = Person::new();
    wants(&mut person, None);
    let screen = ends(&mut person, "interrupt", "Interrupted by the user before it ran.");
    assert!(!screen.contains("declined"), "{screen}");
}

/// The answers stand together, and one that lasts says for how long.
#[test]
fn the_answers_stand_together_and_say_how_long_they_last() {
    let mut person = Person::new();
    person.size = (110, 40);
    wants(&mut person, Some("Bash(make test:*)"));
    person.screen();
    person.waits(2_000);
    let screen = person.screen();
    let rows: Vec<&str> = screen.lines().collect();
    let first = rows.iter().position(|row| row.contains("Yes, run it once")).unwrap();
    let lasting = "Yes, and don't ask again for commands that start with make test in this project";
    assert!(rows[first + 1].contains(lasting), "{screen}");
    assert!(rows[first + 2].contains("No") && rows[first + 3].contains("No, and say what"), "{screen}");
    person.press(Code::Escape);
}
