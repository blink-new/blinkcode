//! What one reads: changes, thoughts, and all of what a call printed, on a page of its own.

#![allow(clippy::unwrap_used, reason = "a test that can't write its file should fail")]

mod support;

use std::io::{Seek, Write};

use blinkcode_protocol::Command;
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{AllOutput, Code, Effect, Input, Key, Mouse, MouseKind, Others};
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
        assert!(screen.contains("Thinking    ") && screen.contains(text.trim()), "{screen}");
    };
    thinks(&mut person, "The bridge is older.\n");
    calls(&mut person, "c1", "Read", json!({"file_path": "map.txt"}), "a road", Value::Null);
    person.waits(2_000);
    let screen = person.screen();
    assert!(screen.contains("map.txt") && !screen.contains("The bridge is older"), "{screen}");
    thinks(&mut person, "Then over the bridge.\n");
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

/// Small changes stay open when their turn is over. Of a large one the first lines stay, and where the rest is.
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
    assert!(screen.contains("large.txt line 8") && !screen.contains("large.txt line 9"), "{screen}");
    assert!(screen.contains("… 13 more lines    /diff"), "{screen}");
    assert!(screen.contains("small.txt line 1") && screen.contains("small.txt line 20"), "{screen}");
    let row = screen.lines().position(|row| row.contains("13 more lines")).unwrap();
    let col = text_before(screen.lines().nth(row).unwrap(), "/diff") + 1;
    for kind in [MouseKind::Press, MouseKind::Release] {
        person.app.input(Input::Mouse(Mouse { kind, col, row }));
    }
    assert!(format!("{:?}", person.app.take_effects()).contains("Others"), "a click shows it");
}

/// Whoever changes many files leaves no wall. Of the last changes something stays, and those before are a row each.
#[test]
fn a_turn_with_many_changes_is_no_wall() {
    let turn = |changes: &[usize]| {
        let mut person = Person::with_agents(0);
        person.size = (90, 70);
        for (at, lines) in changes.iter().enumerate() {
            writes(&mut person, &format!("c{at}"), &format!("f{at}.txt"), *lines);
        }
        person.turn_ends();
        let screen = person.screen();
        (person, screen)
    };
    let shown = |screen: &str, at: usize| screen.contains(&format!("f{at}.txt line 1\n"));

    let (mut person, screen) = turn(&[26; 5]);
    assert_eq!([0, 1, 2, 3, 4].map(|at| shown(&screen, at)), [false, false, true, true, true], "{screen}");
    let rows: Vec<&str> = screen.lines().filter(|row| row.ends_with("+26    /diff")).collect();
    assert!(rows.len() == 2 && rows[0].contains("f0.txt") && rows[1].contains("f1.txt"), "{screen}");
    let row = screen.lines().position(|row| row.contains("f0.txt")).unwrap();
    let col = text_before(rows[0], "/diff") + 1;
    for kind in [MouseKind::Press, MouseKind::Release] {
        person.app.input(Input::Mouse(Mouse { kind, col, row }));
    }
    assert!(format!("{:?}", person.app.take_effects()).contains("Others"), "a click shows it");

    // Many small ones are a wall, too.
    let (_, screen) = turn(&[20; 12]);
    let open: Vec<usize> = (0..12).filter(|at| shown(&screen, *at)).collect();
    assert_eq!(open, [11], "{screen}");
    assert_eq!(screen.lines().filter(|row| row.ends_with("+20    /diff")).count(), 11, "{screen}");
    let (_, screen) = turn(&[3, 4, 5]);
    assert!((0..3).all(|at| shown(&screen, at)) && !screen.contains("/diff\n"), "{screen}");
}

/// Two changes far apart: what stays are changed lines, and only those are counted.
#[test]
fn the_beginning_of_a_large_change_is_made_of_changed_lines() {
    let mut person = Person::with_agents(0);
    person.size = (90, 60);
    let around = |from: usize| (from..from + 3).map(|n| format!(" same {n}\n")).collect::<String>();
    let added = |name: &str| (1..=15).map(|n| format!("+{name} {n}\n")).collect::<String>();
    let diff = format!(
        "@@ -1,3 +1,18 @@\n{}{}@@ -90,3 +105,18 @@\n{}{}",
        around(1),
        added("first"),
        around(90),
        added("second")
    );
    let display = json!({"path": "a.txt", "diff": diff});
    calls(&mut person, "c1", "Edit", json!({"file_path": "a.txt"}), "ok", display);
    person.turn_ends();
    let screen = person.screen();
    assert!(screen.contains("first 8") && !screen.contains("first 9"), "{screen}");
    assert!(!screen.contains("same") && screen.contains("… 22 more lines    /diff"), "{screen}");
}

/// The newest commit stands at the top of `git log`, and the reason of a failure at the end.
#[test]
fn a_long_output_of_ones_own_shows_its_beginning_and_its_end() {
    let mut person = Person::with_agents(0);
    person.size = (90, 40);
    own_begins(&mut person, "own1", "git log -n 3 --stat");
    own_ends(&mut person, "own1", &(1..=27).map(|n| format!("row {n}.")).collect::<Vec<_>>().join("\n"));
    let screen = person.screen();
    let rows: Vec<&str> = screen
        .lines()
        .map(str::trim)
        .filter(|row| row.contains("row ") || row.contains("more lines"))
        .collect();
    let numbered = |from: usize, to: usize| (from..=to).map(|n| format!("row {n}."));
    let wanted: Vec<String> = numbered(1, 5)
        .chain(["11 more lines    ctrl+o to read them".to_owned()])
        .chain(numbered(17, 27))
        .collect();
    assert_eq!(rows, wanted, "{screen}");
    // One more than fits is no reason to hide anything.
    let mut person = Person::with_agents(0);
    person.size = (90, 40);
    own_begins(&mut person, "own1", "ls");
    own_ends(&mut person, "own1", &numbered(1, 17).collect::<Vec<_>>().join("\n"));
    let screen = person.screen();
    assert!(!screen.contains("more line") && screen.contains("row 6."), "{screen}");
}

