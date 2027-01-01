//! What happens to a swarm at the edges where work or money could be lost, with the real program.
#![allow(clippy::unwrap_used, reason = "only tests use this")]
// Commands need the sandbox, which Windows doesn't have.
#![cfg(unix)]

mod support;

use std::path::{Path, PathBuf};

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{swarm::*, *};

const SESSION: &str = "01mb00000000000000000000aa";

/// The folder of the swarm, as its first event says.
fn home_of(program: &Program) -> PathBuf {
    Path::new(program.seen.iter().find_map(|event| event["home"].as_str()).unwrap()).to_owned()
}

/// `a` has landed and `b` rests in the middle of its work. The program has ended.
async fn half_done(stage: &Stage) -> PathBuf {
    proposes(stage, &["a", "b"]);
    does(stage, "a", [writes("a"), Reply::text("Done.")]);
    does(stage, "b", [waits(stage, "never"), writes("b"), Reply::text("Done.")]);
    let mut program = Program::start(stage, &["--session-id", SESSION]);
    program.begin().await;
    program.step_of("task_landed", "a").await;
    program.order("stop", json!({})).await;
    program.step_of("task_rested", "b").await;
    let home = home_of(&program);
    program.end().await;
    home
}

/// AGENT-095: a copy of a session has no swarm: it can't throw away the work of the first one, nor pay for the
/// same work again.
#[tokio::test]
async fn a_copy_of_a_session_leaves_its_swarm_alone() {
    let stage = Stage::new([]).await;
    let home = half_done(&stage).await;
    let asked = stage.asked().len();
    let mut copy = Program::start(&stage, &["--resume", SESSION, "--fork-session"]);
    for (order, more) in [("discard", json!({"sure": true})), ("go_on", json!({})), ("apply", json!({}))] {
        copy.order(order, more).await;
        let refused = copy.until("a no", |event| event["type"] == "error").await;
        assert!(refused["message"].as_str().unwrap().starts_with("There is no "), "{order}: {refused}");
    }
    copy.end().await;
    assert!(home.join("copies/b").is_dir());
    assert_eq!(stage.asked().len(), asked, "nothing was asked of a model");

    let mut first = Program::start(&stage, &["--resume", SESSION]);
    first.order("go_on", json!({})).await;
    first.step("finished").await;
    assert_eq!(first.seen.iter().filter(|event| event["step"] == "task_landed").count(), 1);
}

/// Copies of a project hold its files, so they go when the person deletes what is saved about it.
#[tokio::test]
async fn purge_deletes_the_copies_too() {
    let stage = Stage::new([]).await;
    let home = half_done(&stage).await;
    let shown = stage.run(&["purge", "--dry-run"]).await;
    assert!(shown.stdout.contains("in them: 1. With work that was never applied: 1\n"), "{}", shown.stdout);
    assert!(home.exists());
    let purged = stage.run(&["purge", "--yes"]).await;
    assert_eq!(purged.code, Some(0), "{}{}", purged.stdout, purged.stderr);
    assert!(!home.exists(), "{}", purged.stdout);
}

/// AGENT-183: the credit runs out. The swarm rests and says so, without a retry. After paying all go on
/// where they were, and nobody has lost a try.
#[tokio::test]
async fn without_credit_the_swarm_rests_and_nobody_loses_a_try() {
    let stage = Stage::new([]).await;
    let names = ["a", "b", "c", "d"];
    proposes(&stage, &names);
    for name in names {
        let no_credit = Reply::error(402, json!({"error": {"message": "Your credit is used up."}}));
        does(&stage, name, [no_credit, writes(name), Reply::text("Done.")]);
    }
    let mut program = Program::start(&stage, &[]);
    program.begin().await;
    // One of them begins alone, and some of the others can be at work at the same time.
    let end = loop {
        let is_over = |event: &Value| event["step"] == "paused" || event["step"] == "finished";
        let event = program.until("a pause or the end", is_over).await;
        if event["step"] == "finished" {
            break event;
        }
        assert!(event["detail"].as_str().unwrap().contains("credit"), "{event}");
        program.order("go_on", json!({})).await;
        program.step("went_on").await;
    };
    let count = |step: &str| program.seen.iter().filter(|event| event["step"] == step).count();
    assert_eq!((count("task_returned"), count("task_landed")), (0, 4), "{end}: {:#?}", steps(&program.seen));
    assert!(names.iter().all(|name| requests_of(&stage, name).len() == 3), "one no and two answers for each");
}

