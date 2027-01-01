//! Small things that somebody who used it stumbled over.

mod support;

use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Input, Key, Mouse, MouseKind};
use serde_json::json;
use support::*;

fn line_with<'a>(screen: &'a str, words: &str) -> &'a str {
    let found = screen.lines().find(|line| line.contains(words));
    found.unwrap_or_else(|| panic!("{words:?} is not on\n{screen}"))
}

fn column(screen: &str, words: &str) -> usize {
    let line = line_with(screen, words);
    line[..line.find(words).unwrap_or(0)].chars().count()
}

/// What a command of the person printed begins under the command.
#[test]
fn output_of_ones_own_command_stands_on_its_edge() {
    let mut person = Person::with_agents(0);
    person.sees(None, json!({"type": "own_started", "id": "own1", "command": "ls"}));
    person.sees(None, json!({"type": "tool_output_delta", "call_id": "own1", "text": "early.txt\n"}));
    let running = person.screen();
    assert_eq!(column(&running, "early.txt"), column(&running, "ls"), "{running}");
    person.sees(
        None,
        json!({"type": "own_finished", "id": "own1", "how": "ended", "exit_code": 0, "output": "a.txt\nb.txt",
            "duration_ms": 20}),
    );
    let screen = person.screen();
    assert_eq!(column(&screen, "b.txt"), column(&screen, "ls"), "{screen}");
}

/// The key says what it does to the file that is marked.
#[test]
fn enter_closes_a_file_that_is_open() {
    let mut person = Person::with_agents(0);
    let file = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-one\n+two\n";
    person.app.show_changes(&blinkcode_tui::Since::Commit, Ok(Some(file.into())));
    assert!(person.screen().contains("enter fold"), "{}", person.screen());
    person.waits(1_000);
    person.screen();
    assert!(person.press(Code::Enter).contains("enter unfold"));
}

/// Many files have the same name, so a question names the folder in the project. Outside of it, all of the path.
#[test]
fn a_question_names_the_file_with_its_folder() {
    let mut person = Person::with_agents(0);
    person.sees(
        None,
        json!({"type": "session_started", "session_id": "s", "cwd": "/work/shop", "model": "a/big",
            "permission_mode": "default", "version": "0.1.0"}),
    );
    for (path, shown) in [
        ("/work/shop/src/http/mod.rs", "Change src/http/mod.rs?"),
        ("/work/shop/a.txt", "Change a.txt?"),
        ("/home/tester/.zshrc", "Change /home/tester/.zshrc?"),
        (
            "/home/tester/a-folder-with-a-long-name/one-more-with-a-long-name/of-them/notes.txt",
            "Change notes.txt?",
        ),
    ] {
        person.sees(
            None,
            json!({"type": "permission_requested", "request_id": path, "reason": "no rule",
                "call": {"id": "c", "name": "Write", "arguments": "{}"},
                "access": {"kind": "write", "paths": [path]}}),
        );
        let screen = person.screen();
        assert!(screen.contains(shown), "{shown}: {screen}");
        person.sees(
            None,
            json!({"type": "permission_resolved", "request_id": path, "allowed": false, "by": "user"}),
        );
    }
}

/// 3N4: only the program's own backticks are markup in an approval question.
#[test]
fn a_permission_reason_keeps_literal_backticks() {
    for (access, reason, shown) in [
        (
            json!({"kind":"execute","command":"echo `date`","cwd":"/work"}),
            "`echo `date`` runs",
            "`echo `date`` runs",
        ),
        (json!({"kind":"write","paths":["a", "b`v1`"]}), "Changes b`v1`", "Changes b`v1`"),
        (json!({"kind":"read","paths":["a`b"]}), "Reads `a`b`", "Reads `a`b`"),
        (json!({"kind":"execute","command":"date","cwd":"/work"}), "`date` runs", "date runs"),
    ] {
        let mut person = Person::with_agents(0);
        person.sees(
            None,
            json!({"type":"permission_requested", "request_id":"p", "reason":reason,
                "call":{"id":"c", "name":"Bash", "arguments":"{}"}, "access":access}),
        );
        let screen = person.screen();
        assert!(line_with(&screen, "Why").contains(shown), "{screen}");
    }
}