/// How many letters stand before a word.
fn text_before(row: &str, word: &str) -> usize {
    row[..row.find(word).unwrap_or(0)].chars().count()
}

/// 2N9: one file that was edited four times stood there four times, and counted as four.
#[test]
fn one_file_edited_twice_is_one_file_in_the_diff_of_the_turn() {
    let mut person = Person::with_agents(0);
    person.size = (90, 40);
    let edits = |person: &mut Person, id: &str, file: &str, old: &str, new: &str| {
        let display = json!({"path": file, "diff": format!("@@ -7,1 +7,1 @@\n-{old}\n+{new}\n")});
        calls(person, id, "Edit", json!({"file_path": file}), "ok", display);
    };
    edits(&mut person, "c1", "page.html", "one", "two");
    edits(&mut person, "c2", "style.css", "red", "blue");
    edits(&mut person, "c3", "page.html", "two", "three");
    person.turn_ends();
    // The record of the session says how the files were before the turn and after it.
    let answers = |person: &mut Person, diff: Option<&str>| {
        let from = person.sent().iter().find_map(|command| match command {
            Command::DiffTurn { from, .. } => Some(*from),
            _ => None,
        });
        person.sees(None, json!({"type": "turn_diffed", "from": from.unwrap(), "diff": diff}));
        person.screen()
    };
    person.types("/diff turn");
    person.press(Code::Enter);
    let whole =
        "diff --git a/page.html b/page.html\n--- a/page.html\n+++ b/page.html\n@@ -7 +7 @@\n-one\n+three\n";
    let screen = answers(&mut person, Some(whole));
    assert!(screen.contains("changed files: 1 file, +1 −1") && !screen.contains("two"), "{screen}");
    person.press(Code::Escape);

    // Where that has nothing, as in a copy, there are the edits. Whoever waits for long is told for what.
    person.types("/diff turn");
    assert!(!person.press(Code::Enter).contains("Comparing"));
    person.waits(600);
    assert!(person.screen().contains("Comparing the files …"), "{}", person.screen());
    let screen = answers(&mut person, None);
    assert!(screen.contains("changed files: 2 files, +3 −3") && !screen.contains("Comparing"), "{screen}");
    let page = &screen[screen.find("2 files").unwrap()..];
    assert_eq!(page.matches("page.html").count(), 1, "{screen}");
    let at = |words: &str| page.find(words).unwrap_or_else(|| panic!("{words}: {screen}"));
    assert!(at("one") < at("three") && at("three") < at("blue"), "in the order it was done: {screen}");
    person.press(Code::Escape);
}

/// 4P30: a turn whose files went back has no changes to show. The one before it is the last then, until a redo.
#[test]
fn the_diff_of_the_turn_leaves_out_what_was_undone() {
    let mut person = Person::new();
    let mut began = Vec::new();
    for (turn, file) in [(1, "first.txt"), (2, "second.txt")] {
        person.sees(None, message("user", &format!("prompt {turn}")));
        began.push(person.last_event());
        let display = json!({"path": file, "diff": "@@ -1,1 +1,1 @@\n-old\n+new\n"});
        calls(&mut person, &format!("c{turn}"), "Edit", json!({"file_path": file}), "ok", display);
        let files = json!({"changed": 1, "created": 0, "deleted": 0, "lines_added": 1, "lines_removed": 1});
        let usage = json!({"input": 1, "cache_read": 0, "cache_write": 0, "output": 1, "reasoning": 0});
        let receipt = json!({"checks": [], "unproved": [], "files": files, "usage": usage});
        person.sees(None, json!({"type": "turn_receipt", "turn": turn, "receipt": receipt}));
        person.turn_ends();
    }
    let goes_back = |person: &mut Person, to: u64| {
        person.sees(None, json!({"type": "rewound", "to_event": to, "files": ["a"], "conversation": false}));
        person.last_event()
    };
    let asks = |person: &mut Person, words: &str| {
        person.types(words);
        let screen = person.press(Code::Enter);
        let from = person.sent().iter().find_map(|command| match command {
            Command::DiffTurn { from, .. } => Some(*from),
            _ => None,
        });
        (from, screen)
    };
    assert_eq!(asks(&mut person, "/diff turn").0, Some(began[1]));
    let undone = goes_back(&mut person, began[1]);
    assert_eq!(asks(&mut person, "/diff turn").0, Some(began[0]), "what still stands");
    let (from, screen) = asks(&mut person, "/diff turn 2");
    assert!(from.is_none() && screen.contains("The changes of turn 2 were undone"), "{screen}");
    goes_back(&mut person, began[0]);
    let (from, screen) = asks(&mut person, "/diff turn");
    assert!(from.is_none() && screen.contains("The changes of the last turn were undone"), "{screen}");
    goes_back(&mut person, undone);
    assert_eq!(asks(&mut person, "/diff turn").0, Some(began[1]), "a redo brings it back");
}

