//! Work that begins in a home folder: nothing of ours goes through all that lies there.
#![allow(clippy::unwrap_used, reason = "a panic is a failed test")]

mod support;

use std::{fs, path::Path};

use blinkcode_testkit::{Key, Reply};
use serde_json::{Value, json};
use support::{person::*, *};

fn bash(command: &str) -> Reply {
    Reply::tool_calls(&[("c", "Bash", json!({ "command": command }))])
}

/// What undo knows of files in all projects.
fn known(stage: &Stage) -> Vec<String> {
    let folders =
        fs::read_dir(stage.home.path().join("blinkcode/data/changes")).into_iter().flatten().flatten();
    let files = folders.map(|folder| folder.path().join("undo-v1.sqlite")).filter(|file| file.exists());
    let names = |file: std::path::PathBuf| -> Vec<String> {
        let db = rusqlite::Connection::open(file).unwrap();
        let mut query = db.prepare("SELECT path FROM known").unwrap();
        query.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    };
    files.flat_map(names).collect()
}

/// A command there runs at once. Undo keeps nothing of the folder and says that it doesn't cover what the
/// command did; an edit by our own tool comes back as always.
#[tokio::test(flavor = "multi_thread")]
async fn a_home_folder_is_never_gone_through() {
    let stage = Stage::new([]).await;
    // The folder of the work is the home here.
    let home = stage.project.path().to_owned();
    let is_home = home.to_str().unwrap();
    fs::create_dir_all(home.join("Documents/private")).unwrap();
    fs::write(home.join("Documents/private/diary.md"), "dear diary\n").unwrap();
    fs::write(home.join("list.txt"), "one\n").unwrap();
    let edit = json!({"file_path": home.join("list.txt"), "old_string": "one", "new_string": "two"});
    let read = json!({"file_path": home.join("list.txt")});
    for reply in [
        bash("pwd"),
        bash("echo more > made.txt"),
        Reply::tool_calls(&[("r", "Read", read)]),
        Reply::tool_calls(&[("e", "Edit", edit)]),
        Reply::text("All done."),
    ] {
        stage.model.push(reply);
    }
    let terminal =
        open(&stage, &["--permission-mode", "bypass"], &[("HOME", is_home), ("USERPROFILE", is_home)]);
    terminal.wait_for("Ask for anything").unwrap();
    say(&terminal, "work");
    terminal.wait_for("All done.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    assert!(home.join("made.txt").exists());
    assert_eq!(fs::read_to_string(home.join("list.txt")).unwrap(), "two\n");

    say(&terminal, "/undo");
    let screen = terminal.wait_for("never looked through").unwrap();
    assert!(screen.contains("list.txt"), "{screen}");
    let takes_keys = |screen: &str| screen.lines().any(|row| row.contains("› 1") && row.contains("enter"));
    terminal.wait_until("the plan to take keys", takes_keys).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal
        .wait_until("the edit to go back", |_| fs::read_to_string(home.join("list.txt")).unwrap() == "one\n")
        .unwrap();
    let is_back = |screen: &str| screen.contains("1 file is back") && screen.contains("› work");
    terminal.wait_until("the prompt to be back in the input line", is_back).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_for("Ask for anything").unwrap();
    assert_eq!(leave(terminal), 0);
    assert_eq!(known(&stage), Vec::<String>::new());
    assert!(home.join("made.txt").exists(), "what isn't covered stays");
}

/// In a project it stays as it was: what a command deletes comes back. One that only reads doesn't even
/// begin a watch.
#[tokio::test]
async fn a_project_in_a_home_is_covered() {
    let stage = Stage::new([bash("ls && git status; pwd"), bash("rm keep.txt"), Reply::text("Gone.")]).await;
    stage.write("keep.txt", "keep me\n");
    let ended =
        stage.run(&["-p", "go", "--permission-mode", "bypass", "--output-format", "stream-json"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let receipt = ended.lines().into_iter().find(|line| line["type"] == "turn_receipt").unwrap();
    assert_eq!(receipt["receipt"]["files"]["deleted"], Value::from(1), "{receipt}");
    assert!(known(&stage).iter().all(|name| !Path::new(name).starts_with("Documents")));
}