/// While somebody is asked the time is theirs.
#[test]
fn the_clock_of_a_turn_rests_while_a_question_waits() {
    let mut person = Person::with_agents(0);
    person.waits(5_000);
    assert!(line_with(&person.screen(), "esc stop").contains(" 5s"));
    person.asks(None, "p", "make");
    person.screen();
    person.waits(60_000);
    person.press(Code::Enter);
    let screen = person.screen();
    assert!(line_with(&screen, "esc stop").contains("Thinking    5s"), "{screen}");
    person.waits(2_000);
    assert!(line_with(&person.screen(), "esc stop").contains(" 7s"));
}

/// Code in what a reviewer says has its color, and no signs around it.
#[test]
fn a_review_shows_code_as_code() {
    let mut person = Person::with_agents(0);
    let receipt = json!({"checks": [], "unproved": [], "files": {"changed": 1, "created": 0, "deleted": 0,
        "lines_added": 1, "lines_removed": 1}, "usage": {"input": 1, "cache_read": 0, "cache_write": 0, "output": 1, "reasoning": 0},
        "review": {"passed": true, "summary": "It gives `n` back, and one ` alone stays."}});
    person.sees(None, json!({"type": "turn_receipt", "turn": 1, "receipt": receipt}));
    person.turn_ends();
    let screen = person.screen();
    assert!(screen.contains("It gives n back, and one ` alone stays."), "{screen}");
}

/// Under the head stands what the turn began with, until the next prompt is in sight.
#[test]
fn an_earlier_prompt_goes_when_the_next_one_is_in_sight() {
    let mut person = Person::with_agents(0);
    person.size = (90, 30);
    let long: String = (1..=40).map(|n| format!("- point {n}\n")).collect();
    person.sees(None, message("assistant", &long));
    assert!(person.screen().contains("split the work"));
    person.sees(None, message("user", "and now this"));
    let screen = person.screen();
    assert!(screen.contains("and now this") && !screen.contains("split the work"), "{screen}");
}

/// Who has scrolled up sees that there is more, and a click leads there.
#[test]
fn a_quiet_sign_leads_down_again() {
    let mut person = Person::with_agents(0);
    let long: String = (1..=60).map(|n| format!("- point {n}\n")).collect();
    person.sees(None, message("assistant", &long));
    // While it works, the row that says so says this too.
    let above = person.press(Code::PageUp);
    assert!(above.contains("esc jump to latest") && !above.contains("↓ end"), "{above}");
    person.press(Code::PageDown);
    person.sees(None, json!({"type": "turn_finished", "turn": 1, "outcome": "done", "duration_ms": 5}));
    let end = person.screen();
    assert!(!end.contains("↓ end"), "{end}");
    let above = person.press(Code::PageUp);
    assert!(above.contains("↓ end"), "{above}");
    let row = above.lines().position(|line| line.contains("↓ end")).unwrap_or(0);
    let col = column(&above, "↓ end");
    person.app.input(Input::Mouse(Mouse { kind: MouseKind::Press, col, row }));
    assert_eq!(person.screen(), end);
}

/// In a narrow window a name loses its end and never its beginning.
#[test]
fn a_long_name_of_a_model_loses_its_end() {
    let mut person = Person::new();
    let name = "deepseek-v4.1-flash-1214-with-a-long-name";
    person.sees(None, json!({"type": "model_changed", "model": name}));
    person.sees(None, message("user", "hi"));
    for (cols, shown) in [(60, "deepseek-v4."), (50, "deepsee"), (100, name)] {
        person.size = (cols, 24);
        let screen = person.screen();
        assert!(screen.contains(shown) && screen.contains("Ask first on"), "{cols}: {screen}");
    }
}

