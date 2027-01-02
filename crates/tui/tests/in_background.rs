//! Commands that go on in the background: somebody sees what runs, for how long and what it says, looks at one and
//! stops it.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::Command;
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect, End};
use serde_json::json;
use support::*;

const SERVER: &str = "npm run dev -- --port 5173";

fn starts(person: &mut Person, agent: Option<&str>, id: &str, title: &str) {
    person.sees(agent, json!({"type": "background_started", "id": id, "title": title}));
    let display = json!({"kind": "command", "shell_id": id, "file": format!("/data/{id}.log"), "words": "", "notes": 0});
    let result = json!({"call_id": format!("c-{id}"), "content": [{"type": "text", "text": "It runs."}]});
    let finished = json!({"type": "tool_finished", "call_id": format!("c-{id}"), "result": result,
        "duration_ms": 1_000, "display": display});
    person.sees(agent, finished);
}

/// By itself with this code, or stopped when there is none.
fn ends(person: &mut Person, id: &str, code: &str) {
    let mut event = json!({"type": "background_finished", "id": id, "note": ""});
    if let Ok(code) = code.parse::<i32>() {
        // Words for the model. What the screen says comes from the code.
        event["note"] = json!(format!("{id} ({SERVER}) is over. Its last lines:\nended with exit code 7 "));
        event["code"] = json!(code);
    }
    person.sees(None, event);
}

/// What the screen wants to read now, each with what its file has.
fn reads(person: &mut Person, text: &str) -> Vec<(String, String)> {
    let files = |effect| if let Effect::ReadEnds { files, .. } = effect { Some(files) } else { None };
    let asked: Vec<(String, String)> =
        person.app.take_effects().into_iter().filter_map(files).flatten().collect();
    if !asked.is_empty() {
        let end = |id: &String| (id.clone(), Ok(End { text: text.to_owned(), is_all: true }));
        person.app.ends_are_read(asked.iter().map(|(id, _)| end(id)).collect());
    }
    asked
}

fn stops(person: &mut Person) -> Vec<String> {
    let sent = person.sent().into_iter();
    sent.filter_map(|command| if let Command::Stop { id } = command { Some(id) } else { None }).collect()
}

/// F-0631: a server that the agent has started stands there with what it said last, and is gone once it was stopped.
#[test]
fn what_runs_is_listed_and_stopped() {
    let mut person = Person::with_agents(0);
    person.size = (100, 30);
    assert!(person.ctrl('t').contains("Nothing runs in the background"));
    starts(&mut person, None, "shell_1", SERVER);
    person.turn_ends();
    assert!(person.screen().contains("1 command"), "the last row says so: {}", person.screen());
    person.waits(61_000);
    person.ctrl('t');
    assert_eq!(reads(&mut person, "ready\n\n  Local: http://localhost:5173/  \n\n").len(), 1);
    let screen = person.screen();
    let row = screen.lines().find(|row| row.contains(SERVER)).unwrap_or_else(|| panic!("{screen}"));
    assert!(row.contains("Local: http://localhost:5173/") && row.trim_end().ends_with("1m 02s"), "{screen}");
    for words in
        ["1 command in the background", "Commands", "enter open", "ctrl+x stop npm run dev", "esc back"]
    {
        assert!(screen.contains(words), "{words} is missing: {screen}");
    }
    // While somebody looks it is read again each second, and never twice at once.
    assert_eq!(reads(&mut person, "").len(), 0);
    person.waits(1_000);
    person.waits(1_000);
    assert_eq!(reads(&mut person, "GET /\nGET /cart 200\n").len(), 1);
    // The newest lines of the marked one stand below the list, without another key.
    let screen = person.screen();
    let rows: Vec<&str> = screen.lines().map(str::trim).collect();
    let at = rows.iter().position(|row| *row == "GET /cart 200").unwrap_or_else(|| panic!("{screen}"));
    assert_eq!(rows[at - 1], "GET /", "{screen}");

    let screen = person.ctrl('x');
    assert_eq!(stops(&mut person), ["shell_1"]);
    assert!(screen.contains("stopping") && !screen.contains("ctrl+x stop"), "{screen}");
    ends(&mut person, "shell_1", "");
    let screen = person.screen();
    assert!(!screen.contains("Commands") && screen.contains("Nothing runs in the background"), "{screen}");
    assert!(
        screen.contains("Ended") && screen.contains("stopped") && !screen.contains("1 command"),
        "{screen}"
    );
    reads(&mut person, "");
    person.press(Code::Escape);
    reads(&mut person, "");
    let screen = person.ctrl('t');
    assert!(!screen.contains(SERVER) && screen.contains("Nothing runs in the background"), "{screen}");
    person.waits(5_000);
    assert_eq!(reads(&mut person, "").len(), 0, "nobody looks any more");
}