/// The program is killed with `kill -9` while one worker waits for its command and another one has left a
/// server running. Both commands end with the program, so nothing writes into a copy that somebody goes on
/// with, and what stood there is there.
#[tokio::test]
async fn a_killed_program_takes_the_commands_of_its_workers_along() {
    let stage = Stage::new([]).await;
    proposes(&stage, &["a", "b"]);
    let beat = "echo half > b.txt; while true; do touch b.beat; sleep 0.02; done";
    let beat = Reply::tool_calls(&[("s1", "Bash", json!({"command": beat}))]);
    does(&stage, "a", [serves("a"), waits(&stage, "never"), writes("a"), Reply::text("Done.")]);
    does(&stage, "b", [beat, writes("b"), Reply::text("Done.")]);
    let mut program = Program::start(&stage, &["--session-id", SESSION]);
    program.begin().await;
    let copies = home_of(&program).join("copies");
    let beats = ["a", "b"].map(|name| copies.join(name).join(format!("{name}.beat")));
    until(|| beats.iter().all(|beat| beat.exists())).await;
    program.child.kill().await.unwrap();

    let is_quiet = || {
        beats.iter().for_each(|beat| drop(std::fs::remove_file(beat)));
        std::thread::sleep(std::time::Duration::from_millis(300));
        beats.iter().all(|beat| !beat.exists())
    };
    until(is_quiet).await;
    assert_eq!(std::fs::read_to_string(copies.join("b/b.txt")).unwrap(), "half\n");
}

/// AGENT-165: a worker that commits in its copy loses nothing by it, and the person's repository
/// gets no commit and no branch.
#[tokio::test]
async fn what_a_worker_commits_is_part_of_its_work() {
    let stage = Stage::new([]).await;
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git").args(args).current_dir(stage.project.path()).output();
        String::from_utf8(done.unwrap().stdout).unwrap()
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=P",
        "-c",
        "user.email=p@localhost",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "first",
    ]);
    let before = git(&["for-each-ref"]);
    proposes(&stage, &["a", "b"]);
    let commit = "echo good > a.txt && git add a.txt && git -c user.name=W -c user.email=w@localhost commit -qm mine \
                  && git switch -qc own-branch; git log --oneline | head -1";
    does(
        &stage,
        "a",
        [Reply::tool_calls(&[("c1", "Bash", json!({"command": commit}))]), Reply::text("Done.")],
    );
    does(&stage, "b", [writes("b"), Reply::text("Done.")]);
    let mut program = Program::start(&stage, &[]);
    program.begin().await;
    program.step("finished").await;
    program.order("apply", json!({})).await;
    program.step("applied").await;
    assert_eq!((stage.read("a.txt"), stage.read("b.txt")), ("good\n".into(), "good\n".into()));
    assert_eq!(git(&["for-each-ref"]), before);
}

/// AGENT-168: a file that Git ignores doesn't come along with the work. The person hears its name, it
/// stays in the copy, and throwing it away takes a yes. What programs make again is no such file.
#[tokio::test]
async fn an_ignored_file_that_a_worker_made_is_named_and_kept() {
    let stage = Stage::new([]).await;
    stage.write(".gitignore", "results/\ntarget/\n.env\n");
    stage.write(".env", "MINE=1\n");
    proposes(&stage, &["a", "b"]);
    let command =
        "mkdir -p results target && echo data > results/report.db && echo x > target/x && echo good > a.txt";
    does(
        &stage,
        "a",
        [Reply::tool_calls(&[("c1", "Bash", json!({"command": command}))]), Reply::text("Done.")],
    );
    does(&stage, "b", [writes("b"), Reply::text("Done.")]);
    let mut program = Program::start(&stage, &[]);
    program.begin().await;
    program.step("finished").await;
    let home = home_of(&program);
    program.order("apply", json!({})).await;
    let told = program
        .until("a word about it", |event| {
            event["type"] == "notice" && event["text"].as_str().unwrap().contains("Git ignores")
        })
        .await;
    let text = told["text"].as_str().unwrap();
    assert!(text.contains("a/results/") && !text.contains("target") && !text.contains(".env"), "{text}");
    let (_, way) = text.split_once("This deletes them: blinkcode ").expect(text);
    assert_eq!(std::fs::read_to_string(home.join("copies/a/results/report.db")).unwrap(), "data\n");

    program.order("discard", json!({})).await;
    let asks = program.step("would_lose").await;
    assert!(asks["what"].to_string().contains("a/results/"), "{asks}");
    program.end().await;
    let way: Vec<&str> = way.split(' ').chain(["--yes"]).collect();
    let ended = stage.run(&way).await;
    assert_eq!(ended.code, Some(0), "{way:?}: {}{}", ended.stdout, ended.stderr);
    assert!(!home.exists());
}

