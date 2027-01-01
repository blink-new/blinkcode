//! The list of the agents, and what stands there about them.

mod support;

use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{AgentOf, AgentRow, Choice, Code, Effect, Model};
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
    assert!(list.contains("esc back") && !list.contains("esc stop"), "{list}");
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
    assert!(screen.contains("← → move"), "{screen}");
    // Only one that is at work can be stopped.
    assert!(person.press(Code::Left).contains("Nothing to repair.") && !person.screen().contains("ctrl+x"));
    assert!(person.press(Code::Right).contains("ctrl+x stop this agent"));
}

fn agent(name: &str, whose: AgentOf) -> AgentRow {
    AgentRow { name: name.into(), about: format!("What {name} is for."), whose, ..AgentRow::default() }
}

fn on_their_page(rows: Vec<AgentRow>) -> Person {
    let mut person = Person::new();
    person.size = (100, 40);
    person.types("/agents");
    person.press(Code::Enter);
    person.app.show_kinds(rows);
    person.screen();
    // It has to be read before Enter does something to it.
    person.waits(1_000);
    person
}

/// `/agents` names the person's own first, and it does so before any has worked.
#[test]
fn the_agents_are_on_a_page_by_whose_they_are() {
    let mut person = on_their_page(vec![
        agent("plan", AgentOf::BuiltIn),
        agent("auditor", AgentOf::Company),
        agent("linter", AgentOf::Plugin("tidy".into())),
        agent("tester", AgentOf::Project),
        agent("critic", AgentOf::Mine),
    ]);
    let page = person.screen();
    let place = |words: &str| page.find(words).unwrap_or_else(|| panic!("{words} is missing: {page}"));
    let order = ["Yours", "critic", "This project's", "tester", "Of the plugin tidy", "linter"];
    let order = [&order[..], &["Your company's", "auditor", "Built-in", "What plan is for."]].concat();
    assert!(order.iter().map(|words| place(words)).is_sorted(), "{page}");
    assert!(!page.contains("worked") && !page.contains("makes one of your own"), "{page}");
}

/// Enter shows one of them whole, and Esc leads back to its row before it closes the page.
#[test]
fn one_agent_is_shown_whole() {
    let critic = AgentRow {
        file: Some("~/.claude/agents/critic.md".into()),
        tools: Some(vec!["Read".into(), "Grep".into()]),
        model: Some("deep/flash-4".into()),
        more: vec![("Steps".into(), "at most 5".into())],
        hides: vec!["~/.agents/agents/critic.md".into()],
        prompt: "Find the faults.\nSay where \u{1b}[31mthey are.".into(),
        ..agent("critic", AgentOf::Mine)
    };
    let mut person = on_their_page(vec![agent("another", AgentOf::Mine), critic]);
    person.press(Code::Down);
    let whole = person.press(Code::Enter);
    let facts = ["Read, Grep", "deep/flash-4", "at most 5", "~/.claude/agents/critic.md", "~/.agents/agents"];
    for words in facts.into_iter().chain(["Find the faults.", "they are."]) {
        assert!(whole.contains(words), "{words}: {whole}");
    }
    assert!(!whole.contains("another") && !whole.contains('\u{1b}'), "{whole}");
    let list = person.press(Code::Escape);
    assert!(list.contains("What another is for.") && !list.contains("Find the faults."), "{list}");
    person.waits(1_000);
    assert!(person.press(Code::Enter).contains("Find the faults."), "Esc came back to another row");
    person.press(Code::Escape);
    let closed = person.press(Code::Escape);
    assert!(!closed.contains("What another is for."), "{closed}");
}

/// A project's agent with the name of one of ours waits for a yes, and ours counts until then. Each opens as itself.
#[test]
fn two_agents_of_one_name_are_two() {
    let held = AgentRow { prompt: "From the project.".into(), ..agent("explore", AgentOf::Project) };
    let ours = AgentRow { prompt: "From the program.".into(), ..agent("explore", AgentOf::BuiltIn) };
    let mut person = on_their_page(vec![ours, held]);
    person.press(Code::Down);
    person.waits(1_000);
    let whole = person.press(Code::Enter);
    assert!(whole.contains("From the program.") && !whole.contains("From the project."), "{whole}");
}

/// What can't be started says why in the list, and somebody without an agent of their own learns where one goes.
#[test]
fn an_agent_that_cannot_start_says_why() {
    let held = AgentRow { problem: Some("off until trusted".into()), ..agent("auditor", AgentOf::Company) };
    let page = on_their_page(vec![held, agent("plan", AgentOf::BuiltIn)]).screen();
    assert!(row_with(&page, "auditor").contains("off until trusted"), "{page}");
    assert!(page.contains(".claude/agents") && page.contains("makes one of your own"), "{page}");
}

/// An agent of this kind begins, for a call that is about `name`.
fn begins(person: &mut Person, id: &str, name: &str, kind: &str) {
    let arguments = json!({"description": name, "subagent_type": kind}).to_string();
    let call = json!({"id": format!("call-{id}"), "name": "Task", "arguments": arguments});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": ""}));
    person.sees(
        None,
        json!({"type": "agent_started", "id": id, "name": name, "model": "deep/flash-4", "task": name, "kind": kind}),
    );
}

fn row_with(screen: &str, words: &str) -> String {
    let row = screen.lines().find(|row| row.contains(words));
    row.unwrap_or_else(|| panic!("{words:?} is not on\n{screen}")).trim_end().to_owned()
}

