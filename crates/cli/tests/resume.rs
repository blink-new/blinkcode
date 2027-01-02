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
    (0..20).for_each(|_| stage.model.push(Reply::text("Yes.")));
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
    // But for the mode, which was for that run: a script says it with every start.
    let (after, ..) = run(&stage, &["--continue"]).await;
    assert_eq!((has(&after).0, has(&after).1), (MODEL, "plan"));
    let (copy, new, _) = run(&stage, &["--continue", "--fork-session"]).await;
    assert_ne!(new, id);
    assert_eq!(has(&copy), has(&after));
}

/// F-0497: a script never gets more from an earlier session than its own start gives, and not without the questions the
/// session had.
#[tokio::test]
async fn a_script_gets_no_mode_that_asks_less() {
    let stage = stage().await;
    let usual = has(&run(&stage, &[]).await.0).1.to_owned();
    for (left, comes_back) in
        [("bypass", &*usual), ("auto", &*usual), ("plan", "plan"), ("dontAsk", "dont-ask")]
    {
        let (_, id, _) = run(&stage, &["--permission-mode", left]).await;
        let (again, _, ended) = run(&stage, &["--resume", &id]).await;
        assert_eq!(has(&again).1, comes_back, "left in {left}");
        let is_told = ended.stderr.contains("--permission-mode bypass");
        assert_eq!(is_told, left == "bypass", "{}", ended.stderr);
        // What the command line names always counts, also where it asks less than before.
        let (named, ..) = run(&stage, &["--resume", &id, "--permission-mode", "accept-edits"]).await;
        assert_eq!(has(&named).1, "accept-edits", "left in {left}");
    }
}

