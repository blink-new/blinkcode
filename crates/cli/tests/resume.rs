//! What a session has again when it goes on, through the real program.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::fs;

use blinkcode_testkit::{Key, Reply, look::has_begun};
use serde_json::{Value, json};
use support::{person::*, *};

const OTHER: &str = "maker/other";

/// The first line of a run, and its session.
async fn run(stage: &Stage, args: &[&str]) -> (Value, String, Ended) {
    let ended = stage.run(&[&["-p", "go on", "--output-format", "stream-json"], args].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let start = ended.lines().into_iter().find(|line| line["type"] == "init").unwrap();
    let id = start["session_id"].as_str().unwrap().to_owned();
    (start, id, ended)
}

fn has(start: &Value) -> (&str, &str, &str) {
    let text = |name: &str| start[name].as_str().unwrap_or_default();
    (text("model"), text("permission_mode"), text("effort"))
}

async fn stage() -> Stage {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 200_000), (OTHER, 200_000)]);
    (0..12).for_each(|_| stage.model.push(Reply::text("Yes.")));
    stage
}

/// F-0497: model, mode, effort, to-do list and goal are as before, the folder is the one it is in,
/// and the command line still comes first.
#[tokio::test]
async fn a_session_goes_on_with_what_it_had() {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 200_000), (OTHER, 200_000)]);
    let todos = json!({"todos": [{"content": "Count the refunds", "status": "in_progress"}]});
    stage.model.push(Reply::tool_calls(&[("c1", "TodoWrite", todos)]));
    (0..12).for_each(|_| stage.model.push(Reply::text("Yes.")));
    let given = ["--model", OTHER, "--permission-mode", "plan", "--effort", "high"];
    let (first, id, _) = run(&stage, &given).await;
    assert_eq!(has(&first), (OTHER, "plan", "high"));

    let (again, same, _) = run(&stage, &["--resume", &id]).await;
    assert_eq!((has(&again), &same), (has(&first), &id));
    assert_eq!(again["cwd"], first["cwd"]);
    let asked = stage.asked().pop().unwrap();
    assert_eq!(asked["model"], OTHER);
    assert!(asked.to_string().contains("Count the refunds"), "{asked}");

    // What the command line says is what it has from then on.
    let (other, ..) = run(&stage, &["--continue", "--model", MODEL, "--permission-mode", "dontAsk"]).await;
    assert_eq!((has(&other).0, has(&other).1), (MODEL, "dont-ask"));
    let (after, ..) = run(&stage, &["--continue"]).await;
    assert_eq!(has(&after), has(&other));
    let (copy, new, _) = run(&stage, &["--continue", "--fork-session"]).await;
    assert_ne!(new, id);
    assert_eq!(has(&copy), has(&other));
}

/// F-0497: the mode without questions doesn't come back by itself, and it is said how it does. One
/// that asks less than usual comes back only in the folder in which it was chosen.
#[tokio::test]
async fn a_mode_that_asks_less_is_not_taken_over_silently() {
    let stage = stage().await;
    let usual = has(&run(&stage, &[]).await.0).1.to_owned();
    let (first, free, _) = run(&stage, &["--permission-mode", "bypass"]).await;
    assert_eq!(has(&first).1, "bypass");
    let (again, _, ended) = run(&stage, &["--resume", &free]).await;
    assert_eq!(has(&again).1, usual);
    assert!(ended.stderr.contains("--permission-mode bypass"), "{}", ended.stderr);

    let (_, auto, _) = run(&stage, &["--permission-mode", "auto"]).await;
    assert_eq!(has(&run(&stage, &["--resume", &auto]).await.0).1, "auto");
    // By now the project brings something that waits for a yes, so it isn't trusted.
    let hook = json!({"hooks": {"PreToolUse": [{"hooks": [{"type": "command", "command": "true"}]}]}});
    let settings = stage.write(".claude/settings.json", &hook.to_string());
    assert_eq!(has(&run(&stage, &["--resume", &auto]).await.0).1, "default");
    fs::remove_file(settings).unwrap();
    // What it ran in last is what it has, until somebody chooses again.
    let (_, auto, _) = run(&stage, &["--permission-mode", "auto"]).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let mut program = stage.command(&["-p", "go on", "--output-format", "stream-json", "--resume", &auto]);
    program.current_dir(elsewhere.path());
    let ended = stage.end(program, None).await;
    assert_ne!(has(&ended.lines()[0]).1, "auto", "{}", ended.stdout);
}