/// On its page stands what it printed, and whoever reads the end goes on reading the end.
#[test]
fn one_command_can_be_looked_at() {
    let mut person = Person::with_agents(0);
    person.size = (100, 24);
    starts(&mut person, None, "shell_1", SERVER);
    person.turn_ends();
    person.ctrl('t');
    reads(&mut person, "");
    person.press(Code::Enter);
    let printed = |count: usize| (0..count).map(|n| format!("request {n}\n")).collect::<String>();
    assert_eq!(reads(&mut person, &printed(50)), [("shell_1".to_owned(), "/data/shell_1.log".to_owned())]);
    person.waits(600);
    let screen = person.screen();
    assert!(screen.contains(SERVER) && screen.contains("request 49"), "{screen}");
    assert!(
        screen.contains("x stop") && screen.contains("c copy") && screen.contains("esc back"),
        "{screen}"
    );
    person.waits(1_000);
    reads(&mut person, &printed(80));
    assert!(person.screen().contains("request 79"), "{}", person.screen());
    // Who has gone up stays there.
    person.press(Code::PageUp);
    let before = person.screen();
    let first = before.lines().find(|row| row.contains("request")).unwrap().to_owned();
    person.waits(1_000);
    reads(&mut person, &printed(120));
    assert!(person.screen().contains(&first), "{}", person.screen());

    person.types("x");
    assert_eq!(stops(&mut person), ["shell_1"]);
    ends(&mut person, "shell_1", "");
    // One look may have been on its way when it ended, and the last one comes after that.
    for _ in 0..2 {
        person.waits(1_000);
        reads(&mut person, &(printed(120) + "bye\n"));
    }
    person.screen();
    person.press(Code::End);
    let screen = person.screen();
    assert!(
        screen.contains("bye") && screen.contains("stopped after") && !screen.contains("x stop"),
        "{screen}"
    );
    person.waits(5_000);
    assert_eq!(reads(&mut person, "").len(), 0, "all of it was read");
    // Back to the list, where the mark is still on its row.
    let screen = person.press(Code::Escape);
    assert!(screen.contains("Ended") && screen.contains("stopped"), "{screen}");
    assert!(!person.press(Code::Escape).contains("request 119"));
}

/// Agents and commands are one list. Whose command it is stands beside it where there is room.
#[test]
fn commands_stand_below_the_agents_that_work() {
    let mut person = Person::with_agents(5);
    person.size = (120, 36);
    starts(&mut person, Some("a2"), "shell_1", "cargo watch");
    person.sees(
        None,
        json!({"type": "agent_finished", "id": "a1", "ok": true, "summary": "Fine.", "cut_off": false}),
    );
    let screen = person.ctrl('t');
    let at = |words: &str| screen.find(words).unwrap_or_else(|| panic!("{words} is missing: {screen}"));
    assert!(at("Working") < at("Commands") && at("Commands") < at("cargo watch"), "{screen}");
    assert!(at("cargo watch") < at("Done"), "{screen}");
    let row = screen.lines().find(|row| row.contains("cargo watch")).unwrap();
    assert!(row.contains("agent 2"), "{screen}");
    assert!(screen.contains("5 agents   4 working   1 done   1 command"), "{screen}");
    // One that is looked for by its name is the only one there.
    let screen = person.types("watch");
    assert!(screen.contains("cargo watch") && !screen.contains("part 3"), "{screen}");
    assert!(person.press(Code::Enter).contains("c copy"), "{}", person.screen());

    // A few agents have columns, and with a command they are rows, so that all of it is in one place.
    let mut person = Person::with_agents(2);
    person.size = (120, 36);
    starts(&mut person, None, "shell_1", "cargo watch");
    let screen = person.ctrl('t');
    assert!(screen.contains("agent 1") && screen.contains("cargo watch"), "{screen}");
}