/// A result can be taken before all of it has landed. The rest is kept and named, with the command that deletes it.
#[tokio::test]
async fn what_did_not_land_is_kept_until_somebody_deletes_it() {
    let stage = Stage::new([]).await;
    proposes(&stage, &["a", "b"]);
    does(&stage, "a", [writes("a"), Reply::text("Done.")]);
    does(&stage, "b", [writes("b"), waits(&stage, "never")]);
    let mut program = Program::start(&stage, &["--session-id", SESSION]);
    program.begin().await;
    program.step_of("task_landed", "a").await;
    // It has written its file by then, in its copy.
    let has_written =
        |event: &Value| event["type"] == "tool_started" && event.to_string().contains("until [ -e");
    if !program.seen.iter().any(has_written) {
        program.until("b to wait", has_written).await;
    }
    program.order("stop", json!({})).await;
    program.step_of("task_rested", "b").await;
    let home = home_of(&program);
    program.end().await;
    let ended = stage.run(&["swarm", "--apply", "--resume", SESSION]).await;
    assert_eq!((stage.read("a.txt"), stage.project.path().join("b.txt").exists()), ("good\n".into(), false));
    let says = ended.stderr.lines().find(|line| line.contains("didn't land is kept")).expect(&ended.stderr);
    let (_, way) = says.split_once("This deletes it: blinkcode ").expect(says);
    assert!(home.join("copies/b").is_dir());
    let way: Vec<&str> = way.split(' ').chain(["--yes"]).collect();
    let ended = stage.run(&way).await;
    assert_eq!(ended.code, Some(0), "{way:?}: {}{}", ended.stdout, ended.stderr);
    assert!(!home.exists());
}

/// The person can ask the main agent about the swarm, and it knows the way that works. Two programs can't have one
/// session, so both the agent and the command say that it has to be left first.
#[tokio::test]
async fn the_agent_names_commands_that_work() {
    let stage = Stage::new([]).await;
    half_done(&stage).await;
    let told = |way: &str| {
        let asked = stage.asked().pop().unwrap().to_string();
        let words = format!("after they have left this session: blinkcode swarm {way}");
        assert!(asked.contains(&words), "{asked}");
    };
    let run = async |way: &str| {
        let way: Vec<&str> = ["swarm"].into_iter().chain(way.split(' ')).collect();
        stage.run(&way).await
    };
    let (go_on, apply) = (format!("--go-on --resume {SESSION}"), format!("--apply --resume {SESSION}"));

    let mut open = Program::start(&stage, &["--resume", SESSION]);
    stage.model.push(Reply::text("It is paused."));
    open.say(&said("How is the swarm?")).await;
    open.until("the end of the turn", |event| event["type"] == "turn_finished").await;
    told(&go_on);
    let refused = run(&go_on).await;
    assert_eq!(refused.code, Some(2), "{}", refused.stderr);
    let words = (refused.stderr.contains("Leave it there first"), refused.stderr.contains("--fork-session"));
    assert_eq!(words, (true, false), "{}", refused.stderr);
    open.end().await;
    let ended = run(&go_on).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);

    stage.model.push(Reply::text("It is done."));
    stage.run(&["-p", "How is it now?", "--resume", SESSION]).await;
    told(&apply);
    let ended = run(&apply).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!((stage.read("a.txt"), stage.read("b.txt")), ("good\n".into(), "good\n".into()));
}