/// 4P36: `/diff` shows the very files that the start counts, and says what it counts. What others changed stands below
/// them, with the key that shows it. 2N9, 4P48: without Git nobody is led to a commit.
#[test]
fn the_page_of_the_session_shows_what_the_start_counts() {
    let edit = |name: &str| {
        format!(
            "diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -1 +1 @@\n-old {name}\n+new {name}\n"
        )
    };
    let work = blinkcode_tui::read_diff(&(edit("a.txt") + &edit("b.txt")));
    let asks = |person: &mut Person| {
        person.types("/diff");
        let screen = person.press(Code::Enter);
        let asked = person.app.take_effects().into_iter().rev().find_map(|effect| match effect {
            Effect::Others(ours) => Some(ours),
            _ => None,
        });
        (asked.unwrap().len(), screen)
    };
    let says = |person: &mut Person, others: Others| {
        person.app.show_others(others);
        person.screen()
    };
    let mut person = Person::with_agents(0);
    person.turn_ends();
    person.size = (90, 40);
    person.app.set_branch(Some("main".into()));
    person.app.set_work(work.clone(), 0);
    assert!(person.screen().contains("2 files changed  +2 −2   /diff"), "{}", person.screen());
    let (ours, screen) = asks(&mut person);
    assert_eq!(ours, 2);
    assert!(screen.contains("Changed in this session, not committed yet: 2 files, +2 −2"), "{screen}");
    assert!(screen.contains("+  new b.txt"), "{screen}");
    assert!(screen.contains("c last commit    b branch    t last turn    esc back"), "{screen}");
    let line = "1 more file changed outside this session   c shows all since the last commit";
    assert!(says(&mut person, Others::Files(1)).contains(line), "{}", person.screen());
    person.size = (80, 40);
    let screen = person.screen();
    assert!(
        screen.contains("outside this session\n") && screen.contains(" c shows all since the last commit\n"),
        "{screen}"
    );
    person.size = (90, 40);
    let screen = says(&mut person, Others::Files(3));
    assert!(screen.contains("3 more files changed outside"), "{screen}");
    assert!(!says(&mut person, Others::Files(0)).contains("outside"), "{}", person.screen());
    let screen = says(&mut person, Others::Home);
    assert!(screen.contains("aren't listed here, because this is your home"), "{screen}");
    // From another page one comes back to it. An answer that belongs here doesn't stand there.
    person.waits(1_000);
    person.press(Code::Char('t'));
    let screen = says(&mut person, Others::Files(1));
    assert!(!screen.contains("outside") && screen.contains("s this session    c last commit"), "{screen}");
    assert!(person.press(Code::Char('s')).contains("not committed yet: 2 files"), "{}", person.screen());
    person.press(Code::Escape);

    // Everything is committed, and the person has changed something.
    person.app.set_work(Vec::new(), 0);
    let (ours, screen) = asks(&mut person);
    assert!(ours == 0 && screen.contains("No file at the moment"), "{screen}");
    let screen = says(&mut person, Others::Files(1));
    assert!(screen.contains("1 file changed outside this session   c shows"), "{screen}");
    person.press(Code::Escape);

    // The agent goes on meanwhile. The page follows, and who reads it stays where they are.
    let edited = blinkcode_tui::read_diff(&(edit("b.txt") + &edit("c.txt")));
    asks(&mut person);
    person.app.set_work(edited, 0);
    let screen = person.screen();
    assert!(screen.contains("not committed yet: 2 files") && screen.marks("Edit        b.txt"), "{screen}");
    person.waits(1_000);
    person.screen();
    assert!(!person.press(Code::Enter).contains("new b.txt"), "{}", person.screen());
    person.app.set_work(blinkcode_tui::read_diff(&["a.txt", "b.txt", "c.txt"].map(edit).concat()), 0);
    let screen = person.screen();
    assert!(screen.contains("3 files, +3 −3") && screen.marks("Edit        b.txt"), "{screen}");
    assert!(screen.contains("new a.txt") && !screen.contains("new b.txt"), "{screen}");
    person.press(Code::Escape);

    person.app.set_branch(None);
    person.app.set_work(work, 3);
    let (_, screen) = asks(&mut person);
    assert!(screen.contains("Changed in this session: 2 files, +2 −2, and 3 more files"), "{screen}");
    assert!(screen.contains("t last turn    esc back") && !screen.contains("c last commit"), "{screen}");
    assert!(!says(&mut person, Others::Files(3)).contains("outside"), "they are the three without room");
}

fn own_begins(person: &mut Person, id: &str, command: &str) {
    person.sees(None, json!({"type": "own_started", "id": id, "command": command}));
}

fn own_ends(person: &mut Person, id: &str, output: &str) {
    let end = json!({"type": "own_finished", "id": id, "how": "ended", "exit_code": 1, "output": output,
        "duration_ms": 1_200});
    person.sees(None, end);
}

/// A run of tests with 60 lines, one of them longer than the window.
fn tests_fail(person: &mut Person) {
    own_begins(person, "own1", "python3 -m unittest");
    let long = format!("Error {} the end of it", "and more ".repeat(15));
    let line = |n: usize| match n {
        7 => long.clone(),
        n if n % 20 == 0 => format!("line {n}: an error, and another ERROR"),
        n => format!("line {n}"),
    };
    own_ends(person, "own1", &(1..=60).map(line).collect::<Vec<_>>().join("\n"));
}