/// 2C10: the row of a call and the list say which agent it is, and which model did the work.
#[test]
fn everybody_sees_which_agent_and_which_model_worked() {
    let mut person = Person::with_agents(0);
    person.size = (110, 36);
    begins(&mut person, "a1", "read the parser", "critic");
    begins(&mut person, "a2", "read the parser", "explore");
    let screen = person.screen();
    let rows: Vec<&str> = screen.lines().filter(|row| row.contains("read the parser")).collect();
    assert!(rows[0].contains("critic · flash-4  ") && rows[1].contains("explore · flash-4  "), "{screen}");
    let columns = person.ctrl('t');
    assert!(columns.contains("critic · flash-4") && columns.contains("explore · flash-4"), "{columns}");

    // A model gets its name as soon as somebody knows it. In a narrow window the kind matters more.
    person.press(Code::Escape);
    let model = Model { id: "deep/flash-4".into(), name: "Flash 4 Turbo".into(), ..Model::default() };
    person.app.set_models(vec![Choice { model: Some(model), ..Choice::default() }], false);
    assert!(row_with(&person.screen(), "critic").contains("critic · Flash 4 Turbo"));
    person.size = (56, 30);
    let narrow = person.screen();
    assert!(row_with(&narrow, "critic").contains("read the parser") && !narrow.contains("Turbo"), "{narrow}");

    // Many are a list, and nobody reads the name of the kind twice.
    person.size = (110, 36);
    (3..6).for_each(|n| begins(&mut person, &format!("a{n}"), "explore", "explore"));
    let list = person.ctrl('t');
    assert!(row_with(&list, "critic").contains("critic · Flash 4 Turbo"), "{list}");
    assert!(!list.contains("explore · Flash 4 Turbo  explore") && list.contains("explore 3"), "{list}");
}

/// The same in the conversation of an agent that starts another one, and when the models get their names later.
#[test]
fn an_agent_says_who_works_for_it() {
    let mut person = Person::with_agents(0);
    person.size = (110, 36);
    begins(&mut person, "a1", "read the parser", "critic");
    let arguments = json!({"description": "find the tests"}).to_string();
    let call = json!({"id": "deep", "name": "Task", "arguments": arguments});
    let access = json!({"kind": "none"});
    person.sees(Some("a1"), json!({"type": "tool_started", "call": call, "access": access, "title": ""}));
    person.sees(
        Some("a1"),
        json!({"type": "agent_started", "id": "a2", "name": "find the tests", "model": "deep/flash-4",
            "task": "Find them.", "kind": "explore"}),
    );
    assert!(!person.screen().contains("explore"), "it is the business of the other one");
    person.ctrl('t');
    person.press(Code::Enter);
    let inside = person.screen();
    assert!(row_with(&inside, "find the tests").contains("explore · flash-4"), "{inside}");
    let model = Model { id: "deep/flash-4".into(), name: "Flash 4 Turbo".into(), ..Model::default() };
    person.app.set_models(vec![Choice { model: Some(model), ..Choice::default() }], false);
    let inside = person.screen();
    assert!(row_with(&inside, "find the tests").contains("explore · Flash 4 Turbo"), "{inside}");
    person.press(Code::Escape);
    let main = person.screen();
    assert!(row_with(&main, "critic").contains("critic · Flash 4 Turbo"), "{main}");
}

/// 2C10: `@` offers the person's own agents before the files, and ours to whoever types their name.
#[test]
fn an_agent_is_named_like_a_file() {
    let mut person = Person::with_agents(0);
    let kind = |name: &str, about: &str| (name.to_owned(), about.to_owned());
    let own = ["reviewer", "designer", "planner", "tester", "ui-critic", "docs"]
        .map(|name| kind(name, "Does it well. Use it often.\nWith care."));
    person.app.set_kinds([own.to_vec(), vec![kind("explore", "Finds things.")]]);
    let offers = |person: &mut Person, words: &str, files: &[&str]| {
        person.app.take_effects();
        person.types(words);
        let asked = person.app.take_effects().into_iter().rev().find_map(|effect| match effect {
            Effect::FindFiles { asked, .. } => Some(asked),
            _ => None,
        });
        person.app.found(asked.unwrap_or_default(), files.iter().map(ToString::to_string).collect(), true);
        person.screen()
    };
    let list = offers(&mut person, "@", &["src/main.rs", "README.md"]);
    let at = |list: &str, words: &str| list.lines().position(|row| row.contains(words));
    assert!(at(&list, "reviewer") < at(&list, "src/main.rs") && at(&list, "reviewer").is_some(), "{list}");
    assert!(list.contains("agent   Does it well") && !list.contains("Use it often"), "{list}");
    assert!(!list.contains("tester") && !list.contains("explore"), "a few are enough: {list}");

    let list = offers(&mut person, "te", &["src/test.rs"]);
    assert!(list.contains("tester") && !list.contains("designer"), "{list}");
    person.press(Code::Tab);
    assert!(person.screen().contains("@tester") && !person.screen().contains("Does it well"));
    assert!(offers(&mut person, "@exp", &["src/export.rs"]).contains("Finds things"));
    // `@` mostly means a file, so only a name that begins like that stands before them.
    person.press(Code::Escape);
    let list = offers(&mut person, " @cri", &["src/critical.rs"]);
    assert!(at(&list, "src/critical.rs") < at(&list, "ui-critic") && list.contains("ui-critic"), "{list}");
    // What a name means that a file or a folder has, too, is not the agent.
    for (name, file) in [("reviewer", "reviewer"), ("docs", "docs/")] {
        person.press(Code::Escape);
        let list = offers(&mut person, &format!(" @{name}"), &[file]);
        assert!(list.contains(file) && !list.contains("Does it well"), "{list}");
    }
}