/// F-0497, F-0498: at the screen a session comes back in the mode that was chosen in it. One that asks less than usual
/// was chosen for its folder, as long as the person trusts that, and comes back nowhere else.
#[tokio::test(flavor = "multi_thread")]
async fn a_mode_that_asks_less_comes_back_only_where_it_was_chosen() {
    let stage = stage().await;
    let id = run(&stage, &[]).await.1;
    let args = ["--settings", r#"{"permissions": {"defaultMode": "default"}}"#, "--resume", &id];
    let begins = |stage: &Stage, answer: Option<&str>| {
        let terminal = open(stage, &args, &[]);
        if let Some(answer) = answer {
            terminal.wait_for("1 or 2, enter is 1").unwrap();
            terminal.type_text(answer).unwrap();
            terminal.press(Key::Enter).unwrap();
        }
        terminal.wait_until("the session to begin", has_begun).unwrap();
        terminal
    };
    let terminal = begins(&stage, None);
    terminal.wait_for("Ask first on").unwrap();
    say(&terminal, "/mode accept-edits");
    terminal.wait_for("Accept edits on").unwrap();
    say(&terminal, "remember that");
    terminal.wait_for("Yes.").unwrap();
    assert_eq!(leave(terminal), 0);
    let terminal = begins(&stage, None);
    terminal.wait_for("Accept edits on").unwrap();
    assert_eq!(leave(terminal), 0);

    // By now the project brings something that waits for a yes, so it isn't trusted.
    let hook = json!({"hooks": {"PreToolUse": [{"hooks": [{"type": "command", "command": "true"}]}]}});
    let settings = stage.write(".claude/settings.json", &hook.to_string());
    let terminal = open(&stage, &[&args[..], &["--fork-session"]].concat(), &[]);
    terminal.wait_for("Ask first on").unwrap();
    drop(terminal);
    fs::remove_file(settings).unwrap();

    let there = Stage { project: tempfile::tempdir().unwrap(), ..stage };
    let terminal = begins(&there, Some("2"));
    terminal.wait_for("Ask first on").unwrap();
    say(&terminal, "look around");
    terminal.wait_for("Yes.").unwrap();
    assert_eq!(leave(terminal), 0);
    let terminal = begins(&there, None);
    terminal.wait_for("Ask first on").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0497, F-0503: a session somebody sent says what was talked about, and never what may happen
/// without a question.
#[tokio::test]
async fn a_session_from_somebody_else_brings_no_mode() {
    let stage = stage().await;
    let usual = has(&run(&stage, &[]).await.0).1.to_owned();
    let (_, id, _) = run(&stage, &["--permission-mode", "auto"]).await;
    let file = stage.project.path().join("sent.json");
    let name = file.to_str().unwrap();
    assert_eq!(stage.run(&["sessions", "export", &id, "--output", name]).await.code, Some(0));
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(r#""permission_mode":"auto""#), "{text}");
    let brought = stage.run(&["sessions", "import", name]).await;
    let (start, ..) = run(&stage, &["--resume", brought.stdout.trim()]).await;
    assert_eq!(has(&start).1, usual);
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

/// On a new computer the list of models comes after everything else is ready. The level that somebody named is in the
/// first line and in the first request all the same.
#[tokio::test]
async fn the_first_run_on_a_computer_knows_the_level_that_was_named() {
    let stage = Stage::new([Reply::text("Yes.")]).await;
    let list = json!({"data": [{"id": OTHER, "type": "language", "context_window": 200_000,
        "supported_parameters": ["tools"], "reasoning_options": [{"type": "effort", "values": ["low", "high"]}]}]});
    let late = std::time::Duration::from_millis(700);
    stage.model.route("/api/v1/ai/models", Reply::json(list).with_pause(late));
    let (first, ..) = run(&stage, &["--model", OTHER, "--effort", "high"]).await;
    assert_eq!(has(&first).2, "high");
    let sent = stage.asked().pop().unwrap();
    assert!(sent.to_string().contains("\"high\""), "{sent}");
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

/// A key brings the sessions of other folders into the list, with where they are, and one of them goes on there.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_key_lists_the_sessions_of_all_folders() {
    let stage = Stage::new([Reply::text("Seven."), Reply::text("Eight.")]).await;
    run(&stage, &[]).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let there = stage.project.path().file_name().unwrap().to_str().unwrap().to_owned();
    let stage = Stage { project: elsewhere, ..stage };
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.type_text("/resume ").unwrap();
    let screen = terminal.wait_for("No earlier sessions in this folder. 1 in another folder").unwrap();
    assert!(screen.contains("ctrl+a all folders"), "{screen}");
    // So it is when words are looked for that only stand in a session of another folder.
    terminal.type_text("Seven").unwrap();
    terminal.wait_for("No session in this folder matches. 1 in another folder").unwrap();
    terminal.press(Key::Ctrl('a')).unwrap();
    let screen = terminal.wait_for("ctrl+a this folder").unwrap();
    assert!(!screen.contains("No earlier sessions in this folder"), "{screen}");
    terminal.wait_for(&there).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("1 or 2, enter is 1").unwrap();
    terminal.press(Key::Enter).unwrap();
    let is_there = |screen: &str| screen.contains("Seven.") && screen.contains(&there);
    terminal.wait_until("the other session in its folder", is_there).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// Nobody can look for a while, as when another program has the files for itself. Then nobody hears that there are no
/// sessions, and `--continue` begins no new one and goes on with no earlier one. The list asks again by itself.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_look_that_fails_says_so_and_goes_on_with_nothing() {
    use std::{os::unix::fs::PermissionsExt as _, path::Path};
    let stage = Stage::new([Reply::text("Seven."), Reply::text("Eight."), Reply::text("Nine.")]).await;
    run(&stage, &[]).await;
    let sessions = stage.home.path().join("blinkcode/data/sessions");
    let mut folders = fs::read_dir(&sessions).unwrap().map(|entry| entry.unwrap().path());
    let folder = folders.find(|path| path.join("project.json").exists()).unwrap();
    let may = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    let asked = stage.asked().len();

    may(&folder, 0o000);
    assert!(fs::read_dir(&folder).is_err(), "whoever runs this may read everything");
    let ended = stage.run(&["-p", "--continue", "go on"]).await;
    assert_eq!(ended.code, Some(1), "{}", ended.stderr);
    assert!(ended.stderr.contains("can't be read right now"), "{}", ended.stderr);
    let mut terminal = open(&stage, &["--continue"], &[]);
    terminal.wait_for("can't be read right now").unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 1);

    may(&folder, 0o700);
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    may(&folder, 0o000);
    terminal.type_text("/resume ").unwrap();
    let screen = terminal.wait_for("Your sessions can't be read right now. Try again in a moment").unwrap();
    assert!(!screen.contains("No earlier sessions"), "{screen}");
    may(&folder, 0o700);
    terminal.press(Key::Backspace).unwrap();
    terminal.type_text(" ").unwrap();
    terminal.wait_for("1 prompt").unwrap();
    assert_eq!(leave(terminal), 0);

    // Only the last one is closed, and the one before it is no answer.
    run(&stage, &[]).await;
    let files = fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path());
    let files = files.filter(|path| path.extension().is_some_and(|end| end == "jsonl"));
    let last = files.max_by_key(|path| fs::metadata(path).unwrap().modified().unwrap()).unwrap();
    may(&last, 0o000);
    let ended = stage.run(&["-p", "--continue", "go on"]).await;
    may(&last, 0o600);
    assert_eq!(ended.code, Some(1), "{}", ended.stderr);
    // The list may know it already, and then the file itself says why.
    let says = ["The last session can't be read right now", "Permission denied"];
    assert!(says.iter().any(|words| ended.stderr.contains(words)), "{}", ended.stderr);
    assert_eq!(stage.asked().len(), asked + 1, "nothing went to the model");
}

/// The last session is damaged for good. `--continue` says so and names the way to the others, and that way is open: the
/// list names the damaged one, and an earlier one goes on.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_last_session_locks_nobody_out() {
    let stage = Stage::new([Reply::text("Seven."), Reply::text("Eight.")]).await;
    run(&stage, &[]).await;
    let (_, last, _) = run(&stage, &[]).await;
    fs::write(file_of(&stage, &last), "x\ny\n").unwrap();
    let ended = stage.run(&["-p", "--continue", "go on"]).await;
    assert_eq!(ended.code, Some(1), "{}", ended.stderr);
    assert!(ended.stderr.contains("choose another one with --resume"), "{}", ended.stderr);
    let listed = stage.run(&["sessions", "list"]).await;
    assert_eq!(listed.stdout.lines().count(), 2, "{}", listed.stdout);

    let terminal = open(&stage, &["--resume"], &[]);
    let both = |screen: &str| screen.contains("(can't be read)") && screen.contains("1 prompt");
    terminal.wait_until("both sessions", both).unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Seven.").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// A script hears that a list isn't whole, and only then.
#[cfg(unix)]
#[tokio::test]
async fn a_script_hears_that_sessions_are_missing() {
    use std::os::unix::fs::PermissionsExt as _;
    let stage = Stage::new([Reply::text("Seven.")]).await;
    let (_, id, _) = run(&stage, &[]).await;
    let list = async || {
        let ended = stage.run(&["sessions", "list", "--json"]).await;
        serde_json::from_str::<Value>(&ended.stdout).unwrap()
    };
    assert!(list().await.get("missing").is_none());
    // One that nobody has read yet.
    let file = file_of(&stage, &id);
    let last = if id.ends_with('x') { 'y' } else { 'x' };
    let other = file.with_file_name(format!("{}{last}.jsonl", &id[..id.len() - 1]));
    fs::copy(&file, &other).unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o000)).unwrap();
    let all = list().await;
    assert!(all["missing"].as_str().is_some_and(|why| why.contains("can't be read right now")), "{all}");
    assert_eq!(all["sessions"].as_array().unwrap().len(), 2, "{all}");
}
