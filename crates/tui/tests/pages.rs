//! Commands that only show something open a page over the conversation, and nothing of it stays.

#![allow(clippy::unwrap_used, reason = "a test that can't read its own servers should fail")]

mod support;

use blinkcode_protocol::{Command, Effort};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Input};
use serde_json::json;
use support::*;

fn run(person: &mut Person, command: &str) -> String {
    person.types(command);
    person.press(Code::Enter)
}

/// Esc goes back to exactly where one was: the place in the conversation, and what is written.
#[test]
fn a_page_leaves_nothing_behind() {
    let mut person = Person::with_agents(0);
    for n in 0..60 {
        person.sees(None, message("assistant", &format!("line {n} of the answer")));
    }
    person.turn_ends();
    person.screen();
    person.press(Code::PageUp);
    let before = person.press(Code::PageUp);
    let help = run(&mut person, "/help");
    assert!(help.contains("Help") && help.contains("esc back") && !help.contains("of the answer"), "{help}");
    // It is higher than the window, and its end can be read.
    assert!(help.contains("more ↓"), "{help}");
    let end = person.press(Code::End);
    assert!(end.contains("/exit") && !end.contains("more ↓"), "{end}");
    let after = person.press(Code::Escape);
    assert_eq!(after, before);
    assert_eq!(person.sent(), []);
}

/// While the agent works Esc closes the page and stops nothing. What the agent says meanwhile is there then.
#[test]
fn esc_on_a_page_does_not_stop_the_work() {
    let mut person = Person::with_agents(0);
    run(&mut person, "/help");
    let page = run(&mut person, "/usage");
    assert!(page.contains("in this session"), "{page}");
    person.sees(None, json!({"type": "text_delta", "text": "Meanwhile I found it."}));
    assert!(!person.screen().contains("Meanwhile"));
    let back = person.press(Code::Escape);
    assert!(back.contains("Meanwhile I found it.") && back.contains("esc to stop"), "{back}");
    assert_eq!(person.sent(), []);
    person.press(Code::Escape);
    assert_eq!(person.sent(), [Command::Interrupt]);
}

/// A question of the agent goes before the page, and afterwards the page is there again.
#[test]
fn a_question_goes_before_a_page() {
    let mut person = Person::with_agents(0);
    run(&mut person, "/usage");
    person.asks(None, "p", "make");
    let screen = person.screen();
    assert!(screen.contains("Run this command?") && !screen.contains("in this session"), "{screen}");
    person.waits(2_000);
    person.press(Code::Enter);
    assert_eq!(person.sent(), allowed("p"));
    assert!(person.screen().contains("in this session"));
}

/// Whoever begins to type goes on in the prompt, and a paste does too.
#[test]
fn typing_goes_on_in_the_prompt() {
    let mut person = Person::with_agents(0);
    run(&mut person, "/help");
    let screen = person.types("go on");
    assert!(screen.marks("go on") && !screen.contains("esc back"), "{screen}");
    person.ctrl('u');
    run(&mut person, "/help");
    person.app.input(Input::Paste("a line".into()));
    assert!(person.screen().marks("a line"));
}

#[test]
fn it_can_be_read_in_every_window() {
    for size in [(200, 60), (80, 24), (60, 24), (40, 12), (20, 6), (10, 3), (3, 2), (1, 1)] {
        let mut person = Person::with_agents(0);
        person.size = size;
        let mut seen = run(&mut person, "/help");
        for _ in 0..400 {
            seen.push_str(&person.press(Code::Down));
        }
        assert!(size.0 < 20 || size.1 < 3 || seen.contains("/exit"), "{size:?}");
        assert!(!person.press(Code::Escape).contains("esc back"));
    }
}

/// Changed files: Enter opens one and closes it again, after it could be read.
#[test]
fn a_file_on_the_page_of_changes_opens_and_closes() {
    let mut person = Person::with_agents(0);
    let line = |n: usize| format!("-old {n}\n+new {n}\n");
    let file = |name: &str| {
        let lines: String = (0..40).map(line).collect();
        format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -1,40 +1,40 @@\n{lines}")
    };
    person.app.show_changes(&blinkcode_tui::Since::Commit, Ok(file("a.txt") + &file("b.txt")));
    let page = person.screen();
    assert!(page.marks("Edit        a.txt") && page.contains("b.txt") && !page.contains("new 3"), "{page}");
    person.press(Code::Down);
    person.waits(1_000);
    person.screen();
    let open = person.press(Code::Enter);
    assert!(open.contains("new 3") && open.marks("Edit        b.txt"), "{open}");
    person.waits(1_000);
    person.screen();
    assert!(!person.press(Code::Enter).contains("new 3"));
    assert!(!person.press(Code::Escape).contains("a.txt"));
}

/// What other tools have, with the whole of every command, before anything of it runs here.
fn other(name: &str, target: &str, is_ticked: bool, problem: Option<&str>) -> serde_json::Value {
    json!({"name": name, "from": ["Claude Code", "Codex"], "target": target, "is_ticked": is_ticked,
        "problem": problem})
}

fn more(found: &[serde_json::Value]) -> blinkcode_tui::MoreServers {
    serde_json::from_value(json!({ "found": found })).unwrap()
}

fn here(names: &[&str]) -> Vec<blinkcode_tui::Server> {
    let one = |name: &&str| json!({"name": name, "scope": "yours", "target": "run it", "state": "ready"});
    serde_json::from_value(names.iter().map(one).collect()).unwrap()
}