/// `?` in a usual window: the keys that matter first, all of them at once, and the title once.
#[test]
fn the_keys_fit_into_a_usual_window() {
    // A Mac has one key more, and Windows has no Ctrl+Z.
    let count = 25 + usize::from(cfg!(target_os = "macos")) - usize::from(cfg!(windows));
    for (size, columns) in [((80, 24), 2), ((120, 36), 3)] {
        let mut person = Person::with_agents(0);
        person.size = size;
        let page = person.types("?");
        assert_eq!(page.matches("Keys").count(), 1, "{page}");
        assert!(!page.contains("more ↓") && page.contains("more in /help"), "{page}");
        for words in [
            "enter        send",
            "clear or go back",
            "show all",
            "change the mode",
            "alt+x twice  stop all agents",
            "save draft",
            "change how long it thinks",
            #[cfg(unix)]
            "pause and go to the shell",
        ] {
            assert!(page.contains(words), "{words} at {size:?}: {page}");
        }
        let from = page.lines().position(|line| line.contains("enter        send"));
        let rows = page.lines().skip(from.unwrap_or(0)).take_while(|line| !line.trim().is_empty()).count();
        assert_eq!(rows, count.div_ceil(columns), "{page}");
    }
    let mut person = Person::with_agents(0);
    person.size = (50, 20);
    assert!(person.types("?").contains("more ↓"));
}

/// F-0648, 2N13: both pages put the same verbs next to the same keys.
#[test]
fn shortcuts_read_the_same_in_both_places() {
    let mut person = Person::with_agents(0);
    person.size = (120, 70);
    let quick = person.types("?");
    person.press(Code::Escape);
    person.types("/help");
    let help = person.press(Code::Enter);
    for (key, label) in [
        ("esc esc", "clear or go back"),
        ("ctrl+s", "save draft"),
        ("alt+t", "change how long it thinks"),
        ("alt+o", "switch views"),
        #[cfg(unix)]
        ("ctrl+z", "pause and go to the shell"),
        #[cfg(target_os = "macos")]
        ("cmd+v", "paste text"),
        #[cfg(target_os = "macos")]
        ("ctrl+v", "paste an image"),
        #[cfg(not(target_os = "macos"))]
        ("ctrl+v", "paste text or an image"),
    ] {
        for page in [&quick, &help] {
            let line = line_with(page, key);
            assert!(line.contains(label), "{key} {label}: {line}\n{page}");
        }
    }
    for note in ["empty prompt", "outside the sandbox", "tmux", "ctrl+j", "ctrl+y"] {
        assert!(help.contains(note), "{note}: {help}");
    }
}

/// 3F8: a new session has nothing to go back to. A draft and a previous turn behave differently.
#[test]
fn two_escapes_clear_a_draft_or_go_back() {
    let mut person = Person::new();
    assert!(!person.screen().contains("esc esc"));
    person.types("unfinished");
    assert!(person.press(Code::Escape).contains("esc again clear prompt"));
    assert!(!person.press(Code::Escape).contains("unfinished"));
    assert!(person.press(Code::Up).contains("unfinished"));

    let mut person = Person::with_agents(0);
    person.turn_ends();
    assert!(person.press(Code::Escape).contains("earlier prompt"));
    let list = person.press(Code::Escape);
    assert!(list.contains("Go back") && list.contains("split the work"), "{list}");
}

/// 3N4: display inline code in messages without interpreting literal input, paths or shell commands.
#[test]
fn messages_show_code_and_leave_literal_text_alone() {
    let mut person = Person::new();
    person.types("/statusline session");
    let hints = person.screen();
    assert!(hints.contains("Session ID for --resume"), "{hints}");

    let mut person = Person::new();
    person.app.say("Run `ollama serve`.");
    assert!(person.screen().contains("Run ollama serve."));
    person.types("echo `date`");
    assert!(person.screen().contains("echo `date`"));

    let mut person = Person::with_agents(0);
    person.sees(
        None,
        json!({"type": "error", "kind": "internal", "message": "Set `baseUrl` under `providers`."}),
    );
    person.app.say("Did you mean `screen.notify`?");
    let shown = person.screen();
    assert!(
        shown.contains("Set baseUrl under providers.") && shown.contains("Did you mean screen.notify?"),
        "{shown}"
    );
    person.asks(None, "p", "echo `date`");
    assert!(person.screen().contains("echo `date`"));
}