/// F-0609: one key opens what is cut short. The arrows scroll, a long line goes on in the next row, and Esc goes
/// back to a conversation in which nothing was opened.
#[test]
fn what_is_cut_short_is_read_with_one_key() {
    let mut person = Person::with_agents(0);
    person.size = (90, 40);
    tests_fail(&mut person);
    // Something newer has more, too, but doesn't say so.
    calls(&mut person, "c1", "Read", json!({"file_path": "map.txt"}), "a road", Value::Null);
    let before = person.screen();
    assert!(before.contains("44 more lines    ctrl+o to read them"), "{before}");

    assert!(person.ctrl('o').contains("line 60"), "what it came to is seen first");
    let page = person.press(Code::Home);
    assert!(page.contains("python3 -m unittest") && page.contains("exit 1  1.2s"), "{page}");
    assert!(page.contains("line 1 ") || page.contains("line 1\n"), "{page}");
    assert!(page.contains("the end\n") && page.contains("of it\n") && page.contains("more ↓"), "{page}");
    assert!(!page.contains("map.txt") && !page.contains("Say more"), "{page}");
    let down = person.press(Code::Down);
    assert!(!down.contains("line 1\n") && down.contains("line 2"), "{down}");
    let end = person.press(Code::End);
    assert!(end.contains("line 60") && !end.contains("more ↓"), "{end}");
    let up = person.press(Code::PageUp);
    assert!(!up.contains("line 60") && up.contains("more ↓"), "{up}");

    assert_eq!(person.press(Code::Escape), before);
    // The key that opens it closes it, too.
    assert!(person.ctrl('o').contains("esc back"));
    assert_eq!(person.ctrl('o'), before);
    assert_eq!(person.sent(), []);
}

/// The tool cuts the middle out of a very long output. What is hidden is counted from what was printed, and the page
/// says where all of it is.
#[test]
fn a_very_long_output_says_how_much_was_printed() {
    let lines = |from: usize, to: usize| (from..=to).map(|n| format!("{n}\n")).collect::<String>();
    let sign = "\n[… 19700 lines, 100 KB left out. The whole output is in /out/own1.txt …]\n\n";
    let output = format!("{}{sign}{}[exit code 1]", lines(1, 100), lines(19_801, 20_000));
    let end = |display: Value| {
        json!({"type": "own_finished", "id": "own1", "how": "ended", "exit_code": 1,
        "output": output, "duration_ms": 13, "display": display})
    };
    let shown = |display| {
        let mut person = Person::with_agents(0);
        person.size = (90, 40);
        own_begins(&mut person, "own1", "seq 1 20000");
        person.sees(None, end(display));
        (person.screen(), person)
    };
    let (screen, mut person) =
        shown(json!({"left_out": {"lines": 19_700, "after": 201}, "file": "/out/own1.txt"}));
    assert!(screen.contains("19984 more lines    ctrl+o to read them"), "{screen}");
    assert!(screen.contains(" 5\n") && !screen.contains(" 6\n"), "{screen}");
    assert!(screen.contains(" 19990\n") && !screen.contains("19989\n"), "{screen}");
    person.ctrl('o');
    let mut page = person.press(Code::Home);
    (0..8).for_each(|_| page.push_str(&person.press(Code::PageDown)));
    assert!(page.contains("19700 lines, 100 KB left out. The whole output is in /out/own1.txt"), "{page}");
    // A session of an earlier version doesn't tell the number, so nobody says one.
    let (screen, _) = shown(Value::Null);
    assert!(screen.contains("More lines    ctrl+o to read a part of them"), "{screen}");
}

/// The search counts every place, not every block, and shows them one after the other.
#[test]
fn a_search_on_the_page_counts_every_place() {
    let mut person = Person::with_agents(0);
    tests_fail(&mut person);
    person.ctrl('o');
    let typing = person.types("/error");
    assert!(
        typing.contains("/error") && typing.contains("1 of 7") && typing.contains("Error and"),
        "{typing}"
    );
    let found = person.press(Code::Enter);
    assert!(found.contains("1 of 7    n next    N back    esc close search"), "{found}");
    let second = person.types("n");
    assert!(second.contains("2 of 7") && second.contains("line 20: an error"), "{second}");
    assert!(person.types("nn").contains("4 of 7"));
    let last = person.types("NNNN");
    assert!(last.contains("7 of 7") && last.contains("line 60"), "{last}");
    // First the search ends, then the page.
    let page = person.press(Code::Escape);
    assert!(page.contains("esc back") && !page.contains("of 7") && page.contains("line 60"), "{page}");
    assert!(!person.press(Code::Escape).contains("esc back"));

    person.ctrl('o');
    person.types("/");
    person.app.input(Input::Paste("line 4\nand more".into()));
    assert!(person.screen().contains("1 of 11"), "{}", person.screen());
    assert!(person.types("x").contains("not found"));
}

