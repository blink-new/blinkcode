//! A command writes over every file of the project, and so over Git's own. `/undo` in the real program, and then Git is
//! asked whether all is as before.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{fs, path::Path, process::Command};

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{Marks as _, has_begun, is_chosen, is_idle},
};
use serde_json::json;
use support::{person::*, *};

/// The one with which it was found.
const WRITE_OVER_ALL: &str = r#"find . -type f -exec sh -c 'echo gone > "$1"' _ {} \; 2>/dev/null"#;
/// Nobody is asked. On Windows, where no sandbox holds the command back, Git's settings are written over as well.
const FREELY: &[&str] = &["--permission-mode", "bypass"];

fn git(root: &Path, args: &[&str]) -> String {
    let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
    // The folder can lie in another repository, which must not answer for it.
    let done =
        Command::new("git").arg("--git-dir=.git").args(who).args(args).current_dir(root).output().unwrap();
    format!("{} {args:?}\n{}", done.status, String::from_utf8_lossy(&done.stdout))
}

/// Two commits, a branch, a tag, and work that isn't committed. With `is_packed` as in a clone.
fn fill(root: &Path, is_packed: bool) {
    let run = |args: &[&str]| {
        let said = git(root, args);
        // "exit status: 0", and on Windows "exit code: 0".
        assert!(said.lines().next().unwrap().contains(": 0 "), "{said}");
    };
    assert!(
        Command::new("git").args(["init", "-q", "-b", "main"]).current_dir(root).status().unwrap().success()
    );
    run(&["config", "core.autocrlf", "false"]);
    for (name, text) in [("README.md", "# App\n"), ("main.rs", "fn main() {}\n")] {
        fs::write(root.join(name), text).unwrap();
        run(&["add", name]);
        run(&["commit", "-q", "-m", name]);
    }
    run(&["branch", "other", "HEAD~1"]);
    run(&["tag", "first", "HEAD~1"]);
    if is_packed {
        run(&["gc", "-q"]);
    }
    fs::write(root.join("main.rs"), "fn main() { /* work of a day */ }\n").unwrap();
}

/// What a person asks Git for.
fn said_by_git(root: &Path) -> String {
    let asks: [&[&str]; 5] = [
        &["status", "--porcelain", "--branch"],
        &["log", "--all", "--format=%H %D %s"],
        &["branch", "--all", "--verbose"],
        &["reflog"],
        &["fsck", "--full"],
    ];
    asks.map(|args| git(root, args)).join("\n")
}

fn begin(stage: &Stage) -> Terminal {
    let terminal = open(stage, FREELY, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal
}

fn turn(stage: &Stage, terminal: &Terminal, command: &str) {
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", json!({"command": command}))]));
    stage.model.push(Reply::text("Did it."));
    say(terminal, "do it");
    terminal.wait_for("Did it.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
}

fn undo(terminal: &Terminal) {
    say(terminal, "/undo");
    terminal.wait_until("the plan to take keys", |screen| is_chosen(screen, "1 ")).unwrap();
    terminal.press(Key::Enter).unwrap();
    let is_back = |screen: &str| !screen.contains("Did it.") && screen.marks("do it");
    terminal.wait_until("the prompt to be back in the input line", is_back).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
}

/// F-0514
#[tokio::test(flavor = "multi_thread")]
async fn git_is_as_before_when_a_command_wrote_over_every_file() {
    for is_packed in [false, true] {
        let stage = Stage::new([]).await;
        let root = stage.project.path();
        fill(root, is_packed);
        let before = said_by_git(root);
        assert!(
            before.contains("main.rs") && before.contains("other") && !before.contains("128"),
            "{before}"
        );
        let terminal = begin(&stage);
        turn(&stage, &terminal, WRITE_OVER_ALL);
        assert_eq!(stage.read("README.md"), "gone\n");
        assert_ne!(said_by_git(root), before);
        undo(&terminal);
        assert_eq!(said_by_git(root), before, "packed: {is_packed}");
        assert_eq!(stage.read("main.rs"), "fn main() { /* work of a day */ }\n");
        assert_eq!(leave(terminal), 0);
    }
}

/// Up to 0.1.5 an undo left the branches and the index as the command had written them. Whoever has that damage goes back
/// into the session: `/redo` and once more `/undo` bring Git's folder from the copy.
#[tokio::test(flavor = "multi_thread")]
async fn a_repository_that_an_earlier_version_left_broken_comes_back() {
    for is_packed in [false, true] {
        let stage = Stage::new([]).await;
        let root = stage.project.path();
        fill(root, is_packed);
        let before = said_by_git(root);
        let terminal = begin(&stage);
        turn(&stage, &terminal, WRITE_OVER_ALL);
        undo(&terminal);
        assert_eq!(leave(terminal), 0);
        let mut open_folders = vec![root.join(".git")];
        while let Some(folder) = open_folders.pop() {
            for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
                let (name, path) = (entry.file_name(), entry.path());
                if path.is_dir() && name != "objects" {
                    open_folders.push(path);
                } else if path.is_file() && path != root.join(".git/HEAD") {
                    fs::write(path, "gone\n").unwrap();
                }
            }
        }
        assert_ne!(said_by_git(root), before);
        assert!(comes_back_by_redo_and_undo(&stage) == before, "packed: {is_packed}\n{}", said_by_git(root));
    }
}

fn comes_back_by_redo_and_undo(stage: &Stage) -> String {
    let terminal = open(stage, &[FREELY, &["--continue"]].concat(), &[]);
    terminal.wait_for("/redo returns to where you were").unwrap();
    // The prompt that was taken back waits there.
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/redo");
    terminal.wait_for("Did it.").unwrap();
    assert_eq!(stage.read("README.md"), "gone\n");
    undo(&terminal);
    assert_eq!(leave(terminal), 0);
    assert_eq!(stage.read("README.md"), "# App\n");
    said_by_git(stage.project.path())
}
