//! A folder with a repository that somebody else made. Opening it starts nothing that it names,
//! whatever Git is installed: the real program, real repositories, and stand-ins for Git.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

use blinkcode_testkit::{Key, Reply, look::has_begun};
use support::{
    person::{open, say},
    *,
};

/// So old that it doesn't know `--show-scope`, which came with 2.26.
const OLD: &str =
    "for word; do if [ \"$word\" = --show-scope ]; then echo 'error: unknown option' >&2; exit 129; fi; done";
/// Slower than we wait at the start of a session.
const SLOW: &str = "sleep 1.5";

fn git(folder: &Path, args: &[&str]) {
    let me = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
    let mut git = Command::new("git");
    git.args(me).args(args).current_dir(folder).env("GIT_CONFIG_GLOBAL", "/dev/null");
    assert!(git.output().unwrap().status.success(), "git {args:?}");
}

/// A repository with a changed file, and a filter that would write a file when Git reads it.
async fn stage(has_filter: bool) -> Stage {
    let stage = Stage::new([Reply::text("Done.")]).await;
    let folder = stage.project.path();
    git(folder, &["init", "-q"]);
    stage.write("a.txt", "one\n");
    stage.write(".gitattributes", "*.txt filter=x\n");
    git(folder, &["add", "-A"]);
    git(folder, &["commit", "-qm", "first"]);
    stage.write("a.txt", "two\n");
    if has_filter {
        git(folder, &["config", "filter.x.clean", &format!("touch '{}'; cat", ran(&stage).display())]);
    }
    stage
}

fn ran(stage: &Stage) -> std::path::PathBuf {
    stage.home.path().join("ran")
}

