//! Nothing on the screen moves by itself while somebody reads: not the conversation, and not the rows at the prompt.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_tui::Code;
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

fn thinks(person: &mut Person, text: &str) -> String {
    person.sees(None, json!({"type": "reasoning_delta", "text": text}));
    person.screen()
}

/// The row that says what goes on.
fn now(screen: &str) -> String {
    let row = screen.lines().find(|row| row.contains("esc stop"));
    row.unwrap_or_else(|| panic!("nothing says what goes on\n{screen}")).trim().to_owned()
}

/// 4S5: a thought comes in pieces, several sentences in a second. One that is finished stands there until it can have
/// been read, and half a word never does.
#[test]
fn a_thought_can_be_read() {
    let mut person = working();
    person.size = (120, 24);
    let mut said = Vec::new();
    for piece in "The user asks for two lines. And. Read the file first. Then change both of them. Be "
        .split_inclusive(' ')
    {
        let row = now(&thinks(&mut person, piece));
        said.push(row.split_once("esc stop").unwrap().1.trim().to_owned());
        person.waits(50);
    }
    said.dedup();
    assert_eq!(said, ["", "The user asks for two lines."]);
    person.waits(2_000);
    assert!(person.screen().contains("esc stop    Then change both of them."), "{}", person.screen());
}

/// 4S8: what is said in passing covers neither what goes on nor how to stop it, and moves nothing.
#[test]
fn a_message_covers_nothing_while_it_works() {
    for size in [(120, 36), (80, 24), (80, 20)] {
        let mut person = working();
        person.size = size;
        let before = person.screen();
        person.app.say("Copied the selection");
        let screen = person.screen();
        assert!(screen.contains("Copied the selection"), "{screen}");
        assert_eq!(now(&screen), now(&before), "{screen}");
        assert_eq!(row_of(&screen, "row 39"), row_of(&before, "row 39"), "{screen}");
        person.waits(9_000);
        assert!(!person.screen().contains("Copied"), "{}", person.screen());
    }
}

/// 4S4: three changes in one step are three questions. Between two of them the prompt and the conversation came back
/// for a few frames.
#[test]
fn one_question_follows_the_other_in_its_place() {
    let mut person = Person::new();
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    person.sees(None, message("user", "do it"));
    let call = |id: &str| json!({"type": "tool_call", "id": id, "name": "Bash", "arguments": "{}"});
    let parts = [call("r1"), call("r2"), call("r3")];
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": parts}}));
    let asks = |person: &mut Person, id: &str| {
        person.asks(None, id, &format!("make {id}"));
        person.screen();
        person.waits(600);
        person.screen()
    };
    for (id, has_more) in [("r1", true), ("r2", true), ("r3", false)] {
        let asked = asks(&mut person, id);
        let place = row_of(&asked, &format!("make {id}"));
        let after = person.press(Code::Char('1'));
        assert_eq!(person.sent(), allowed(id));
        assert_eq!(after.contains("Say more while it works"), !has_more, "{id}\n{after}");
        if has_more {
            assert_eq!(row_of(&after, &format!("make {id}")), place, "{after}");
            assert!(!after.contains("enter choose"), "it takes no answer any more\n{after}");
            // Somebody who was quicker than the question hasn't read it, and wrote nothing.
            person.press(Code::Char('1'));
            assert_eq!(person.sent(), []);
        }
        person.sees(
            None,
            json!({"type": "permission_resolved", "request_id": id, "allowed": true, "by": "person"}),
        );
        starts(&mut person, id);
    }

    // The rest of the calls may need no question. Then the prompt is there again after a moment.
    let mut person = Person::new();
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    let parts = [call("r1"), call("r2")];
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": parts}}));
    asks(&mut person, "r1");
    person.press(Code::Char('1'));
    person.waits(300);
    assert!(person.screen().contains("Say more while it works"), "{}", person.screen());
}

/// 4S7: in the window most terminals begin with, the conversation has all but six rows, as it has in one that is a
/// row lower.
#[test]
fn a_usual_window_is_for_the_conversation() {
    for rows in [23, 24, 29] {
        let mut person = working();
        person.size = (80, rows);
        person.turn_ends();
        let screen = person.screen();
        let said = screen.lines().filter(|row| row.contains("• row")).count();
        // The row of the turn that is over belongs to the conversation as well, with the one above it.
        assert!(said + 2 >= rows - 6, "{said} of {rows}\n{screen}");
    }
}