/// From one call to the next with the arrows, and what is looked for goes along.
#[test]
fn the_arrows_lead_from_call_to_call() {
    let mut person = Person::with_agents(0);
    calls(&mut person, "c1", "Read", json!({"file_path": "map.txt"}), "a road\na bridge", Value::Null);
    writes(&mut person, "c2", "bridge.txt", 30);
    tests_fail(&mut person);
    assert!(person.ctrl('o').contains("←→ other calls"));
    let change = person.press(Code::Left);
    assert!(change.contains("Write bridge.txt") && change.contains("bridge.txt line 1"), "{change}");
    person.types("/bridge");
    person.press(Code::Enter);
    let first = person.press(Code::Left);
    assert!(first.contains("Read map.txt") && first.contains("1 of 1"), "{first}");
    // Before the first there is none.
    assert_eq!(person.press(Code::Left), first);
    assert!(person.press(Code::Right).contains("1 of 30"));
}

/// Of a command that still runs the end is there, and it stays there while more is printed. Who reads above it
/// is left alone.
#[test]
fn what_is_being_printed_is_read_at_its_end() {
    let mut person = Person::with_agents(0);
    let call = json!({"id": "c1", "name": "Bash", "arguments": "{}"});
    let access = json!({"kind": "execute", "command": "make", "cwd": "/work/shop"});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": access, "title": ""}));
    let prints = |person: &mut Person, from: usize, to: usize| {
        let output: String = (from..=to).map(|n| format!("step {n}.\n")).collect();
        person.sees(None, json!({"type": "tool_output_delta", "call_id": "c1", "text": output}));
        person.screen()
    };
    prints(&mut person, 1, 40);
    assert!(person.ctrl('o').contains("step 40."));
    let more = prints(&mut person, 41, 80);
    assert!(more.contains("step 80.") && !more.contains("step 40."), "{more}");
    let above = person.press(Code::PageUp);
    assert!(!above.contains("step 80."), "{above}");
    let still = prints(&mut person, 81, 120);
    assert!(!still.contains("step 120."), "{still}");
}

/// The conversation goes back to before the call, so its page is gone.
#[test]
fn a_page_of_what_was_taken_back_closes() {
    let mut person = Person::with_agents(0);
    let before = person.last_event();
    tests_fail(&mut person);
    person.ctrl('o');
    person.sees(None, json!({"type": "rewound", "to_event": before, "files": []}));
    assert!(!person.screen().contains("esc back"));
}

/// The search in the whole conversation counts every place as well, and leaves everything as it was.
#[test]
fn the_search_in_the_conversation_counts_every_place_and_opens_nothing_for_good() {
    let mut person = Person::with_agents(0);
    calls(
        &mut person,
        "c1",
        "Read",
        json!({"file_path": "map.txt"}),
        "a road\nthe needle\na needle",
        Value::Null,
    );
    person.sees(None, message("assistant", "A needle in the hay."));
    person.turn_ends();
    let before = person.screen();
    assert!(!before.contains("the needle"), "{before}");
    person.types("/search needle");
    let newest = person.press(Code::Enter);
    assert!(newest.contains("1 of 3    n next    N back    c copy    esc close search"), "{newest}");
    let folded = person.types("n");
    assert!(folded.contains("2 of 3") && folded.contains("the needle"), "{folded}");
    person.types("n");
    let again = person.types("n");
    assert!(again.contains("1 of 3") && !again.contains("the needle"), "{again}");
    // A call opens on its page, with the same search.
    person.types("n");
    let page = person.press(Code::Enter);
    assert!(page.contains("Read map.txt") && page.contains("1 of 2"), "{page}");
    (0..3).for_each(|_| drop(person.press(Code::Escape)));
    assert_eq!(person.screen(), before);
    // Without words it asks for them.
    person.types("/search");
    person.press(Code::Enter);
    assert!(person.types("hay").contains("1 of 1    ↑↓ move    esc close search"));
}

/// 2F15: what was thought is no part of the conversation any more, so nobody is told of places that can't be seen.
#[test]
fn the_search_counts_no_thought_that_is_over() {
    let mut person = Person::with_agents(0);
    person.size = (90, 40);
    for text in ["The needle may be here", "or the needle is there"] {
        person.sees(None, json!({"type": "reasoning_delta", "text": text}));
        calls(&mut person, text, "Read", json!({"file_path": "map.txt"}), "a road", Value::Null);
    }
    let parts = json!([{"type": "text", "text": "The needle is in the hay."}]);
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": parts}}));
    person.turn_ends();
    person.types("/search needle");
    let found = person.press(Code::Enter);
    assert!(found.contains("1 of 1") && !found.contains("may be here"), "{found}");
    person.press(Code::Escape);
    person.types("/view verbose");
    person.press(Code::Enter);
    person.types("/search needle");
    let all = person.press(Code::Enter);
    assert!(all.contains("1 of 3") && all.contains("may be here"), "{all}");
}

/// Without a call there is nothing cut short, so the same key goes through the conversation.
#[test]
fn a_conversation_without_calls_is_gone_through() {
    let mut person = Person::with_agents(0);
    person.sees(None, message("assistant", "A needle in the hay."));
    assert!(person.ctrl('o').contains("{ } prompts"));
}

/// The words that name the key can be clicked.
#[test]
fn a_click_on_the_rest_opens_it() {
    let mut person = Person::with_agents(0);
    person.size = (90, 40);
    tests_fail(&mut person);
    let screen = person.screen();
    let (row, line) = screen.lines().enumerate().find(|(_, line)| line.contains("to read them")).unwrap();
    let col = line.split_once("ctrl+o").map(|(before, _)| before.chars().count()).unwrap();
    for kind in [MouseKind::Press, MouseKind::Release] {
        person.waits(1_000);
        person.app.input(Input::Mouse(Mouse { kind, col, row }));
    }
    assert!(person.screen().contains("esc back"));
}