/// F-0497, F-0503: a session somebody sent says what was talked about, and never what may happen
/// without a question.
#[tokio::test]
async fn a_session_from_somebody_else_brings_no_mode() {
    let stage = stage().await;
    let (_, id, _) = run(&stage, &["--permission-mode", "auto"]).await;
    let file = stage.project.path().join("sent.json");
    let name = file.to_str().unwrap();
    assert_eq!(stage.run(&["sessions", "export", &id, "--output", name]).await.code, Some(0));
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(r#""permission_mode":"auto""#), "{text}");
    let brought = stage.run(&["sessions", "import", name]).await;
    let (start, ..) = run(&stage, &["--resume", brought.stdout.trim()]).await;
    assert_eq!(has(&start).1, "default");
}

/// F-0498: a session from another folder asks where to work, commands run there, and it is asked
/// only once.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_from_another_folder_asks_where_to_work() {
    let stage = Stage::new([Reply::text("Yes.")]).await;
    let (_, id, _) = run(&stage, &[]).await;
    let (home, elsewhere) = (stage.project.path().to_owned(), tempfile::tempdir().unwrap());
    fs::write(home.join("home.txt"), "").unwrap();
    fs::write(elsewhere.path().join("elsewhere.txt"), "").unwrap();
    let there = Stage { project: elsewhere, ..stage };
    // Where a command ran is seen in what it says to the model.
    let where_it_runs = |round: u32, answer: Option<&str>| {
        let terminal = open(&there, &["--permission-mode", "bypass", "--resume", &id], &[]);
        if let Some(answer) = answer {
            terminal.wait_for("1 or 2, enter is 1").unwrap();
            terminal.type_text(answer).unwrap();
            terminal.press(Key::Enter).unwrap();
        }
        terminal.wait_until("the session to begin", has_begun).unwrap();
        assert!(answer.is_some() || !terminal.screen().contains("1 or 2"), "{}", terminal.screen());
        there.model.push(Reply::tool_calls(&[("c1", "Glob", json!({"pattern": "*.txt"}))]));
        there.model.push(Reply::text(&format!("Looked {round}.")));
        let before = there.asked().len();
        say(&terminal, "look around");
        terminal.wait_for(&format!("Looked {round}.")).unwrap();
        assert_eq!(leave(terminal), 0);
        let asked = &there.asked()[before + 1];
        last_text(asked)
    };
    assert!(where_it_runs(1, Some("")).contains("home.txt"));
    assert!(where_it_runs(2, Some("2")).contains("elsewhere.txt"));
    assert!(where_it_runs(3, None).contains("elsewhere.txt"));
}

/// F-0500: what the model read first stays the same to the byte, also when the instructions of the
/// project are others by now. So everything before counts as cached.
#[tokio::test]
async fn a_resumed_session_begins_with_the_same_bytes() {
    let stage = stage().await;
    stage.write("AGENTS.md", "Use four spaces.\n");
    let (_, id, _) = run(&stage, &[]).await;
    stage.write("AGENTS.md", "Use tabs.\n");
    run(&stage, &["--resume", &id]).await;
    let asked = stage.asked();
    let [first, second] = &asked[..] else { panic!("{asked:?}") };
    let messages = |request: &Value| request["messages"].as_array().unwrap().clone();
    let (before, now) = (messages(first), messages(second));
    assert!(first.to_string().contains("Use four spaces."), "{first}");
    assert_eq!(now[..before.len()], before);
    assert_eq!(first["tools"], second["tools"]);
}
