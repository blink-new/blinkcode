//! Work that begins in a home folder: nothing of ours goes through all that lies there.
#![allow(clippy::unwrap_used, reason = "a panic is a failed test")]

mod support;

use std::{fs, path::Path};

use blinkcode_testkit::{
    Key, Reply,
    look::{Marks as _, is_chosen, is_idle},
};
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
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "work");
    terminal.wait_for("All done.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert!(home.join("made.txt").exists());
    assert_eq!(fs::read_to_string(home.join("list.txt")).unwrap(), "two\n");

    // 4P36: the page says the same, before somebody misses a file there.
    say(&terminal, "/diff");
    wait_for_words(&terminal, "aren't listed here, because this is your home folder. Edits are.");
    // The sentence is there at once, and the files a moment later.
    let screen = terminal.wait_for("list.txt").unwrap();
    assert!(screen.contains("list.txt") && !screen.contains("made.txt  "), "{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the page to close", |screen| !screen.contains("esc back")).unwrap();

    say(&terminal, "/undo");
    wait_for_words(&terminal, "because this is your home folder. Edits can.");
    let screen = terminal.screen();
    assert!(screen.contains("list.txt") && screen.contains("1 file goes back"), "{screen}");
    assert!(
        !["Lost", "1 can't", "nothing is lost", "Go back further"].iter().any(|w| screen.contains(w)),
        "{screen}"
    );
    terminal.wait_until("the plan to take keys", |screen| is_chosen(screen, "1 ")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal
        .wait_until("the edit to go back", |_| fs::read_to_string(home.join("list.txt")).unwrap() == "one\n")
        .unwrap();
    let is_back = |screen: &str| screen.contains("1 file restored") && screen.marks("work");
    terminal.wait_until("the prompt to be back in the input line", is_back).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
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

/// A project that no session has saved yet, and that can't be saved until the lock is given back.
async fn unsaved_project() -> (Stage, fs::File) {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    fs::create_dir(stage.project.path().join("src")).unwrap();
    stage.write("src/a.txt", "keep me\n");
    // A session that made the folder of the project's history, which begins anew.
    stage.run(&["-p", "hi"]).await;
    let changes = stage.home.path().join("blinkcode/data/changes");
    let history = fs::read_dir(changes).unwrap().next().unwrap().unwrap().path();
    for ending in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(history.join(format!("undo-v1.sqlite{ending}")));
    }
    // Windows locks no file that is open only to add to it.
    let mut options = fs::File::options();
    let busy =
        options.read(true).write(true).create(true).truncate(false).open(history.join("look.lock")).unwrap();
    busy.lock().unwrap();
    (stage, busy)
}

/// Esc ends that wait, and the command never runs.
#[tokio::test(flavor = "multi_thread")]
async fn esc_while_rm_waits_deletes_nothing() {
    let (stage, busy) = unsaved_project().await;
    stage.model.push(bash("rm -rf src"));
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[("BLINKCODE_TEST_WAITS_FOR_UNDO", "")]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "clean up");
    terminal.wait_for("Saving the project first").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    busy.unlock().unwrap();
    assert_eq!(leave(terminal), 0);
    assert_eq!(stage.read("src/a.txt"), "keep me\n");
}

/// Before the project was saved once, only a command that destroys a lot waits for that, and its row says so.
/// What it deletes comes back.
#[tokio::test(flavor = "multi_thread")]
async fn rm_waits_until_the_project_is_saved_once() {
    let (stage, busy) = unsaved_project().await;

    for reply in [bash("touch quick.txt"), bash("rm -rf src"), Reply::text("All done.")] {
        stage.model.push(reply);
    }
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[("BLINKCODE_TEST_WAITS_FOR_UNDO", "")]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "clean up");
    terminal.wait_for("Saving the project first").unwrap();
    assert!(stage.project.path().join("quick.txt").exists(), "this one waited for nobody");
    assert!(stage.project.path().join("src/a.txt").exists());
    busy.unlock().unwrap();
    terminal.wait_for("All done.").unwrap();
    assert!(!stage.project.path().join("src").exists());
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();

    say(&terminal, "/undo");
    terminal.wait_until("the plan to take keys", |screen| is_chosen(screen, "1 ")).unwrap();
    terminal.press(Key::Enter).unwrap();
    let is_back = |screen: &str| screen.contains("/redo returns") && screen.marks("clean up");
    terminal.wait_until("the prompt to be back in the input line", is_back).unwrap();
    assert_eq!(stage.read("src/a.txt"), "keep me\n");
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    assert_eq!(leave(terminal), 0);
}