/// What the page says when there is nothing, or not all of it, and nothing in it can move the screen.
#[test]
fn a_page_says_what_it_lacks() {
    let shows = |end: Result<End, String>| {
        let mut person = Person::with_agents(0);
        starts(&mut person, None, "shell_1", SERVER);
        person.turn_ends();
        person.ctrl('t');
        person.app.take_effects();
        person.app.ends_are_read(Vec::new());
        person.press(Code::Enter);
        person.app.ends_are_read(vec![("shell_1".into(), end)]);
        person.screen()
    };
    let end = |text: &str, is_all| Ok(End { text: text.into(), is_all });
    assert!(shows(end(" \n", true)).contains("Nothing printed yet"));
    let screen = shows(end("late\n", false));
    assert!(screen.contains("What it printed before is in /data/shell_1.log") && screen.contains("late"));
    assert!(shows(Err("is gone".into())).contains("Its output is gone"));
    let screen = shows(end("a\u{202e}b\u{7}c", true));
    assert!(!screen.contains(['\u{202e}', '\u{7}']), "{screen}");
}

/// The list and the page fit everywhere, also with long names.
#[test]
fn it_fits_every_window() {
    for size in [(200, 60), (80, 24), (60, 20), (40, 14), (20, 8), (5, 3), (1, 1)] {
        let mut person = Person::with_agents(4);
        person.size = size;
        for n in 1..30 {
            starts(
                &mut person,
                None,
                &format!("shell_{n}"),
                &format!("{SERVER} --number {n} {}", "x".repeat(90)),
            );
        }
        person.ctrl('t');
        reads(&mut person, &"a long line ".repeat(40));
        for _ in 0..40 {
            person.press(Code::Down);
        }
        person.press(Code::Enter);
        reads(&mut person, &"a long line ".repeat(400));
        let screen = person.screen();
        assert!(screen.lines().count() <= size.1, "{size:?}: {screen}");
    }
}

/// A command that goes on doesn't hold anybody: a prompt can be written, and leaving says what is stopped.
#[test]
fn leaving_says_what_it_stops() {
    let mut person = Person::with_agents(0);
    starts(&mut person, None, "shell_1", SERVER);
    person.turn_ends();
    assert!(person.types("go on").marks("go on"));
    person.ctrl('c');
    person.waits(5_000);
    let screen = person.ctrl('c');
    assert!(screen.contains("again stops what runs in the background and leaves"), "{screen}");
}

/// One that ends by itself keeps its row and the mark. Whoever was about to stop it stops no other one.
#[test]
fn nobody_stops_the_wrong_one() {
    let mut person = Person::with_agents(0);
    person.size = (80, 24);
    starts(&mut person, None, "shell_1", "npm test");
    starts(&mut person, None, "shell_2", "npm run dev");
    person.turn_ends();
    person.ctrl('t');
    reads(&mut person, "12 of 300 passed\n");
    ends(&mut person, "shell_1", "1");
    person.waits(1_000);
    reads(&mut person, "2 failed\n");
    let screen = person.screen();
    let row =
        |words: &str| screen.lines().find(|row| row.contains(words)).unwrap_or_else(|| panic!("{screen}"));
    assert!(row("npm test").contains("✗") && row("npm test").contains("exit 1 · 2 failed"), "{screen}");
    assert!(!screen.contains("ctrl+x stop"), "the mark is on one that has ended: {screen}");
    let screen = person.ctrl('x');
    assert!(stops(&mut person).is_empty() && screen.contains("It has already ended"), "{screen}");
    person.press(Code::Up);
    person.ctrl('x');
    assert_eq!(stops(&mut person), ["shell_2"]);
    // It is there until somebody has seen it, and not again after that.
    person.press(Code::Escape);
    let screen = person.ctrl('t');
    assert!(!screen.contains("npm test") && screen.contains("npm run dev"), "{screen}");
}

