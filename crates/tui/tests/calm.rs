//! Nothing on the screen moves by itself while somebody reads: not the conversation, and not the rows at the prompt.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use serde_json::json;
use support::*;

/// The row in which these words stand.
fn row_of(screen: &str, words: &str) -> usize {
    screen.lines().position(|row| row.contains(words)).unwrap_or_else(|| panic!("no {words:?} in\n{screen}"))
}

/// A turn that has said more than the window holds.
fn working() -> Person {
    let mut person = Person::new();
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    person.sees(None, message("user", "do it"));
    let rows: String = (0..40).map(|n| format!("- row {n:02}\n")).collect();
    person.sees(None, message("assistant", &rows));
    person.screen();
    person
}

fn starts(person: &mut Person, id: &str) {
    let call = json!({"id": id, "name": "Bash", "arguments": "{}"});
    let access = json!({"kind": "execute", "command": "make it", "cwd": "/work/shop"});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": access, "title": ""}));
}

fn prints(person: &mut Person, id: &str) {
    person.sees(None, json!({"type": "tool_output_delta", "call_id": id, "text": "one\ntwo\nthree\nfour\n"}));
}

fn ends(person: &mut Person, id: &str) {
    let result = json!({"call_id": id, "content": [{"type": "text", "text": "one\ntwo\nthree\nfour"}]});
    person.sees(None, json!({"type": "tool_finished", "call_id": id, "result": result, "duration_ms": 80}));
}

/// 4S6: a command that is over at once is one row more. What it printed came and went, and all above it jumped.
#[test]
fn a_quick_command_is_one_row() {
    let mut person = working();
    let before = row_of(&person.screen(), "row 39");
    starts(&mut person, "a");
    let started = person.screen();
    prints(&mut person, "a");
    assert_eq!(person.screen(), started, "what it prints isn't shown yet");
    ends(&mut person, "a");
    let after = person.screen();
    assert_eq!(row_of(&after, "row 39"), row_of(&started, "row 39"), "{after}");
    assert!(before - row_of(&after, "row 39") <= 2 && !after.contains("three"), "{after}");
}

/// 4S6: one that takes longer shows what it prints. When that is folded away its rows stay empty until something
/// comes, and nothing falls back down.
#[test]
fn what_is_folded_away_lets_nothing_fall() {
    let mut person = working();
    starts(&mut person, "a");
    prints(&mut person, "a");
    person.screen();
    person.waits(1_100);
    let shown = person.screen();
    assert!(shown.contains("four"), "{shown}");
    ends(&mut person, "a");
    let after = person.screen();
    assert!(!after.contains("four"), "{after}");
    assert_eq!(row_of(&after, "row 39"), row_of(&shown, "row 39"), "{after}");
    // The next call goes into the empty rows.
    starts(&mut person, "b");
    let next = person.screen();
    assert_eq!(row_of(&next, "row 39"), row_of(&shown, "row 39"), "{next}");
    // When the work is over nobody waits for more, and the last row stands at the prompt again.
    ends(&mut person, "b");
    person.turn_ends();
    let over = person.screen();
    assert!(row_of(&over, "row 39") >= row_of(&next, "row 39"), "{over}");
}