/// The program is killed while it writes the result into the project. The next one finds all of its files
/// there or none, and the person takes the result again, with every file and every right to run one.
#[tokio::test]
async fn a_result_arrives_whole_or_not_at_all_when_the_program_is_killed() {
    const FILES: usize = 600;
    let stage = Stage::new([]).await;
    let many = json!({"name": "many", "goal": "Write many.", "files": ["many/**"],
                      "check": format!("test -e many/{FILES}.txt")});
    let b = json!({"name": "b", "goal": "Write b.", "files": ["b.txt"], "check": "grep -q good b.txt"});
    proposes_these(&stage, &[many, b]);
    let command = format!(
        "mkdir many && for i in $(seq 1 {FILES}); do echo good $i > many/$i.txt; done && \
         printf '#!/bin/sh\\n' > many/run.sh && chmod +x many/run.sh"
    );
    does(&stage, "many", [runs(&command), Reply::text("Done.")]);
    does(&stage, "b", [writes("b"), Reply::text("Done.")]);
    let mut program = Program::start(&stage, &["--session-id", SESSION]);
    program.begin().await;
    program.step("finished").await;
    program.end().await;

    let folder = stage.project.path().join("many");
    let count = || std::fs::read_dir(&folder).map_or(0, |files| files.count());
    let mut halves = 0;
    for seen in [0, 1, 30, FILES / 4, FILES / 2] {
        let mut program = Program::start(&stage, &["--resume", SESSION]);
        program.order("apply", json!({})).await;
        program.step("applying").await;
        until(|| count() >= seen).await;
        program.child.kill().await.unwrap();
        let left = count();
        halves += usize::from(left > 0 && left <= FILES);

        let mut next = Program::start(&stage, &["--resume", SESSION]);
        next.order("stop", json!({})).await;
        next.until("a no", |event| event["type"] == "error").await;
        next.end().await;
        let there = count();
        assert!(
            there == 0 || there == FILES + 1,
            "{left} files at the end, and {there} after the next start"
        );
    }
    println!("{halves} of 5 were killed with a part of the files there");
    // A moment later than the last file, and before the right to run one.
    let tool = folder.join("run.sh");
    if tool.exists() {
        std::fs::set_permissions(&tool, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    }

    let mut program = Program::start(&stage, &["--resume", SESSION]);
    program.order("apply", json!({})).await;
    let is_over = |event: &Value| event["step"] == "applied" || event["type"] == "error";
    let end = program.until("the result", is_over).await;
    match end["files"].as_array() {
        Some(files) => assert_eq!(files.len(), FILES + 2, "those that were there already count too"),
        // The last one had said so and was killed right after.
        None => return assert!(end["message"].as_str().unwrap().contains("in your folder already"), "{end}"),
    }
    assert_eq!((count(), stage.read("b.txt")), (FILES + 1, "good\n".into()));
    let mode =
        std::os::unix::fs::PermissionsExt::mode(&folder.join("run.sh").metadata().unwrap().permissions());
    assert_ne!(mode & 0o111, 0, "{mode:o}");
}

/// AGENT-171 in part: copies that nobody needs any more take room that nobody sees. `doctor` names each with
/// its size and the way to get rid of it, and that way works. Nothing deletes them unasked.
#[tokio::test]
async fn doctor_names_the_copies_and_how_to_delete_them() {
    let stage = Stage::new([]).await;
    let line = async || {
        let ended = stage.run(&["doctor"]).await;
        ended.stdout.lines().find(|line| line.contains("swarms")).map(str::to_owned)
    };
    assert_eq!(line().await, None);
    let home = half_done(&stage).await;
    let says = line().await.unwrap();
    let project = stage.project.path().canonicalize().unwrap();
    assert!(says.starts_with("note") && says.contains(project.to_str().unwrap()), "{says}");
    // It is named as the settings name it. Behind a link, as every temporary folder of a Mac is, that is another path.
    let (_, place) = says.split_once(" in ").unwrap();
    let (place, size) = place.split_once(" (").unwrap();
    assert!(Path::new(place).canonicalize().unwrap() == home && size.contains("KB)"), "{says}");
    let (_, way) = says.split_once(": blinkcode ").unwrap();
    let way: Vec<&str> = way.split(' ').chain(["--yes"]).collect();

    // Without its session only the folder is left, which can still hold work.
    let sessions = stage.home.path().join("blinkcode/data/sessions");
    let aside = stage.home.path().join("aside");
    std::fs::rename(&sessions, &aside).unwrap();
    let says = line().await.unwrap();
    assert!(says.contains("before you delete it") && !says.contains("--resume"), "{says}");
    std::fs::rename(&aside, &sessions).unwrap();

    let ended = stage.run(&way).await;
    assert_eq!(ended.code, Some(0), "{way:?}: {}{}", ended.stdout, ended.stderr);
    assert!(!home.exists());
    assert_eq!(line().await, None);
}