/// One that ended while nobody looked is still there for the next look, with how it ended.
#[test]
fn what_ended_meanwhile_is_there_once() {
    let mut person = Person::with_agents(0);
    starts(&mut person, None, "shell_1", "make dist");
    person.turn_ends();
    ends(&mut person, "shell_1", "0");
    let screen = person.screen();
    assert!(!screen.contains("1 command") && screen.contains("make dist ended · ctrl+t"), "{screen}");
    person.ctrl('t');
    reads(&mut person, "built in 4s\n");
    let screen = person.screen();
    assert!(screen.contains("✓") && screen.contains("ended · built in 4s"), "{screen}");
    person.press(Code::Enter);
    reads(&mut person, "one\nbuilt in 4s\n");
    let screen = person.screen();
    assert!(screen.contains("one") && screen.contains("ended after"), "{screen}");
    person.press(Code::Escape);
    person.press(Code::Escape);
    assert!(person.ctrl('t').contains("Nothing runs in the background"));
}

/// How it looks with an agent and two commands, in the window that most people have.
#[test]
fn what_runs_in_80_columns() {
    let mut person = Person::with_agents(1);
    person.size = (80, 24);
    starts(&mut person, None, "shell_1", "npm run dev");
    starts(&mut person, None, "shell_2", "cargo test --workspace");
    person.sees(None, message("assistant", "The server runs, and the tests have begun."));
    person.turn_ends();
    person.waits(3_600_000);
    insta::assert_snapshot!("last_row", of_any_version(&person.screen()));
    person.ctrl('t');
    person.press(Code::Down);
    reads(&mut person, "GET / 200\nGET /cart 200\nGET /cart/items 200\n");
    insta::assert_snapshot!("list", person.screen());
    ends(&mut person, "shell_2", "101");
    person.ctrl('x');
    assert_eq!(stops(&mut person), ["shell_1"]);
    ends(&mut person, "shell_1", "");
    person.waits(1_000);
    reads(&mut person, "GET / 200\nGET /cart 200\nGET /cart/items 200\n");
    insta::assert_snapshot!("stopped", person.screen());
}

/// Who started something an hour ago hears once how it ended, for as long as nobody is at the keys.
#[test]
fn a_command_that_fails_says_so_once() {
    let begins = || {
        let mut person = Person::with_agents(0);
        person.size = (80, 24);
        starts(&mut person, None, "shell_1", "cargo test --workspace");
        person.turn_ends();
        person.waits(3_600_000);
        person
    };
    let mut person = begins();
    ends(&mut person, "shell_1", "101");
    const SAID: &str = "cargo test --workspace failed · ctrl+t";
    person.waits(3_600_000);
    let screen = person.screen();
    assert!(screen.contains(SAID), "{screen}");
    assert!(screen.contains("cargo test --workspace failed after 1h 00m, exit 101"), "{screen}");
    assert!(!screen.contains("Its last lines"), "they are in the list: {screen}");
    assert!(!person.types("a").contains(SAID), "{}", person.screen());

    // Somebody who writes at that moment can read it all the same.
    let mut person = begins();
    person.types("fix ");
    ends(&mut person, "shell_1", "101");
    assert!(person.types("it").contains(SAID), "{}", person.screen());
    person.waits(60_000);
    assert!(!person.screen().contains(SAID), "{}", person.screen());

    // A prompt that waited goes out by itself. Nobody writes then.
    let mut person = Person::with_agents(0);
    person.size = (80, 24);
    starts(&mut person, None, "shell_1", "cargo test --workspace");
    person.types("go on");
    person.press(Code::Tab);
    person.waits(3_600_000);
    person.turn_ends();
    assert_eq!(person.sent().len(), 1, "it is on its way");
    ends(&mut person, "shell_1", "101");
    person.waits(60_000);
    assert!(person.screen().contains(SAID), "{}", person.screen());

    // The agent waited for it and says it itself, or somebody is looking at it.
    let mut person = begins();
    ends(&mut person, "shell_1", "");
    assert!(!person.screen().contains("· ctrl+t"), "{}", person.screen());
    let mut person = begins();
    person.ctrl('t');
    ends(&mut person, "shell_1", "101");
    assert!(!person.screen().contains("· ctrl+t"), "{}", person.screen());
}

/// Two commands: from the page of the second one Esc leads back to its row, and its key still means that one.
#[test]
fn esc_leads_back_to_the_same_row() {
    let mut person = Person::with_agents(0);
    starts(&mut person, None, "shell_1", "npm run dev");
    starts(&mut person, None, "shell_2", "npm run watch");
    person.turn_ends();
    person.ctrl('t');
    person.press(Code::Down);
    for leaves in ["esc", "q"] {
        person.press(Code::Enter);
        assert!(person.screen().contains("c copy"), "{}", person.screen());
        let screen = if leaves == "esc" { person.press(Code::Escape) } else { person.types("q") };
        assert!(screen.contains("ctrl+x stop npm run watch"), "{leaves}: {screen}");
    }
}

