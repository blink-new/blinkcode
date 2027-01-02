//! `blinkcode purge`: one project goes, and nothing else does.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::path::{Path, PathBuf};

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

fn files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let paths = entries.map(|entry| entry.unwrap().path());
    let mut all: Vec<_> =
        paths.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect();
    all.sort();
    all
}

/// Every file of ours that holds these words, in its content or in its name.
fn about(stage: &Stage, words: &str) -> Vec<PathBuf> {
    let holds = |path: &PathBuf| {
        let content = std::fs::read(path).unwrap();
        path.to_string_lossy().contains(words) || String::from_utf8_lossy(&content).contains(words)
    };
    files(stage.home.path()).into_iter().filter(holds).collect()
}

/// Works in a folder: a session with an edit, a note, a yes, and a prompt in the history.
async fn work_in(stage: &Stage, folder: &Path, word: &str) {
    std::fs::create_dir_all(folder).unwrap();
    let write = json!({"file_path": folder.join("a.txt"), "content": format!("{word}-content")});
    stage.model.push(Reply::tool_calls(&[("w", "Write", write)]));
    stage.model.push(Reply::text(&format!("{word}-answer")));
    // Where an added folder leads is written down as well.
    let args = ["-p", &format!("{word}-prompt"), "--permission-mode", "bypass", "--add-dir", "."];
    let mut command = stage.command(&args);
    command.current_dir(folder);
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let history = data(stage).join("history.jsonl");
    let mut text = std::fs::read_to_string(&history).unwrap_or_default();
    // As the screen writes it: the folder as it was given, which need not be its real name.
    text.push_str(&format!("{}\n", json!({"text": format!("{word}-typed"), "folder": folder})));
    std::fs::write(history, text).unwrap();
}

/// The folder that holds the sessions.
fn data(stage: &Stage) -> PathBuf {
    let is_log = |path: &PathBuf| {
        path.extension().is_some_and(|ending| ending == "jsonl") && !path.ends_with("history.jsonl")
    };
    let log = files(stage.home.path()).into_iter().find(is_log);
    log.unwrap().ancestors().nth(3).unwrap().into()
}

async fn purge(stage: &Stage, folder: &Path, more: &[&str]) -> Ended {
    stage.run(&[&["purge", folder.to_str().unwrap()], more].concat()).await
}

/// F-0080
#[tokio::test]
async fn one_project_goes_and_the_others_stay() {
    let stage = Stage::new([]).await;
    let (mine, inside, other) = (
        stage.project.path().join("mine"),
        stage.project.path().join("mine/part"),
        stage.project.path().join("other"),
    );
    std::fs::create_dir_all(mine.join(".git")).unwrap();
    std::fs::write(mine.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    work_in(&stage, &mine, "mine").await;
    work_in(&stage, &inside, "inside").await;
    work_in(&stage, &other, "other").await;
    let before = files(stage.home.path());
    let of_other = about(&stage, "other-");
    assert!(!about(&stage, "mine-prompt").is_empty() && !about(&stage, "inside-typed").is_empty());

    for args in [&["--dry-run"][..], &[]] {
        let ended = purge(&stage, &mine, args).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        assert!(
            ended.stdout.contains("part") && ended.stdout.contains("Earlier prompts: 2"),
            "{}",
            ended.stdout
        );
        assert!(!ended.stdout.contains("other"), "{}", ended.stdout);
        assert_eq!(files(stage.home.path()), before, "nothing goes without a yes");
    }
    let ended = purge(&stage, &mine, &["--yes"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(
        ended.stdout.contains("Deleted. Checked again: none of the listed data is left."),
        "{}",
        ended.stdout
    );
    for word in
        ["mine-prompt", "mine-typed", "mine-content", "inside-prompt", "inside-typed", "inside-content"]
    {
        assert_eq!(about(&stage, word), Vec::<PathBuf>::new(), "{word}");
    }
    assert_eq!(about(&stage, "other-"), of_other);
    assert_eq!(std::fs::read_to_string(mine.join("a.txt")).unwrap(), "mine-content", "the project stays");
    assert!(purge(&stage, &mine, &[]).await.stdout.contains("Nothing is saved"));
}

/// Most who want this have deleted the project already.
#[tokio::test]
async fn a_project_whose_folder_is_gone_can_be_purged() {
    let stage = Stage::new([]).await;
    let gone = stage.project.path().join("gone");
    work_in(&stage, &gone, "gone").await;
    work_in(&stage, &stage.project.path().join("other"), "other").await;
    std::fs::remove_dir_all(&gone).unwrap();
    // Not by the way, with the folder around it.
    assert!(!purge(&stage, stage.project.path(), &["--dry-run"]).await.stdout.contains("gone"));
    let ended = purge(&stage, &gone, &["--yes"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(about(&stage, "gone-"), Vec::<PathBuf>::new());
    assert!(!about(&stage, "other-").is_empty());
}

/// One folder with several names: a link to it, and its place below the home folder.
#[cfg(unix)]
#[tokio::test]
async fn every_name_of_the_folder_is_the_same_project() {
    let stage = Stage::new([]).await;
    let folder = stage.home.path().join("work/app");
    work_in(&stage, &folder, "real").await;
    let link = stage.project.path().join("link");
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    let history = data(&stage).join("history.jsonl");
    let mut text = std::fs::read_to_string(&history).unwrap();
    text.push_str(&format!("{}\n", json!({"text": "short-typed", "folder": "~/work/app"})));
    text.push_str(&format!("{}\n", json!({"text": "link-typed", "folder": link})));
    std::fs::write(&history, text).unwrap();
    let ended = purge(&stage, &link, &["--yes"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    for word in ["real-prompt", "real-typed", "short-", "link-"] {
        assert_eq!(about(&stage, word), Vec::<PathBuf>::new(), "{word}");
    }
}

/// "Deleted" is only said when it is true.
#[cfg(unix)]
#[tokio::test]
async fn what_cannot_be_deleted_is_named_and_the_exit_code_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let stage = Stage::new([]).await;
    let mine = stage.project.path().join("mine");
    work_in(&stage, &mine, "mine").await;
    let is_log = |path: &PathBuf| path.extension().is_some_and(|ending| ending == "jsonl");
    let log = about(&stage, "mine-prompt").into_iter().find(is_log);
    let folder = log.unwrap().parent().unwrap().to_owned();
    let mode = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    mode(0o500);
    let ended = purge(&stage, &mine, &["--yes"]).await;
    mode(0o700);
    assert_eq!(ended.code, Some(1), "{}", ended.stdout);
    assert!(!ended.stdout.contains("Deleted"), "{}", ended.stdout);
    assert!(
        ended.stderr.contains("still there") && ended.stderr.contains("Sessions started in"),
        "{}",
        ended.stderr
    );
}

#[tokio::test]
async fn a_misspelled_folder_is_an_error_and_not_all_clean() {
    let stage = Stage::new([]).await;
    let mine = stage.project.path().join("mine");
    work_in(&stage, &mine, "mine").await;
    let ended = purge(&stage, &stage.project.path().join("elsewhere/mine"), &["--yes"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(2), ""));
    assert!(ended.stderr.contains("Did you mean"), "{}", ended.stderr);
    assert!(!about(&stage, "mine-prompt").is_empty());
}