/// F-0648: custom keys use the same names and replace the default on both pages.
#[test]
fn both_pages_explain_custom_keys_and_when_option_is_needed() {
    let mut person = Person::with_agents(0);
    person.size = (100, 80);
    person.app.without_alt();
    person.app.set_shortcuts(r#"{"ctrl+g":"aside"}"#);
    let quick = person.types("?");
    person.press(Code::Escape);
    person.types("/help");
    let help = person.press(Code::Enter);
    for page in [&quick, &help] {
        assert!(line_with(page, "ctrl+g").contains("save draft"), "{page}");
        assert!(!page.contains("open your editor"), "{page}");
    }
    assert!(!quick.contains("alt+"), "{quick}");
    assert!(
        help.contains("Option") && line_with(&help, "alt+t").contains("change how long it thinks"),
        "{help}"
    );
}

/// 2F22: while it works, the field says what Enter and Tab do with what is written, and both do that. A view that isn't the
/// usual one has its name in the last row, as long as it is on.
#[test]
fn what_enter_and_tab_do_while_it_works() {
    let words = "ctrl+x ctrl+s now    tab after this";
    let mut person = Person::with_agents(0);
    person.sent();
    assert!(!person.screen().contains(words), "nothing is written yet");
    let screen = person.types("and the tests");
    assert!(line_with(&screen, "and the tests").contains(words), "{screen}");
    person.press(Code::Tab);
    assert_eq!(person.sent(), [], "it waits");
    person.types("now this");
    person.press(Code::Enter);
    assert_eq!(person.sent().len(), 1);
    // A long one needs the row for itself, and a command goes its own way.
    let screen = person.types(&"word ".repeat(14));
    assert!(!screen.contains(words), "{screen}");
    person.ctrl('u');
    assert!(!person.types("/usage").contains(words));
    let mut person = Person::new();
    assert!(!person.types("hello").contains(words), "nothing works");

    let alt = |letter| Key { alt: true, ..Key::new(Code::Char(letter)) };
    let mut person = Person::with_agents(0);
    for (view, is_there) in [("verbose view", true), ("focus view", true), ("verbose view", false)] {
        person.press(alt('o'));
        person.waits(60_000);
        let screen = person.screen();
        assert_eq!(screen.contains(view), is_there, "{view}\n{screen}");
    }
    assert!(!person.screen().contains(" view"), "{}", person.screen());
}

/// 4S10: the list of calls opens with the mark on the last one. That row was never in the window, and the mark with it.
#[test]
fn the_last_call_of_a_long_list_can_be_seen() {
    for rows in [24, 36] {
        let mut person = Person::with_agents(0);
        person.size = (100, rows);
        for n in 1..=40 {
            let (id, command) = (format!("c{n}"), format!("make part{n:02}"));
            let call = json!({"id": id, "name": "Bash", "arguments": "{}"});
            let access = json!({"kind": "execute", "command": command, "cwd": "/work/shop"});
            person.sees(None, json!({"type": "tool_started", "call": call, "access": access, "title": ""}));
            let result = json!({"call_id": id, "content": [{"type": "text", "text": "done"}]});
            person.sees(
                None,
                json!({"type": "tool_finished", "call_id": id, "result": result, "duration_ms": 20}),
            );
        }
        person.screen();
        person.ctrl('o');
        let screen = person.press(Code::Char('l'));
        let marked =
            |screen: &str, name: &str| screen.lines().any(|row| row.marks("Run") && row.contains(name));
        assert!(marked(&screen, "part40"), "{screen}");
        assert!(!screen.contains("more ↓"), "{screen}");
        person.press(Code::Up);
        let screen = person.press(Code::Down);
        assert!(marked(&screen, "part40"), "{screen}");
    }
}

/// 4S13: a file that is read in pieces has a row for each, and each says which lines it is about.
#[test]
fn a_read_says_which_lines() {
    let mut person = Person::with_agents(0);
    let reads = [
        (json!({"file_path": "a.js"}), "a.js"),
        (json!({"file_path": "a.js", "offset": 360, "limit": 51}), "a.js lines 360-410"),
        (json!({"file_path": "a.js", "offset": 90}), "a.js from line 90"),
        (json!({"file_path": "a.js", "offset": -20, "limit": 20}), "a.js"),
    ];
    for (n, (arguments, shown)) in reads.into_iter().enumerate() {
        let call = json!({"id": format!("c{n}"), "name": "Read", "arguments": arguments.to_string()});
        person.sees(
            None,
            json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": ""}),
        );
        let screen = person.screen();
        let row = screen.lines().rfind(|row| row.contains("Read  ")).unwrap_or_default();
        assert_eq!(
            row.trim().trim_start_matches("Read").trim().trim_end_matches("0s").trim(),
            shown,
            "{screen}"
        );
    }
}

/// 4S14: what a command came to stands at its end, so its page opens there. A file begins at its beginning.
#[test]
fn the_page_of_a_command_opens_at_its_end() {
    for (name, arguments, at_end) in
        [("Bash", json!({"command": "make test"}), true), ("Read", json!({"file_path": "a.js"}), false)]
    {
        let mut person = Person::with_agents(0);
        let call = json!({"id": "c", "name": name, "arguments": arguments.to_string()});
        person.sees(
            None,
            json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": ""}),
        );
        let text: String = (1..=90).map(|n| format!("row {n:02} of it\n")).collect();
        let result = json!({"call_id": "c", "content": [{"type": "text", "text": text}]});
        person.sees(
            None,
            json!({"type": "tool_finished", "call_id": "c", "result": result, "duration_ms": 20}),
        );
        person.screen();
        let screen = person.ctrl('o');
        assert_eq!(screen.contains("row 90"), at_end, "{screen}");
        assert_eq!(screen.contains("row 01"), !at_end, "{screen}");
    }
}

/// 4S12: under a command that failed stands what went wrong, and not the trace at the end of its output.
#[test]
fn a_failed_command_shows_what_went_wrong() {
    let mut person = Person::with_agents(0);
    person.size = (100, 30);
    let call = json!({"id": "c", "name": "Bash", "arguments": json!({"command": "npx mocha"}).to_string()});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": ""}));
    let text = "  20 passing (9ms)\n  1 failing\n\n  1) utils\n       should name the values:\n\n      \
        AssertionError [ERR_ASSERTION]: The input did not match\n      at Context.<anonymous> (test/utils.js:117:12)\n\
        \n\n[exit code 1]";
    let result = json!({"call_id": "c", "is_error": true, "content": [{"type": "text", "text": text}]});
    person.sees(
        None,
        json!({"type": "tool_finished", "call_id": "c", "result": result, "duration_ms": 20, "display": {"notes": 1}}),
    );
    let screen = person.screen();
    for row in [
        "1) utils",
        "should name the values:",
        "AssertionError [ERR_ASSERTION]",
        "more lines    ctrl+o to read",
    ] {
        assert!(screen.contains(row), "{row}\n{screen}");
    }
    assert!(!screen.contains("at Context") && !screen.contains("exit code"), "{screen}");
    let begins = screen.lines().position(|row| row.contains("npx mocha")).unwrap();
    assert!(
        screen.lines().nth(begins + 5).unwrap().trim().is_empty(),
        "three rows and how many more\n{screen}"
    );
}

/// 4P38: how long a turn took that failed stands there once. What it changed is still said.
#[test]
fn a_failed_turn_says_its_time_once() {
    let after = |changed: usize| {
        let mut person = Person::with_agents(0);
        person.size = (100, 40);
        person.sees(None, json!({"type": "error", "kind": "internal", "message": "The provider says no."}));
        let files = json!({"changed": changed, "created": 0, "deleted": 0, "lines_added": changed, "lines_removed": 0});
        let usage = json!({"input": 1, "cache_read": 0, "cache_write": 0, "output": 1, "reasoning": 0});
        let receipt = json!({"checks": [], "unproved": [], "files": files, "usage": usage});
        person.sees(None, json!({"type": "turn_receipt", "turn": 1, "receipt": receipt}));
        person.sees(
            None,
            json!({"type": "turn_finished", "turn": 1, "outcome": "failed", "duration_ms": 2_000}),
        );
        person.screen()
    };
    let screen = after(0);
    assert!(screen.contains("Failed after 2.0s") && screen.matches("2.0s").count() == 1, "{screen}");
    let screen = after(1);
    assert!(screen.contains("Failed after 2.0s") && screen.contains("1 changed"), "{screen}");
}

/// 4P40: an edit that didn't fit and did at the second try is no fault any more. One that failed for good stays red.
#[test]
fn an_edit_that_was_tried_again_is_not_red() {
    let mut person = Person::with_agents(0);
    person.size = (100, 40);
    let edits = |person: &mut Person, id: &str, file: &str, fits: bool| {
        let call = json!({"id": id, "name": "Edit", "arguments": "{}"});
        let access = json!({"kind": "write", "paths": [file]});
        person.sees(None, json!({"type": "tool_started", "call": call, "access": access, "title": file}));
        let said = if fits { "Changed." } else { "old_string is in the file 2 times" };
        let result = json!({"call_id": id, "is_error": !fits, "content": [{"type": "text", "text": said}]});
        let display = json!({"path": file, "diff": "@@ -1 +1 @@\n-one\n+two\n"});
        let mut finished =
            json!({"type": "tool_finished", "call_id": id, "result": result, "duration_ms": 5});
        if fits {
            finished["display"] = display;
        }
        person.sees(None, finished);
        person.screen()
    };
    let screen = edits(&mut person, "a", "cart.js", false);
    assert!(screen.contains("failed") && screen.contains("old_string"), "{screen}");
    edits(&mut person, "b", "other.js", false);
    let screen = edits(&mut person, "c", "cart.js", true);
    assert!(screen.contains("tried again"), "{screen}");
    assert_eq!(screen.matches("old_string").count(), 1, "the other one didn't work: {screen}");
    assert_eq!(screen.matches("failed").count(), 1, "{screen}");
}

/// 4P41: a long paste that was opened says how much of it is out of sight, and the same key folds it again.
#[test]
fn an_opened_paste_says_how_much_there_is_and_folds_again() {
    let mut person = Person::with_agents(0);
    person.size = (100, 36);
    person.turn_ends();
    let lines: Vec<String> = (1..=100).map(|n| format!("line {n:03}")).collect();
    person.app.input(Input::Paste(lines.join("\n")));
    assert!(person.screen().contains("[pasted 100 lines]"), "{}", person.screen());
    let screen = person.ctrl('o');
    assert!(screen.contains("line 100") && screen.contains("88 more ↑"), "{screen}");
    assert!(screen.contains("ctrl+o fold") && !screen.contains("more ↓"), "{screen}");
    for _ in 0..30 {
        person.press(Code::Up);
    }
    let screen = person.screen();
    assert!(screen.contains("more ↑") && screen.contains("more ↓"), "{screen}");
    let screen = person.ctrl('o');
    assert!(screen.contains("[pasted 100 lines]") && !screen.contains("line 100"), "{screen}");
    // Who has changed something in it doesn't lose that.
    person.ctrl('o');
    let screen = person.types("x");
    assert!(screen.contains("line 100x") && !screen.contains("ctrl+o fold"), "{screen}");
    person.ctrl('o');
    assert!(person.press(Code::Escape).contains("line 100x"), "{}", person.screen());
}

/// 4P22: an earlier prompt with a long paste comes back as it was written, so Up goes on to the one before it.
#[test]
fn an_earlier_paste_comes_back_folded() {
    let mut person = Person::with_agents(0);
    person.size = (100, 36);
    person.turn_ends();
    person.types("the first one");
    person.press(Code::Enter);
    person.turn_ends();
    person.types("look at this ");
    let lines: Vec<String> = (1..=100).map(|n| format!("line {n:03}")).collect();
    person.app.input(Input::Paste(lines.join("\n")));
    person.press(Code::Enter);
    person.turn_ends();
    person.types("/quit");
    person.press(Code::Enter);
    person.press(Code::Escape);
    person.ctrl('u');
    let screen = person.press(Code::Up);
    assert!(screen.marks("look at this [pasted 100 lines]"), "{screen}");
    assert!(person.press(Code::Up).marks("the first one"), "{}", person.screen());
    person.press(Code::Down);
    person.sent();
    person.press(Code::Enter);
    let sent = format!("{:?}", person.sent());
    assert!(sent.contains("look at this") && sent.contains("line 100"), "all of it is sent again: {sent}");
    assert!(!person.ctrl('r').contains("/quit"), "{}", person.screen());
}

/// 4P27: the page of a command has all of it, also a script that came behind its first line.
#[test]
fn the_page_of_a_command_has_its_script() {
    let mut person = Person::with_agents(0);
    person.size = (80, 30);
    let command = "python - <<'PY'\nimport sys\nprint(\"two\", sys.argv)\nPY";
    let call = json!({"id": "c", "name": "Bash", "arguments": "{}"});
    let access = json!({"kind": "execute", "command": command, "cwd": "/work/shop"});
    person.sees(None, json!({"type": "tool_started", "call": call, "access": access, "title": ""}));
    let result = json!({"call_id": "c", "content": [{"type": "text", "text": "two ['-']"}]});
    person.sees(None, json!({"type": "tool_finished", "call_id": "c", "result": result, "duration_ms": 9}));
    person.turn_ends();
    let screen = person.screen();
    assert!(screen.contains("python - <<'PY' …") && !screen.contains("import sys"), "{screen}");
    let screen = person.ctrl('o');
    for words in ["python - <<'PY'", "import sys", "print(\"two\", sys.argv)", "two ['-']"] {
        assert!(screen.contains(words), "{words} is missing: {screen}");
    }
    assert!(screen.find("import sys") < screen.find("two ['-']"), "{screen}");
}

/// A long line of what the person ran goes on in the next rows. One without an end doesn't fill the window.
#[test]
fn long_lines_of_an_own_command_are_not_cut() {
    let mut person = Person::with_agents(0);
    person.size = (60, 30);
    person.turn_ends();
    person.sees(None, json!({"type": "own_started", "id": "own1", "command": "git show"}));
    let words: Vec<String> = (0..20).map(|n| format!("word{n:02}")).collect();
    let output = format!("{}\n{}\nend", words.join(" "), "x".repeat(5_000));
    person.sees(
        None,
        json!({"type": "own_finished", "id": "own1", "how": "ended", "exit_code": 0, "output": output,
        "duration_ms": 9}),
    );
    let screen = person.screen();
    assert!(words.iter().all(|word| screen.contains(word.as_str())) && screen.contains("end"), "{screen}");
    assert_eq!(screen.lines().filter(|row| row.contains("xxxx")).count(), 4, "{screen}");
}

/// Nobody waited for a turn that took a moment, so "12ms" below its answer says nothing.
#[test]
fn a_moment_is_no_time() {
    for (ms, shown) in [(12, "12ms"), (999, "1.0s"), (1_000, "1.0s"), (61_000, "1m 01s")] {
        let mut person = Person::with_agents(0);
        person.size = (80, 24);
        let files = json!({"changed": 0, "created": 0, "deleted": 0, "lines_added": 0, "lines_removed": 0});
        let usage = json!({"input": 1, "cache_read": 0, "cache_write": 0, "output": 1, "reasoning": 0});
        let receipt = json!({"checks": [], "unproved": [], "files": files, "usage": usage});
        person.sees(None, json!({"type": "turn_receipt", "turn": 1, "receipt": receipt}));
        person.sees(None, json!({"type": "turn_finished", "turn": 1, "outcome": "done", "duration_ms": ms}));
        let screen = person.screen();
        assert_eq!(screen.contains(shown), ms >= 1_000, "{ms}\n{screen}");
    }
}