fn added(person: &mut Person) -> Vec<String> {
    let orders = person.app.take_effects().into_iter().filter_map(|effect| match effect {
        blinkcode_tui::Effect::AddServers(which) => Some(which),
        _ => None,
    });
    orders.flatten().map(|server| server.name).collect()
}

/// `/mcp` opens at once, also without a server. Those of other tools come a moment later: one key ticks them
/// all, Enter adds the ticked ones, and one with a problem is never among them.
#[test]
fn the_servers_of_other_tools_are_added_with_two_keys() {
    let mut person = Person::new();
    let page = run(&mut person, "/mcp");
    assert!(page.contains("Servers") && page.contains("esc back"), "{page}");
    let command = "npx -y @example/files --root /srv/a/long/folder --and /another/one --read-only";
    person.app.set_more_servers(more(&[
        other("web", "https://a.example/mcp", true, None),
        other("files", command, false, None),
        other("broken", "", false, Some("It names no program")),
    ]));
    let page = person.screen();
    assert!(page.contains("Found in Claude Code and Codex"), "{page}");
    assert!(page.contains("a tick all") && !page.contains("enter add"), "it was not read yet: {page}");
    person.waits(1_000);
    assert!(person.screen().contains("enter add 1"), "{}", person.screen());
    let page = person.press(Code::Char('a'));
    let whole: String = page.split_whitespace().collect();
    assert!(page.contains("enter add 2") && whole.contains(&command.replace(' ', "")), "to be read: {page}");
    person.waits(1_000);
    person.press(Code::Enter);
    assert_eq!(added(&mut person), ["web", "files"]);
    // A second Enter adds nothing twice.
    person.waits(1_000);
    person.press(Code::Enter);
    assert_eq!(added(&mut person), [""; 0]);
    person.app.servers_said(Ok("Added web, files. Their keys are in the system keychain".into()));
    person.app.set_servers(here(&["files", "web"]));
    person.app.set_more_servers(more(&[other("broken", "", false, Some("It names no program"))]));
    let page = person.screen();
    assert!(page.contains("Their keys are in the system keychain") && page.contains("starts when used"));
    assert!(page.marks("files"), "the first one: {page}");
    assert_eq!(person.press(Code::Escape).lines().filter(|row| row.contains("keychain")).count(), 0);
    assert_eq!(person.sent(), []);
}

/// With servers here the mark stands on the first of them, where Enter opens it. After `a` it adds.
#[test]
fn a_and_enter_add_them_from_anywhere() {
    let mut person = Person::new();
    person.app.set_servers(here(&["one", "two"]));
    run(&mut person, "/mcp");
    person.app.set_more_servers(more(&[
        other("broken", "", false, Some("It names no program")),
        other("files", "npx files", false, None),
    ]));
    assert!(person.screen().contains("1 more to add"), "{}", person.screen());
    person.waits(1_000);
    assert!(person.press(Code::Char('a')).contains("enter add 1"), "{}", person.screen());
    person.waits(1_000);
    let page = person.press(Code::Enter);
    assert!(page.contains("Adding 1…"), "{page}");
    assert_eq!(added(&mut person), ["files"]);
}

/// Servers come and go while somebody looks: the mark stays on the same one. When that one is gone, an Enter
/// that was meant for it does nothing.
#[test]
fn the_mark_stays_on_the_same_server() {
    let mut person = Person::new();
    person.app.set_servers(here(&["one", "two"]));
    run(&mut person, "/mcp");
    person.app.set_more_servers(more(&[other("web", "https://a.example/mcp", false, None)]));
    person.press(Code::Down);
    assert!(person.press(Code::Down).marks("○ web"), "{}", person.screen());
    person.app.set_servers(here(&["one", "two", "three"]));
    assert!(person.screen().marks("○ web"), "{}", person.screen());
    person.press(Code::Up);
    assert!(person.screen().marks("three"), "{}", person.screen());
    person.waits(1_000);
    person.app.set_servers(here(&["one", "two"]));
    person.press(Code::Enter);
    assert!(!person.screen().contains("Start it again"), "{}", person.screen());
}

/// A server opens over the page, and Esc goes back to it.
#[test]
fn a_server_opens_over_the_page() {
    let mut person = Person::new();
    person.app.set_servers(here(&["one", "two"]));
    run(&mut person, "/mcp");
    person.press(Code::Down);
    person.waits(1_000);
    person.press(Code::Enter);
    assert!(person.screen().contains("Start it again"), "{}", person.screen());
    person.waits(1_000);
    let page = person.press(Code::Escape);
    assert!(page.marks("two") && page.contains("esc back"), "{page}");
    let after = person.press(Code::Escape);
    assert!(!after.contains("starts when used"), "{after}");
}

/// A name can have letters of two cells and signs of three bytes, and is cut between two of them at any width.
#[test]
fn the_page_of_models_takes_any_name_at_any_width() {
    use blinkcode_tui::{Choice, Model, Price};
    let model = Model {
        name: "模型 “Größe” · 三".into(),
        id: "a/big".into(),
        window: Some(1_000_000),
        price: Some(Price { read: 1.0, cached: 0.1, written: 4.0 }),
        about: "“sieht Bilder” · 看图片".into(),
        host: "模型.example".into(),
        efforts: vec![Effort::Off, Effort::Low, Effort::High],
        ..Model::default()
    };
    let mut person = Person::new();
    person
        .app
        .set_models(vec![Choice { value: "a/big".into(), model: Some(model), ..Choice::default() }], false);
    person.types("/model ");
    for cols in 1..130 {
        person.size = (cols, 40);
        person.screen();
    }
}