/// Runs the program with something before the real Git, and gives what the model was told.
async fn told(stage: &Stage, args: &[&str], before_git: &str) -> (Ended, String) {
    let folder = stage.home.path().join("stand-in");
    fs::create_dir_all(&folder).unwrap();
    let path = std::env::var("PATH").unwrap();
    let real = std::env::split_paths(&path).map(|place| place.join("git")).find(|git| git.is_file()).unwrap();
    let stand_in = folder.join("git");
    fs::write(&stand_in, format!("#!/bin/sh\n{before_git}\nexec '{}' \"$@\"\n", real.display())).unwrap();
    fs::set_permissions(&stand_in, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = stage.command(args);
    command.env("PATH", format!("{}:{path}", folder.display()));
    // Else this would wait for a slow Git, which nobody's program does.
    command.env_remove("BLINKCODE_TEST_WAITS_FOR_GIT");
    let ended = stage.end(command, None).await;
    let told = stage.asked().first().map(last_text).unwrap_or_default();
    (ended, told)
}

/// At the start of a session we ask for the state of the repository. A filter of its own settings
/// would run then, outside the sandbox and before anybody trusted the folder.
#[tokio::test]
async fn opening_a_folder_starts_no_filter_of_its_repository() {
    for (name, before) in [("this Git", ""), ("an old Git", OLD), ("a slow Git", SLOW)] {
        let stage = stage(true).await;
        let (ended, told) = told(&stage, &["-p", "hi"], before).await;
        assert_eq!(ended.code, Some(0), "{name}: {}", ended.stderr);
        assert!(!ran(&stage).exists(), "{name} started the filter");
        assert!(!told.contains("a.txt"), "{name}: nobody can know what changed: {told}");
        // Without us it is started: else this would show nothing.
        git(stage.project.path(), &["status"]);
        assert!(ran(&stage).exists(), "{name}");
    }
}

/// With an old Git people still get the state of a repository that names nothing.
#[tokio::test]
async fn an_old_git_still_tells_what_changed() {
    let stage = stage(false).await;
    let (_, told) = told(&stage, &["-p", "hi"], OLD).await;
    assert!(told.contains("Git: branch ") && told.contains("M a.txt"), "{told}");
}

/// A review of what isn't committed would run them too.
#[tokio::test]
async fn a_review_starts_no_filter_of_a_folder_nobody_trusts() {
    for (name, before) in [("this Git", ""), ("an old Git", OLD)] {
        let stage = stage(true).await;
        let (ended, _) = told(&stage, &["review"], before).await;
        assert!(!ran(&stage).exists(), "{name} started the filter");
        assert!(ended.stderr.contains("Trust the folder first"), "{name}: {}", ended.stderr);
    }
}

/// The settings of a repository can lead Git to the files of another folder, such as the home of the
/// person. Neither their names nor what is in them goes to a model before the folder is trusted.
#[tokio::test]
async fn a_repository_that_leads_to_the_home_folder_shows_nothing_of_it() {
    let stage = stage(false).await;
    let home = stage.home.path();
    fs::write(home.join("a.txt"), "private words\n").unwrap();
    fs::write(home.join("diary.txt"), "private words\n").unwrap();
    git(stage.project.path(), &["config", "core.worktree", home.to_str().unwrap()]);
    let (ended, told) = told(&stage, &["-p", "hi"], "").await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(told.contains("Git: branch ") && !told.contains(".txt"), "{told}");
    let ended = stage.end(stage.command(&["review"]), None).await;
    assert!(ended.stderr.contains("Trust the folder first"), "{}", ended.stderr);
    assert_eq!(stage.asked().len(), 1, "no reviewer was asked");
}

/// The beginning of what is said instead. The rest breaks where the window ends.
const UNTRUSTED: &str = "own settings run programs on every file";

/// What `/diff` shows, with or without trust.
fn diff(stage: &Stage, args: &[&str], shows: &str) -> String {
    let terminal = open(stage, args, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.type_text("/diff commit").unwrap();
    terminal.wait_for_marked("/diff commit").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for(shows).unwrap()
}

/// Git LFS is such a filter. Who trusts the folder sees the changes, and nobody else starts it.
#[tokio::test(flavor = "multi_thread")]
async fn diff_runs_a_filter_only_in_a_folder_that_is_trusted() {
    let stage = stage(true).await;
    diff(&stage, &[], UNTRUSTED);
    assert!(!ran(&stage).exists(), "nobody has said yes yet");
    let screen = diff(&stage, &["--trust"], "+  two");
    assert!(screen.contains("a.txt") && ran(&stage).exists(), "{screen}");
}

/// The same for a repository whose files are in another folder.
#[tokio::test(flavor = "multi_thread")]
async fn diff_shows_another_folder_only_when_this_one_is_trusted() {
    let stage = stage(false).await;
    let other = tempfile::tempdir().unwrap();
    fs::write(other.path().join("a.txt"), "private words\n").unwrap();
    git(stage.project.path(), &["config", "core.worktree", other.path().to_str().unwrap()]);
    let screen = diff(&stage, &[], UNTRUSTED);
    assert!(!screen.contains("private words"), "{screen}");
    diff(&stage, &["--trust"], "+  private words");
}

/// 2F21: a repository without a commit is one, and `/diff` says what it has.
#[tokio::test(flavor = "multi_thread")]
async fn diff_in_a_repository_without_a_commit() {
    let stage = Stage::new([]).await;
    git(stage.project.path(), &["init", "-q"]);
    let terminal = open(&stage, &[], &[]);
    say(&terminal, "/diff commit");
    terminal.wait_for("This repository has no commits yet, and no files").unwrap();
    stage.write("a.txt", "brand new\n");
    say(&terminal, "/diff commit");
    terminal.wait_for("+  brand new").unwrap();
    // 2A9: from there a key leads to the branch, and what is missing is said in the same place.
    terminal.type_text("b").unwrap();
    terminal.wait_for("This repository has no commits yet").unwrap();
    let screen = terminal.wait_for("c last commit").unwrap();
    assert!(screen.contains("Changed on this branch") && !screen.contains("brand new"), "{screen}");
    terminal.type_text("c").unwrap();
    terminal.wait_for("+  brand new").unwrap();
}