/// Of a command that printed 1 to 20,000 the first ten and the last twenty lines came, and the file has more.
fn prints_twenty_thousand(person: &mut Person, stopped: bool, all: bool) {
    let lines = |from: usize, to: usize| (from..=to).map(|n| format!("{n}\n")).collect::<String>();
    let sign = "[… 19970 lines, 100 KB left out. The whole output is in /out/a.txt …]";
    let printed = format!("{}\n{sign}\n\n{}", lines(1, 10), lines(19_981, 20_000));
    let display = json!({"file": "/out/a.txt", "left_out": {"lines": 19_970, "after": 20}, "notes": 1,
        "saved": {"bytes": 108_894, "all": all}, "words": stopped.then_some(&printed)});
    let mut display = display;
    if stopped {
        display["notes"] = 0.into();
    } else {
        display.as_object_mut().into_iter().for_each(|display| drop(display.remove("words")));
        display["left_out"]["after"] = 21.into();
    }
    let output = if stopped {
        format!("stopped after 4 s. It had printed:\n{printed}")
    } else {
        printed + "[you are now in /tmp]\n"
    };
    person.size = (90, 40);
    own_begins(person, "o", "seq 1 20000");
    let how = if stopped { "stopped" } else { "ended" };
    person.sees(
        None,
        json!({"type": "own_finished", "id": "o", "how": how, "exit_code": (!stopped).then_some(0), "output": output,
            "duration_ms": 4_300, "display": display}),
    );
}

fn file_of(lines: usize) -> AllOutput {
    let mut file = tempfile::tempfile().unwrap();
    (1..=lines).for_each(|n| writeln!(file, "{n}").unwrap());
    file.rewind().unwrap();
    AllOutput::read(file, &|text| text).unwrap()
}

/// What the page asks for, once.
fn asked(person: &mut Person) -> Option<String> {
    let mut files = person.app.take_effects().into_iter().filter_map(|effect| match effect {
        Effect::ReadOutput { call, file } => Some((call, file)),
        _ => None,
    });
    let (call, file) = files.next()?;
    assert!(call == "o" && files.next().is_none());
    Some(file)
}

fn looks_for(person: &mut Person, words: &str) -> String {
    person.press(Code::Char('/'));
    let screen = person.types(words);
    person.press(Code::Escape);
    screen
}

/// 2W2: every line that the row promises is on the page, read from the file, and nobody loses their place.
#[test]
fn the_page_has_all_that_was_printed() {
    let mut person = Person::with_agents(0);
    prints_twenty_thousand(&mut person, false, true);
    let screen = person.screen();
    assert!(screen.contains("more lines    ctrl+o to read them"), "{screen}");
    person.ctrl('o');
    assert_eq!(asked(&mut person).as_deref(), Some("/out/a.txt"));
    let before = person.press(Code::Home);
    person.app.output_is_read("o", Ok(file_of(20_000)));
    assert_eq!(person.screen().lines().nth(8), before.lines().nth(8), "the first rows stay");
    assert!(looks_for(&mut person, "10000").contains("1 of 1"));
    assert!(looks_for(&mut person, "left out").contains("not found"));
    let end = person.press(Code::End);
    assert!(end.contains("20000") && end.contains("[you are now in /tmp]"), "{end}");
    person.app.take_effects();
    person.press(Code::Char('c'));
    let copied = person.app.take_effects();
    assert!(
        matches!(&copied[..], [Effect::Copy { text, .. }] if text.lines().count() == 20_000),
        "all of it"
    );
    person.waits(60_000);
    person.screen();
    assert_eq!(asked(&mut person), None, "once is enough");
}

/// Keys come as they are typed, also before the file is read and before the next frame is drawn. What they look for
/// is shown all the same.
#[test]
fn a_search_quicker_than_the_file_finds_its_place() {
    let words = "/10000";
    for before in 0..=words.len() {
        let mut person = Person::with_agents(0);
        prints_twenty_thousand(&mut person, false, true);
        person.ctrl('o');
        let mut keys = words.chars().map(|letter| Input::Key(Key::new(Code::Char(letter))));
        keys.by_ref().take(before).for_each(|key| person.app.input(key));
        person.app.output_is_read("o", Ok(file_of(20_000)));
        keys.for_each(|key| person.app.input(key));
        let screen = person.screen();
        let is_there = ["1 of 1", "9999", "10001"].iter().all(|words| screen.contains(words));
        assert!(is_there, "{before} keys before the file: {screen}");
    }
}

/// Whoever has gone to the end before the file was read stays there.
#[test]
fn a_slow_file_moves_nobody() {
    let mut person = Person::with_agents(0);
    prints_twenty_thousand(&mut person, false, true);
    person.ctrl('o');
    let end = person.press(Code::End);
    person.app.output_is_read("o", Ok(file_of(20_000)));
    let after = person.screen();
    assert_eq!(
        after.lines().rev().skip(4).take(9).collect::<Vec<_>>(),
        end.lines().rev().skip(4).take(9).collect::<Vec<_>>()
    );
}

