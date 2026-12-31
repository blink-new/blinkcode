//! The list of the agents, and what stands there about them.

mod support;

use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::Code;
use serde_json::json;
use support::*;

const REPORT: &str = "Agent a1 is done. It made 1 tool call.\n\n<agent-report id=\"a1\">\nThe parser is fine.\n\
                      Nothing to repair.\n</agent-report>\n\nTo ask it more, call Task with `resume` set to a1. It \
                      remembers its work.";

fn ends(person: &mut Person, id: &str, summary: &str) {
    person.sees(
        None,
        json!({"type": "agent_finished", "id": id, "ok": true, "summary": summary, "cut_off": false}),
    );
}

/// What narrows the list down says so, and Esc leaves the list whatever was typed.
#[test]
fn the_list_of_agents_does_not_look_like_the_prompt() {
    let mut person = Person::with_agents(5);
    let list = person.ctrl('t');
    assert!(list.contains("type to filter") && !list.contains("›"), "{list}");
    assert!(list.contains("esc back") && !list.contains("esc to stop"), "{list}");
    let filtered = person.types("part 3");
    assert!(filtered.contains("Filter  part 3") && filtered.contains("agent 3"), "{filtered}");
    assert!(!filtered.contains("agent 4") && !filtered.contains("›"), "{filtered}");
    let back = person.press(Code::Escape);
    assert!(!back.contains("part 3 of the work") && back.contains("Say more while it works"), "{back}");
    // A command goes to where commands are written.
    person.ctrl('t');
    assert!(person.types("/copy").marks("/copy"));
}

/// Our own marks never show, one agent stands there once, and what is done can't be stopped.
#[test]
fn an_agent_that_is_done_shows_its_report_once_and_none_of_our_marks() {
    let mut person = Person::with_agents(1);
    person.size = (110, 36);
    person.sees(Some("a1"), message("assistant", "The parser is fine.\nNothing to repair."));
    let at_work = person.ctrl('t');
    assert!(at_work.contains("ctrl+x stop this agent"), "{at_work}");
    ends(&mut person, "a1", REPORT);
    let done = person.screen();
    assert_eq!(done.matches("agent 1").count(), 1, "{done}");
    assert_eq!(done.matches("The parser is fine.").count(), 1, "{done}");
    assert!(!done.contains("ctrl+x") && !done.contains("select"), "{done}");
    person.press(Code::Escape);

    let call = json!({"id": "t1", "name": "Task", "arguments": r#"{"description":"look at the parser"}"#});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": ""}));
    let result = json!({"call_id": "t1", "content": [{"type": "text", "text": REPORT}]});
    person.sees(None, json!({"type": "tool_finished", "call_id": "t1", "result": result, "duration_ms": 20}));
    person.sees(None, message("user", &format!("<program-note>\n{REPORT}\n</program-note>")));
    let page = person.ctrl('o');
    assert!(page.contains("Agent look at the parser") && page.contains("Nothing to repair."), "{page}");
    person.press(Code::Escape);
    person.types("/view verbose");
    let all = person.press(Code::Enter);
    for ours in ["agent-report", "call Task", "program-note"] {
        assert!(
            !page.contains(ours) && !done.contains(ours) && !all.contains("agent-report"),
            "{ours}: {page}{all}"
        );
    }
}

/// Two of them stand side by side with what each says.
#[test]
fn two_agents_say_what_they_do_beside_each_other() {
    let mut person = Person::with_agents(2);
    person.size = (110, 36);
    ends(&mut person, "a1", REPORT);
    let screen = person.ctrl('t');
    assert!(screen.contains("The parser is fine. Nothing to repair."), "{screen}");
    assert!(screen.contains("← → select"), "{screen}");
    // Only one that is at work can be stopped.
    assert!(person.press(Code::Left).contains("Nothing to repair.") && !person.screen().contains("ctrl+x"));
    assert!(person.press(Code::Right).contains("ctrl+x stop this agent"));
}

/// `/agents` names the person's own kinds first, and it does so before any has worked.
#[test]
fn the_kinds_of_agents_are_on_a_page() {
    let mut person = Person::new();
    person.types("/agents");
    person.press(Code::Enter);
    let kinds = |names: &[&str]| -> Vec<(String, String)> {
        names.iter().map(|name| ((*name).to_owned(), format!("What {name} is for."))).collect()
    };
    person.app.show_kinds(&kinds(&["critic"]), &kinds(&["general", "plan"]));
    let page = person.screen();
    let place = |words: &str| page.find(words).unwrap_or_else(|| panic!("{words} is missing: {page}"));
    assert!(
        place("Yours") < place("What critic is for.") && place("critic") < place("Always there"),
        "{page}"
    );
    assert!(page.contains("general") && !page.contains("have worked"), "{page}");
}
