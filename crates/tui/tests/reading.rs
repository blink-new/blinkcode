//! What one reads: changes, thoughts, and all of what a call printed, on a page of its own.

mod support;

use blinkcode_tui::{Code, Input, Mouse, MouseKind};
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
    assert!(format!("{:?}", person.app.take_effects()).contains("Changes"), "a click shows it");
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
    person.types("/diff turn");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("changed files: 2 files, +3 −3"), "{screen}");
    let page = &screen[screen.find("2 files").unwrap()..];
    assert_eq!(page.matches("page.html").count(), 1, "{screen}");
    let at = |words: &str| page.find(words).unwrap_or_else(|| panic!("{words}: {screen}"));
    assert!(at("one") < at("three") && at("three") < at("blue"), "in the order it was done: {screen}");
    person.press(Code::Escape);

    // Without Git that is all there is to show, and nobody has to know another command for it.
    person.app.show_changes(&blinkcode_tui::Since::Commit, Ok(None));
    assert!(person.screen().contains("changed files: 2 files, +3 −3"), "{}", person.screen());
}

/// 2N9: and where nothing was changed yet, that is said.
#[test]
fn without_git_and_without_an_edit_there_is_nothing_to_show() {
    let mut person = Person::with_agents(0);
    person.app.show_changes(&blinkcode_tui::Since::Commit, Ok(None));
    let screen = person.screen();
    assert!(screen.contains("isn't in a Git repository, and no file was changed"), "{screen}");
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

    let page = person.ctrl('o');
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
    let mut page = String::new();
    (0..8).for_each(|_| page.push_str(&person.press(Code::PageDown)));
    assert!(page.contains("19700 lines, 100 KB left out. The whole output is in /out/own1.txt"), "{page}");
    // A session of an earlier version doesn't tell the number, so nobody says one.
    let (screen, _) = shown(Value::Null);
    assert!(screen.contains("More lines    ctrl+o to read them"), "{screen}");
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
    assert!(newest.contains("1 of 3   n next   N back"), "{newest}");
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
    assert!(person.types("hay").contains("1 of 1"));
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
