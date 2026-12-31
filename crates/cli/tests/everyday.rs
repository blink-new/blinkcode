//! Small things that somebody does every day, in the real program.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{Key, Reply};
use serde_json::{Value, json};
use support::{person::*, *};

/// F-0613: a sentence over three rows is one line in the clipboard, and code keeps its margin and has
/// no signs of ours.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn marked_text_is_copied_as_it_was_written() {
    let long = format!("Begin {}end.", "with a sentence that needs more than one row ".repeat(5));
    let code = "fn main() {\n    println!(\"hi\");\n}";
    let stage = Stage::new([Reply::text(&format!("{long}\n\n```rust\n{code}\n```\n\nDone."))]).await;
    let ssh = [("SSH_CONNECTION", "1 2 3 4"), ("SSH_TTY", "/dev/pts/1")];
    let terminal = open(&stage, ASKS, &ssh);
    terminal.wait_for("Asks first").unwrap();
    say(&terminal, "go");
    terminal.wait_for("Done.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    assert!(!terminal.screen().lines().any(|row| row.contains("Begin") && row.contains("end.")));
    mark(&terminal, "Begin", "end.");
    assert_eq!(copied(&terminal), long);
    mark(&terminal, "fn main", "Done.");
    terminal.wait_until("the code in the clipboard", |_| copied(&terminal) != long).unwrap();
    assert_eq!(copied(&terminal), format!("{code}\n\nDone."));
}

/// F-0617: one row says that it thought, with how that begins. The rest is there when somebody opens it.
#[tokio::test(flavor = "multi_thread")]
async fn thoughts_are_folded_until_somebody_opens_them() {
    let piece = |delta: Value| json!({"choices": [{"index": 0, "delta": delta}]});
    let thought = format!("{}\n\nThe bridge is older than the road.", "Two ways lead there. ".repeat(8));
    let reply = Reply::chunks(vec![
        piece(json!({"reasoning_content": thought})),
        piece(json!({"content": "Take the bridge."})),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
    ]);
    let stage = Stage::new([reply]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Asks first").unwrap();
    say(&terminal, "which way?");
    let screen = terminal.wait_for("Take the bridge.").unwrap();
    assert!(screen.contains("Thought") && !screen.contains("older than"), "{screen}");
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    terminal.press(Key::Ctrl('o')).unwrap();
    terminal.wait_for("▸").unwrap();
    for _ in 0..5 {
        if terminal.screen().contains("▸ Thought") {
            break;
        }
        terminal.press(Key::Up).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("The bridge is older than the road.").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("it to be folded", |screen| !screen.contains("older than")).unwrap();
}

/// F-0659: a whole piece of work with a question, for a screen reader. Every state has its words, and
/// what was written once is never touched again.
#[tokio::test(flavor = "multi_thread")]
async fn the_plain_screen_only_adds_lines_of_words() {
    let run = Reply::tool_calls(&[("c1", "Bash", json!({"command": "echo made > made"}))]);
    let stage = Stage::new([run, Reply::text("It is made.")]).await;
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    terminal.type_text("make it\n").unwrap();
    terminal.wait_for("Type yes to allow it once").unwrap();
    // Nobody can have read it before that.
    std::thread::sleep(std::time::Duration::from_millis(600));
    terminal.type_text("yes\n").unwrap();
    terminal.wait_for("It is made.").unwrap();
    terminal.type_text("/exit\n").unwrap();
    let mut terminal = terminal;
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    assert!(stage.project.path().join("made").exists());
    let raw = String::from_utf8(terminal.raw_output()).unwrap();
    assert!(!raw.contains('\x1b') && !raw.contains('\x08'), "{raw:?}");
    assert!(!raw.replace("\r\n", "\n").contains('\r'), "nothing goes back to the start of a line: {raw:?}");
    let signs: Vec<char> = raw.chars().filter(|sign| "─━│┃╭╮╰╯▍▌█●○◐✓✗▸›·".contains(*sign)).collect();
    assert!(signs.is_empty(), "{signs:?} in {raw}");
}