/// What isn't there any more is said at its place, with how much it is, and the row promises less from then on.
#[test]
fn what_is_missing_is_said_at_its_place() {
    let mut person = Person::with_agents(0);
    prints_twenty_thousand(&mut person, true, true);
    let screen = person.screen();
    assert!(screen.contains("stopped after 4.3s") && !screen.contains("It had printed"), "{screen}");
    person.ctrl('o');
    assert!(asked(&mut person).is_some(), "of a stopped one, too");
    person.app.output_is_read("o", Err("is gone".into()));
    let gone = looks_for(&mut person, "missing");
    assert!(gone.contains("19970 lines are missing here. They were in /out/a.txt, which is gone"), "{gone}");
    assert!(!gone.contains("left out") && gone.contains("19981"), "{gone}");
    let screen = person.press(Code::Escape);
    assert!(screen.contains("more lines    ctrl+o to read a part of them"), "{screen}");

    // The file took no more after 5,000 lines.
    let mut person = Person::with_agents(0);
    prints_twenty_thousand(&mut person, false, false);
    assert!(person.screen().contains("ctrl+o to read a part of them"));
    person.ctrl('o');
    person.app.output_is_read("o", Ok(file_of(5_000)));
    let screen = looks_for(&mut person, "missing");
    let says = "14980 lines are missing here. Only the first ones were kept, in /out/a.txt";
    assert!(screen.contains(says) && screen.contains("5000") && screen.contains("19981"), "{screen}");
}

/// What a tool of a server answered is cut in the same way, and says no number.
#[test]
fn the_page_of_a_server_reads_its_file_too() {
    let answers = || {
        let mut person = Person::with_agents(0);
        person.size = (90, 40);
        let text = "first\n\n[90000 characters left out. The whole result is in /out/o.txt]\n\nlast";
        let display = json!({"file": "/out/o.txt", "saved": {"bytes": 95_000, "all": true}});
        calls(&mut person, "o", "mcp__shop__list", json!({}), text, display);
        person.ctrl('o');
        assert_eq!(asked(&mut person).as_deref(), Some("/out/o.txt"));
        person
    };
    let mut person = answers();
    person.app.output_is_read("o", Ok(file_of(18_000)));
    let screen = looks_for(&mut person, "12345");
    assert!(screen.contains("1 of 1") && !screen.contains("left out"), "{screen}");
    let mut person = answers();
    person.app.output_is_read("o", Err("is gone".into()));
    let screen = person.screen();
    assert!(screen.contains("Lines are missing here. They were in /out/o.txt, which is gone"), "{screen}");
    assert!(!screen.contains("left out") && screen.contains("first") && screen.contains("last"), "{screen}");
}

/// The file is complete when the command has ended, and nobody who reads along has to press anything.
#[test]
fn a_page_that_is_open_gets_the_rest_at_the_end() {
    let mut person = Person::with_agents(0);
    own_begins(&mut person, "o", "seq 1 20000");
    for from in (1..=60_000).step_by(1_000) {
        let lines: String = (from..from + 1_000).map(|n| format!("{n}\n")).collect();
        person.sees(None, json!({"type": "tool_output_delta", "call_id": "o", "text": lines}));
    }
    let page = person.ctrl('o');
    assert!(page.contains("60000"), "{page}");
    assert_eq!(asked(&mut person), None);
    let top = person.press(Code::Home);
    assert!(top.contains("lines before this come when it ends"), "{top}");
    person.press(Code::Escape);
    let output = "19981\n[… 19980 lines, 100 KB left out. The whole output is in /out/a.txt …]\n\n20000\n";
    person.ctrl('o');
    person.sees(
        None,
        json!({"type": "own_finished", "id": "o", "how": "ended", "exit_code": 0, "output": output, "duration_ms": 9,
            "display": {"file": "/out/a.txt", "left_out": {"lines": 19_998, "after": 1}}}),
    );
    assert_eq!(asked(&mut person).as_deref(), Some("/out/a.txt"));
}

/// 2W4: what the person stopped is stopped in the same words, whoever had begun it, and nothing of it is red.
#[test]
fn what_was_stopped_did_not_fail() {
    let stop = |display: Value| {
        let mut person = Person::with_agents(0);
        let call = json!({"id": "c", "name": "Bash", "arguments": "{\"command\":\"make\"}"});
        person.sees(
            None,
            json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": ""}),
        );
        let text = "Interrupted by the user; it may have partly run: stopped after 4 s. It had printed:\none";
        let result = json!({"call_id": "c", "content": [{"type": "text", "text": text}], "is_error": true});
        person.sees(
            None,
            json!({"type": "tool_finished", "call_id": "c", "result": result, "duration_ms": 4_300, "display": display}),
        );
        person.screen()
    };
    for display in [
        json!({"stopped": true, "words": "one"}),
        json!({"stopped": true, "words": ""}),
        json!({"stopped": true}),
    ] {
        let screen = stop(display);
        assert!(screen.contains("stopped after 4.3s") && !screen.contains("failed"), "{screen}");
        assert!(!screen.contains("Interrupted by"), "{screen}");
    }
    assert!(stop(json!({})).contains("failed"));
}