/// Who comes back to the window after a while reads in one row what ended meanwhile, until the first key.
#[test]
fn who_comes_back_reads_what_ended() {
    let mut person = Person::with_agents(0);
    person.size = (100, 24);
    starts(&mut person, None, "shell_1", "cargo test --workspace");
    person.turn_ends();
    person.app.input(blinkcode_tui::Input::Focus(true));
    person.app.input(blinkcode_tui::Input::Focus(false));
    for _ in 0..2 {
        person.waits(300_000);
        person.sees(None, message("user", "go on"));
        person.turn_ends();
    }
    ends(&mut person, "shell_1", "101");
    person.app.input(blinkcode_tui::Input::Focus(true));
    person.waits(60_000);
    const SAID: &str = "While you were away: cargo test --workspace failed, 2 prompts answered";
    assert!(person.screen().contains(SAID), "{}", person.screen());
    assert!(!person.types("a").contains(SAID), "{}", person.screen());
    person.app.input(blinkcode_tui::Input::Focus(false));
    person.waits(600_000);
    person.app.input(blinkcode_tui::Input::Focus(true));
    assert!(!person.screen().contains("While you were away"), "{}", person.screen());
}

/// In a session that goes on, what ended long ago has the same one row, and nothing else speaks of it.
#[test]
fn what_ended_in_an_earlier_run_has_one_row() {
    let mut person = Person::with_agents(0);
    person.size = (80, 24);
    person.waits(7_200_000);
    let old = |person: &mut Person, body: serde_json::Value| {
        let mut event = json!({"seq": 90, "at": 3_600_000});
        event.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());
        person.app.event(serde_json::from_value(event).unwrap());
    };
    old(&mut person, json!({"type": "background_started", "id": "shell_1", "title": "npm test"}));
    let note = "shell_1 (npm test) ended with exit code 1 after 2 s. Its last lines:\none\ntwo";
    old(&mut person, json!({"type": "background_finished", "id": "shell_1", "note": note, "code": 1}));
    person.turn_ends();
    let screen = person.screen();
    assert!(screen.contains("npm test failed after") && !screen.contains("Its last lines"), "{screen}");
    assert!(!screen.contains("· ctrl+t"), "{screen}");
    assert!(person.ctrl('t').contains("Nothing runs in the background"));
}

/// Without room on the disk no output is written, and its page says so and doesn't just stay empty.
#[test]
fn output_that_is_not_kept_is_said() {
    let mut person = Person::with_agents(0);
    person.size = (80, 24);
    person.sees(None, json!({"type": "background_started", "id": "shell_1", "title": "npm run dev"}));
    let result = json!({"call_id": "c", "content": [{"type": "text", "text": "It runs."}]});
    let display = json!({"kind": "command", "shell_id": "shell_1", "file": null, "words": "", "notes": 0});
    let finished = json!({"type": "tool_finished", "call_id": "c", "result": result, "duration_ms": 1_000,
        "display": display});
    person.sees(None, finished);
    person.turn_ends();
    person.ctrl('t');
    assert_eq!(reads(&mut person, "").len(), 0);
    let screen = person.press(Code::Enter);
    assert!(screen.contains("isn't kept, because this disk is nearly full"), "{screen}");
}

/// A long call of a server goes on in the background too. No key here ends it, so none is offered.
#[test]
fn a_call_of_a_server_offers_no_stop() {
    let mut person = Person::with_agents(0);
    person.size = (80, 24);
    person.sees(None, json!({"type": "background_started", "id": "mcp_1", "title": "search the archive"}));
    person.turn_ends();
    let screen = person.ctrl('t');
    assert!(screen.contains("search the archive") && !screen.contains("ctrl+x"), "{screen}");
    let screen = person.ctrl('x');
    assert!(stops(&mut person).is_empty() && screen.contains("Only its server can end this one"), "{screen}");
    person.press(Code::Enter);
    person.waits(1_000);
    let screen = person.screen();
    assert!(screen.contains("when it is done") && !screen.contains("x stop"), "{screen}");
}