/// 4P26: `/compact` between two prompts says what it does, for how long, and how to stop it.
#[test]
fn a_summary_between_two_prompts_is_seen_and_stopped() {
    let begins = || {
        let mut person = Person::with_agents(0);
        person.size = (80, 24);
        person.turn_ends();
        person.types("/compact");
        person.press(Code::Enter);
        person.sent();
        person.sees(None, json!({"type": "compaction_started"}));
        person.waits(3_000);
        person
    };
    let mut person = begins();
    let screen = person.screen();
    assert!(screen.contains("Summarising the conversation    3s") && screen.contains("esc stop"), "{screen}");
    person.sees(
        None,
        json!({"type": "compacted", "before_tokens": 9_000, "after_tokens": 900, "summary": "x"}),
    );
    assert!(!person.screen().contains("Summarising"), "{}", person.screen());

    let mut person = begins();
    let screen = person.press(Code::Escape);
    assert!(!screen.contains("Summarising") && screen.contains("The conversation is as it was"), "{screen}");
    assert!(matches!(&person.sent()[..], [blinkcode_protocol::Command::Interrupt]));
}

/// What the model sends with a wrong form and sends again is between it and us: one quiet row while it tries, and none
/// once the question is there. Only when it gives up something has failed.
#[test]
fn a_call_that_the_model_corrects_is_no_failure() {
    let wrong = "AskUserQuestion was not run: `questions[0].options` is missing.";
    let sends = |person: &mut Person, id: &str, name: &str| {
        let call = json!({"type": "tool_call", "id": id, "name": name, "arguments": "{}"});
        person
            .sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": [call]}}));
        let content = json!([{"type": "text", "text": wrong}]);
        let result = json!({"call_id": id, "content": content, "is_error": true});
        let display = json!({"never_ran": true});
        person.sees(None, json!({"type": "tool_finished", "call_id": id, "result": result, "duration_ms": 0, "display": display}));
    };
    let tries = || {
        let mut person = Person::with_agents(0);
        person.size = (100, 30);
        (1..=7).for_each(|n| sends(&mut person, &format!("c{n}"), "AskUserQuestion"));
        person
    };
    let mut person = tries();
    let screen = person.screen();
    assert_eq!(screen.matches("asking again").count(), 1, "{screen}");
    assert!(!screen.contains("failed") && !screen.contains("options"), "{screen}");

    // The next one is right.
    let call = json!({"id": "c8", "name": "AskUserQuestion", "arguments": "{}"});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": ""}));
    assert!(!person.screen().contains("asking again"), "{}", person.screen());

    // It gives up.
    let mut person = tries();
    person.turn_ends();
    let screen = person.screen();
    assert!(screen.contains("The question") && screen.contains("couldn't be asked"), "{screen}");
    assert!(!screen.contains("options") && !screen.contains("asking again"), "{screen}");

    // The person stops it, and knows that themselves.
    let mut person = tries();
    person.sees(
        None,
        json!({"type": "turn_finished", "turn": 1, "outcome": "interrupted", "duration_ms": 9_000}),
    );
    assert!(!person.screen().contains("couldn't be asked"), "{}", person.screen());

    // Another tool, and one that there isn't.
    let mut person = Person::with_agents(0);
    person.size = (100, 30);
    sends(&mut person, "e", "Edit");
    sends(&mut person, "s", "str_replace_editor");
    assert_eq!(person.screen().matches("trying again").count(), 2, "{}", person.screen());
    let call = json!({"id": "r", "name": "Read", "arguments": "{\"file_path\": \"a.rs\"}"});
    let access = json!({"kind": "read", "paths": ["a.rs"]});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": access, "title": "a.rs"}));
    assert_eq!(person.screen().matches("trying again").count(), 1, "{}", person.screen());
    person.turn_ends();
    assert_eq!(person.screen().matches("couldn't be run").count(), 1, "{}", person.screen());
}
