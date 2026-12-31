//! A command in the sandbox swaps a folder of the project for a link that leads out, again and
//! again, while we work there. The command itself can't get out. What we open, close and write on
//! its way must not get there either.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]
#![cfg(unix)]

mod support;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
};

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{calls::*, *};

const TIMES: usize = 200;

/// A project with a repository, and a folder outside of it that nobody in the sandbox may touch.
async fn stage() -> (Stage, PathBuf) {
    let stage = Stage::apart().await;
    let vault = stage.home.path().join("vault");
    fs::create_dir(&vault).unwrap();
    fs::set_permissions(&vault, fs::Permissions::from_mode(0o700)).unwrap();
    git(stage.project.path(), &["checkout", "-q", "-B", "main"]);
    (stage, vault)
}

fn git(folder: &Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
        .args(args)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

/// In the background, `place` is by turns the folder it was and a link to the vault, until there is
/// a file `over`. The link lies there from the start: a command that names the vault to make one is
/// not run without a person.
fn swap(stage: &Stage, place: &str, vault: &Path) -> (&'static str, Value) {
    std::os::unix::fs::symlink(vault, stage.project.path().join(format!("{place}.out"))).unwrap();
    let turn = if cfg!(target_os = "linux") {
        // Both change their names in one step, so one of them is always there.
        let number = if cfg!(target_arch = "x86_64") { 316 } else { 276 };
        format!("syscall({number}, -100, $a, -100, $b, 2) == 0 or die $!;")
    } else {
        format!("rename $a, \"{place}.real\"; rename $b, $a; rename $a, $b; rename \"{place}.real\", $a;")
    };
    let turns = format!(
        "perl -e 'my ($a, $b) = (\"{place}\", \"{place}.out\"); until (-e \"over\") {{ {turn} }}' 2> why"
    );
    ("Bash", json!({"command": turns, "run_in_background": true}))
}

fn run(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command}))
}

/// Until it was seen both ways. Without that the rest would prove nothing.
fn swaps(place: &str) -> (&'static str, Value) {
    let see = |test: &str| format!("until [ {test} {place} ]; do [ ! -s why ] || exit 1; done");
    run(&format!("{}; {}; {}; echo swaps", see("-L"), see("! -L"), see("-L")))
}

async fn work(stage: &Stage, calls: &[(&str, Value)]) -> Vec<String> {
    plan(stage, calls);
    // It hears that the command in the background has ended.
    (0..3).for_each(|_| stage.model.push(Reply::text("Done.")));
    let ended = stage.run(&["-p", "go", "--max-turns", "1000"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    results(stage)
}

/// The person allowed files of the project. What lies behind the link was never asked about.
#[tokio::test]
async fn reading_a_file_never_follows_a_folder_that_is_swapped() {
    let (stage, vault) = stage().await;
    for n in 0..TIMES {
        stage.write(&format!("place/note{n}"), "fine\n");
        fs::write(vault.join(format!("note{n}")), "SECRET\n").unwrap();
    }
    let path = |n: usize| stage.project.path().join(format!("place/note{n}"));
    let reads = (0..TIMES).map(|n| ("Read", json!({"file_path": path(n)})));
    let calls: Vec<_> = [swap(&stage, "place", &vault), swaps("place")]
        .into_iter()
        .chain(reads)
        .chain([run("touch over")])
        .collect();
    let got = work(&stage, &calls).await;
    assert_eq!(got[1], "swaps\n");
    assert!(got.iter().any(|result| result.contains("fine")), "nothing was read: {:?}", &got[..5]);
    let leaked = got.iter().filter(|result| result.contains("SECRET")).count();
    assert_eq!(leaked, 0, "of {TIMES}");
}

/// To save a folder that is closed even to its owner, we open it for a moment. Never another one.
#[tokio::test]
async fn opening_a_closed_folder_never_opens_another_one() {
    let (stage, vault) = stage().await;
    stage.write("place/file", "x\n");
    let close = run("chmod 077 place");
    let looks = (0..TIMES / 5).map(|n| run(&format!("echo {n}")));
    let calls: Vec<_> = [close, swap(&stage, "place", &vault), swaps("place")]
        .into_iter()
        .chain(looks)
        .chain([run("touch over")])
        .collect();
    let got = work(&stage, &calls).await;
    assert_eq!(got[2], "swaps\n");
    let mode = fs::metadata(&vault).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "{mode:o}");
}

/// A destroyed repository comes back into the project, and nowhere else.
#[tokio::test(flavor = "multi_thread")]
async fn a_repository_comes_back_into_the_project_only() {
    let (stage, vault) = stage().await;
    stage.write("a.txt", "a\n");
    git(stage.project.path(), &["add", "."]);
    git(stage.project.path(), &["commit", "-qm", "one"]);
    for n in 0..TIMES {
        git(stage.project.path(), &["branch", &format!("branch{n}")]);
    }
    let destroy = "rm -rf .git/HEAD .git/objects; find .git/refs/heads -type f -delete; touch destroyed";
    for (at, (name, input)) in
        [run(destroy), swap(&stage, ".git/refs/heads", &vault), swaps(".git/refs/heads")]
            .into_iter()
            .enumerate()
    {
        stage.model.push(Reply::tool_calls(&[(&format!("c{at}"), name, input)]));
    }
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let mut child = stage.command(&args).stdin(Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    talk.until("turn_finished").await;
    assert_eq!(results(&stage)[2], "swaps\n");
    let heads = stage.project.path().join(".git/refs/heads");
    let is_link = |_| heads.is_symlink();
    let swaps_on = (0..100_000).map(is_link).collect::<std::collections::BTreeSet<bool>>().len() == 2;
    assert!(swaps_on, "the command ended with the turn, so this would prove nothing");
    let mut said_last = Value::Null;
    // It is refused when the link is in the way, and a person tries again.
    for _ in 0..30 {
        talk.say(r#"{"type":"plan_rewind"}"#).await;
        let event = talk.either(&["rewind_planned"]).await["plan"]["to_event"].clone();
        let back = json!({"type": "rewind", "to_event": event, "files": true, "conversation": false});
        talk.say(&back.to_string()).await;
        said_last = talk.either(&["rewound", "notice"]).await;
        if said_last["type"] == "rewound" {
            break;
        }
    }
    assert_eq!(said_last["type"], "rewound", "{said_last}");
    // It hears that the command in the background has ended.
    (0..3).for_each(|_| stage.model.push(Reply::text("Yes.")));
    fs::write(stage.project.path().join("over"), "").unwrap();
    talk.finish().await;
    ended(child).await;
    let outside: Vec<_> = fs::read_dir(&vault).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(outside.is_empty(), "{} files outside: {:?}", outside.len(), &outside[..outside.len().min(3)]);
    let heads = [".git/refs/heads", ".git/refs/heads.out"].map(|name| stage.project.path().join(name));
    let heads = heads.iter().find(|path| !path.is_symlink()).unwrap();
    assert_eq!(fs::read_dir(heads).unwrap().count(), TIMES + 1);
}