/// A paste goes to the line that has the keyboard: the search in the conversation, and that in the earlier
/// prompts. What was being written stays as it was, and a `!` in front makes no command of it.
#[test]
fn a_paste_in_a_search_is_looked_for() {
    let mut person = Person::with_agents(0);
    person.sees(None, message("assistant", "Here is the needle!"));
    person.turn_ends();
    person.types("/search");
    person.press(Code::Enter);
    person.app.input(Input::Paste("needle!\nand more\n".into()));
    let screen = person.screen();
    assert!(screen.contains("/needle!") && screen.contains("1 of 1"), "{screen}");
    person.press(Code::Escape);
    person.press(Code::Escape);
    person.app.input(Input::Paste("!make".into()));
    assert!(person.screen().contains("!   make"), "{}", person.screen());

    let mut person = Person::with_agents(0);
    for earlier in ["the first one", "the second one"] {
        person.types(earlier);
        person.press(Code::Enter);
    }
    person.types("half a tho");
    person.ctrl('r');
    person.app.input(Input::Paste("first\n".into()));
    let screen = person.screen();
    assert!(screen.contains("the first one") && !screen.contains("the second one"), "{screen}");
    assert!(person.press(Code::Escape).contains("half a tho"), "{}", person.screen());
}

/// 2A18: the page says which call of how many it is, and `l` opens the list of them, where Enter goes to another.
#[test]
fn a_call_is_found_in_the_list_of_all() {
    let mut person = Person::with_agents(0);
    person.size = (100, 30);
    calls(&mut person, "c1", "Read", json!({"file_path": "map.txt"}), "a road", Value::Null);
    let alone = person.ctrl('o');
    assert!(alone.contains("a road") && !alone.contains("1 of 1") && !alone.contains("l list"), "{alone}");
    person.press(Code::Escape);
    calls(&mut person, "c2", "Read", json!({"file_path": "sea.txt"}), "a boat", Value::Null);
    calls(&mut person, "c3", "Bash", json!({"command": "make"}), "all is made", Value::Null);
    let newest = person.ctrl('o');
    assert!(newest.contains("3 of 3") && newest.contains("←→ other calls    l list"), "{newest}");
    assert!(person.press(Code::Left).contains("2 of 3"));
    let list = person.press(Code::Char('l'));
    for words in ["Calls", "map.txt", "sea.txt", "make", "enter open"] {
        assert!(list.contains(words), "{words}: {list}");
    }
    person.waits(1_000);
    person.press(Code::Up);
    let first = person.press(Code::Enter);
    assert!(
        first.contains("Read map.txt") && first.contains("1 of 3") && first.contains("a road"),
        "{first}"
    );
}

/// The numbers follow the conversation at once: a command of the person's own that comes while the page or the list is
/// open, and a step back that takes one away.
#[test]
fn the_number_of_calls_is_never_an_old_one() {
    let mut person = Person::with_agents(0);
    person.size = (100, 30);
    calls(&mut person, "c1", "Read", json!({"file_path": "map.txt"}), "a road", Value::Null);
    let before = person.last_event() + 1;
    person.sees(None, message("user", "And now the sea."));
    calls(&mut person, "c2", "Read", json!({"file_path": "sea.txt"}), "a boat", Value::Null);
    assert!(person.ctrl('o').contains("2 of 2"));
    own_begins(&mut person, "own1", "ls harbour");
    assert!(person.screen().contains("2 of 2"), "it has printed nothing yet");
    own_ends(&mut person, "own1", "a ship");
    assert!(person.screen().contains("2 of 3"), "{}", person.screen());
    let list = person.press(Code::Char('l'));
    assert!(list.contains("ls harbour") && list.contains("sea.txt"), "{list}");
    own_begins(&mut person, "own2", "ls beach");
    own_ends(&mut person, "own2", "a shell");
    let list = person.screen();
    assert!(list.contains("ls beach"), "{list}");
    person.sees(None, json!({"type": "rewound", "to_event": before, "files": []}));
    let list = person.screen();
    assert!(list.contains("map.txt") && !list.contains("sea.txt") && !list.contains("ls beach"), "{list}");
}

/// 3W3, 4S5: what it has thought stands in one row, cut behind a word, and the clock and the key in it don't move.
#[test]
fn a_thought_has_one_row() {
    let thought = "Let me read it. Also note \"make two separate edits in one turn\", so use Edit with an array of edits. ";
    for width in [60, 90, 120] {
        let mut person = Person::with_agents(0);
        person.size = (width, 40);
        let mut places = Vec::new();
        for piece in thought.split_inclusive(' ') {
            person.sees(None, json!({"type": "reasoning_delta", "text": piece}));
            let screen = person.screen();
            assert_eq!(screen.matches("Thinking").count(), 1, "{screen}");
            let row = screen.lines().find(|row| row.contains("Thinking")).unwrap().to_owned();
            places.push(row.find("esc stop").unwrap());
            if let Some((_, said)) = row.split_once("esc stop") {
                let said = said.trim().trim_end_matches('…');
                let is_whole = |rest: &str| rest.is_empty() || rest.starts_with(' ');
                let rest = thought.split_once(said).map_or("", |(_, rest)| rest);
                assert!(
                    said.is_empty() || thought.contains(said) && is_whole(rest),
                    "{width}: {said:?} ends in a word\n{screen}"
                );
            }
        }
        places.dedup();
        assert_eq!(places.len(), 1, "the key stays in its place at {width}: {places:?}");
        person.waits(2_000);
        assert!(person.screen().contains("esc stop    Also note"), "{width}\n{}", person.screen());
    }
    // With all details it is there in full, and still only one row says that it thinks.
    let mut person = Person::with_agents(0);
    person.types("/view verbose");
    person.press(Code::Enter);
    person.sees(None, json!({"type": "reasoning_delta", "text": thought}));
    let screen = person.screen();
    assert!(screen.contains("Let me read it.") && screen.matches("Thinking").count() == 1, "{screen}");
}
