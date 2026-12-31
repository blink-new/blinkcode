//! Small things that somebody who used it stumbled over.

mod support;

use blinkcode_tui::{Code, Input, Mouse, MouseKind};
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
    person.app.show_changes(&blinkcode_tui::Since::Commit, Ok(file.into()));
    assert!(person.screen().contains("enter closes it"), "{}", person.screen());
    person.waits(1_000);
    person.screen();
    assert!(person.press(Code::Enter).contains("enter opens it"));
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
        ("/home/robin/.zshrc", "Change /home/robin/.zshrc?"),
        (
            "/home/robin/a-folder-with-a-long-name/one-more-with-a-long-name/of-them/notes.txt",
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

/// While somebody is asked the time is theirs.
#[test]
fn the_clock_of_a_turn_rests_while_a_question_waits() {
    let mut person = Person::with_agents(0);
    person.waits(5_000);
    assert!(line_with(&person.screen(), "esc to stop").contains(" 5s"));
    person.asks(None, "p", "make");
    person.screen();
    person.waits(60_000);
    person.press(Code::Enter);
    let screen = person.screen();
    assert!(line_with(&screen, "esc to stop").contains("Thinking    5s"), "{screen}");
    person.waits(2_000);
    assert!(line_with(&person.screen(), "esc to stop").contains(" 7s"));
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
    assert!(above.contains("esc to the newest") && !above.contains("↓ end"), "{above}");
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
    for (size, most) in [((80, 24), 12), ((120, 36), 8)] {
        let mut person = Person::with_agents(0);
        person.size = size;
        let page = person.types("?");
        assert_eq!(page.matches("Keys").count(), 1, "{page}");
        assert!(!page.contains("more ↓") && page.contains("more in /help"), "{page}");
        for words in
            ["enter        send", "read all of it", "change the mode", "alt+x twice  stop all agents"]
        {
            assert!(page.contains(words), "{words} at {size:?}: {page}");
        }
        let from = page.lines().position(|line| line.contains("enter        send"));
        let rows = page.lines().skip(from.unwrap_or(0)).take_while(|line| !line.trim().is_empty()).count();
        assert_eq!(rows, most, "{page}");
    }
    let mut person = Person::with_agents(0);
    person.size = (50, 20);
    assert!(person.types("?").contains("more ↓"));
}
