//! What one reads: changes, thoughts, and all of what a call printed, on a page of its own.

mod support;

use blinkcode_tui::Code;
use serde_json::{Value, json};
use support::*;

/// A call of a tool that is over, with what it printed.
fn calls(person: &mut Person, id: &str, name: &str, arguments: Value, output: &str, display: Value) {
    let call = json!({"id": id, "name": name, "arguments": arguments.to_string()});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": ""}));
    let result = json!({"call_id": id, "content": [{"type": "text", "text": output}]});
    let mut end = json!({"type": "tool_finished", "call_id": id, "result": result, "duration_ms": 20});
    if !display.is_null() {
        end["display"] = display;
    }
    person.sees(None, end);
}

/// A new file of so many lines.
fn writes(person: &mut Person, id: &str, file: &str, lines: usize) {
    let added: String = (1..=lines).map(|n| format!("+{file} line {n}\n")).collect();
    let display = json!({"path": file, "diff": format!("@@ -0,0 +1,{lines} @@\n{added}")});
    calls(person, id, "Write", json!({"file_path": file}), "ok", display);
}

/// A thought is on the screen while it is thought. The next step takes its place, and the view with all details
/// still has it.
#[test]
fn a_thought_goes_when_the_next_step_comes() {
    let mut person = Person::with_agents(0);
    person.size = (90, 40);
    let thinks = |person: &mut Person, text: &str| {
        person.sees(None, json!({"type": "reasoning_delta", "text": text}));
        let screen = person.screen();
        assert!(screen.contains("Thinking    ") && screen.contains(text), "{screen}");
    };
    thinks(&mut person, "The bridge is older");
    calls(&mut person, "c1", "Read", json!({"file_path": "map.txt"}), "a road", Value::Null);
    let screen = person.screen();
    assert!(screen.contains("map.txt") && !screen.contains("The bridge is older"), "{screen}");
    thinks(&mut person, "Then over the bridge");
    person.sees(None, json!({"type": "text_delta", "text": "Take the bridge."}));
    let parts = json!([
        {"type": "reasoning", "text": "Then over the bridge"}, {"type": "text", "text": "Take the bridge."}
    ]);
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": parts}}));
    person.turn_ends();
    let screen = person.screen();
    assert!(screen.contains("Take the bridge.") && !screen.contains("Then over"), "{screen}");
    assert!(!screen.contains("Thought"), "{screen}");

    person.types("/view verbose");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("The bridge is older") && screen.contains("Then over the bridge"), "{screen}");
    person.types("/view normal");
    assert!(!person.press(Code::Enter).contains("Then over the bridge"));
}

/// Small changes stay open when their turn is over. A large one is a row then, and `/diff turn` shows it.
#[test]
fn a_small_change_stays_open_after_its_turn() {
    let mut person = Person::with_agents(0);
    person.size = (90, 60);
    writes(&mut person, "c1", "large.txt", 21);
    writes(&mut person, "c2", "small.txt", 20);
    let screen = person.screen();
    assert!(screen.contains("large.txt line 21") && screen.contains("small.txt line 20"), "{screen}");
    person.turn_ends();
    let screen = person.screen();
    assert!(!screen.contains("large.txt line 1"), "{screen}");
    assert!(screen.contains("small.txt line 1") && screen.contains("small.txt line 20"), "{screen}");
}
