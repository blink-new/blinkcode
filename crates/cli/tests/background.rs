//! `--background`: the real program without a terminal, and people who look in.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{path::PathBuf, sync::Arc, time::Duration};

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{has_choice, is_chosen, is_idle},
};
use serde_json::{Value, json};
use support::{person::*, *};
use tokio::sync::Barrier;

/// Ends one that a broken test left behind.
const AT_MOST: [&str; 2] = ["--max-time", "90s"];

/// Starts a session in the background and gives its id.
async fn start(stage: &Stage, task: &str, more: &[&str]) -> String {
    let ended = stage.run(&[&["--background"], &AT_MOST[..], more, &["--", task]].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let id = ended.stdout.trim().to_owned();
    assert_eq!(id.len(), 26, "only the id, for a script: {}", ended.stdout);
    id
}

/// The sockets of the sessions that run.
fn doors(stage: &Stage) -> Vec<PathBuf> {
    let run = stage.home.path().join("blinkcode/data/run");
    std::fs::read_dir(run).into_iter().flatten().map(|entry| entry.unwrap().path()).collect()
}

/// Waits until no session runs in the background any more.
async fn until_over(stage: &Stage) {
    let look = async {
        while !doors(stage).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(HANGS, look).await.expect("the session ends by itself");
}

fn write(name: &str) -> Reply {
    Reply::tool_calls(&[("w", "Write", json!({"file_path": name, "content": "plums\n"}))])
}

fn wait_for_question(terminal: &Terminal, text: &str) {
    terminal.wait_until(text, |screen| screen.contains(text) && is_chosen(screen, "1 ")).unwrap();
}

/// All that the session recorded, from its file.
fn recorded(stage: &Stage, id: &str) -> Vec<Value> {
    let sessions = stage.home.path().join("blinkcode/data/sessions");
    let folders = std::fs::read_dir(sessions).unwrap().map(|entry| entry.unwrap().path());
    let file = folders.map(|folder| folder.join(format!("{id}.jsonl"))).find(|file| file.exists()).unwrap();
    let text = std::fs::read_to_string(file).unwrap();
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

/// F-0262: the terminal is gone in the middle of the work, and the work comes to its end. Whoever
/// opens the session again sees it, and goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_goes_on_when_its_terminal_is_closed() {
    let gate = Arc::new(Barrier::new(2));
    let stage = Stage::new([write("note.txt").waits_at(&gate), Reply::text("The note is written.")]).await;
    let script = "\"$BLINKCODE\" --background --max-time 90s --permission-mode acceptEdits 'Write a note' > id; exec sleep 600";
    let terminal = open_shell(&stage, script, &[]);
    terminal.wait_for("It works in the background, also when you close this terminal").unwrap();
    stage.until_asked(1).await;
    drop(terminal);
    gate.wait().await;
    until_over(&stage).await;
    assert_eq!(stage.read("note.txt"), "plums\n");

    let id = stage.read("id");
    stage.model.push(Reply::text("You're welcome."));
    let terminal = open(&stage, &["--resume", id.trim()], &[]);
    terminal.wait_for("The note is written.").unwrap();
    say(&terminal, "Thank you");
    let screen = terminal.wait_for("You're welcome.").unwrap();
    assert!(!screen.contains("runs in the background"), "it is over: {screen}");
    assert_eq!(leave(terminal), 0);
}

/// Two people look in at once. Both see the same, one answers for both, and the session notes over
/// which connection. When the last one leaves and nothing is left to do, it ends.
#[tokio::test(flavor = "multi_thread")]
async fn two_screens_see_one_session_and_one_answers_for_both() {
    let gate = Arc::new(Barrier::new(2));
    let stage = Stage::new([write("note.txt").waits_at(&gate), Reply::text("The note is written.")]).await;
    let id = start(&stage, "Write a note", ASKS).await;
    let screens = [0, 1].map(|_| open(&stage, &["--resume", &id], &[]));
    for screen in &screens {
        screen.wait_for("This session runs in the background. When you leave, it goes on.").unwrap();
        // It may have looked in before the prompt was there.
        screen.wait_for("Write a note").unwrap();
    }
    gate.wait().await;
    for screen in &screens {
        wait_for_question(screen, "note.txt");
    }
    screens[1].press(Key::Enter).unwrap();
    for screen in &screens {
        let shown = screen.wait_for("The note is written.").unwrap();
        assert!(!has_choice(&shown, "1 "), "nobody is asked any more: {shown}");
    }
    assert_eq!(stage.read("note.txt"), "plums\n");
    let [first, second] = screens;
    for screen in [first, second] {
        assert!(!doors(&stage).is_empty(), "it stays while somebody looks");
        assert_eq!(leave(screen), 0);
    }
    until_over(&stage).await;

    let events = recorded(&stage, &id);
    let of = |kind: &str| events.iter().filter(|event| event["type"] == kind).collect::<Vec<_>>();
    let (joined, left) = (of("screen_joined"), of("screen_left"));
    assert_eq!((joined.len(), left.len()), (2, 2));
    let program = PathBuf::from(env!("CARGO_BIN_EXE_blinkcode")).canonicalize().unwrap();
    assert_eq!(joined[0]["program"], program.to_str().unwrap(), "the system says who it is");
    let by = of("permission_resolved")[0]["by"].as_str().unwrap().to_owned();
    let is_one = |event: &&&Value| by.starts_with(&format!("person, process {} ", event["process"]));
    assert!(joined.iter().any(|event| is_one(&event)), "{by}");
}

/// F-0498: it works in its own folder, whoever looks in from where. So nobody is asked where to work. What it
/// waits for stands in the list of open sessions.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_looks_in_from_another_folder_is_taken_there() {
    let stage = Stage::new([write("note.txt"), Reply::text("The note is written.")]).await;
    let id = start(&stage, "Write a note", ASKS).await;
    eventually(|| recorded(&stage, &id).iter().any(|event| event["type"] == "permission_requested")).await;
    let (home, elsewhere) = (stage.project.path().to_owned(), tempfile::tempdir().unwrap());
    let there = Stage { project: elsewhere, ..stage };
    let list = there.run(&["agents"]).await.stdout;
    assert!(list.contains(&format!("{id}  needs you")) && list.contains("asks: "), "{list}");
    let terminal = open(&there, &["--resume", &id], &[]);
    wait_for_question(&terminal, "note.txt");
    assert!(!terminal.scrollback().contains("1 or 2"), "{}", terminal.scrollback());
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("The note is written.").unwrap();
    assert!(home.join("note.txt").exists() && !there.project.path().join("note.txt").exists());
    assert_eq!(leave(terminal), 0);
    until_over(&there).await;
}

/// Each has a limit of its own, so whoever starts one hears first how many are at work, and what all of them may still
/// spend. What one has spent is no longer in that.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_starts_one_hears_of_the_others() {
    let stage = Stage::new([write("note.txt").with_usage(1_000_000, 0, 0)]).await;
    stage.has_models(&[("lab/big", 2_000_000)]);
    let start = async |more: &[&str]| {
        let args = ["--background", "--max-time", "90s", "--model", "lab/big"];
        let ended = stage.run(&[&args, ASKS, more, &["--", "go"]].concat()).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        (ended.stdout.trim().to_owned(), ended.stderr)
    };
    let (first, said) = start(&["--max-budget-usd", "3"]).await;
    assert!(!said.contains("at work here"), "{said}");
    eventually(|| recorded(&stage, &first).iter().any(|event| event["type"] == "permission_requested")).await;
    let never = Arc::new(Barrier::new(100));
    let mut ids = vec![first];
    for words in [
        "1 other session is at work here. Together with this one it may spend up to $12.00 more.",
        "2 other sessions are at work here. Together with this one they may spend up to $22.00 more.",
    ] {
        stage.model.push(Reply::text("never").waits_at(&never));
        let (id, said) = start(&[]).await;
        let (others, this) = (said.find(words), said.find("It works in the background"));
        assert!(others.is_some() && others < this, "{said}");
        ids.push(id);
    }
    for id in ids {
        assert_eq!(stage.run(&["agents", "stop", &id]).await.code, Some(0));
    }
    until_over(&stage).await;
}

/// Nobody watches it, and for somebody on a small plan $10 can be a whole month. So it takes half of the credits at
/// most, and says so in what really pays.
#[tokio::test]
async fn the_limit_fits_what_is_left_and_is_said_in_what_pays() {
    let credits = |left: f64| json!({"data": {"remaining": 0, "plan_credits": left}});
    for (account, more, words) in [
        (credits(120.0), ASKS, "for at most 40 of your 120 credits and 90 s of work. It ends"),
        (credits(50.0), ASKS, "for at most 25 of your 50 credits and 90 s of work. It ends"),
        (
            credits(50.0),
            &["--max-budget-usd", "5"],
            "for $5.00 (20 of your 50 credits) and 90 s of work at most.",
        ),
        (json!({"data": {"remaining": 1, "plan_credits": 10}}), ASKS, "for $2.25 and 90 s of work at most."),
        (json!({"error": "no"}), ASKS, "for $3.00 and 90 s of work at most."),
        (json!({"data": {"remaining": 1_000}}), ASKS, "for $10.00 and 90 s of work at most."),
        (
            credits(50.0),
            &["--permission-mode", "bypass"],
            "Full access is on, so it asks about almost nothing.",
        ),
    ] {
        let stage = Stage::new([Reply::text("Done.")]).await;
        stage.model.route("/api/v1/ai/credits", Reply::json(account));
        let ended = stage.run(&[&["--background"], &AT_MOST[..], more, &["--", "go"]].concat()).await;
        assert!(ended.code == Some(0) && ended.stderr.contains(words), "{words}: {}", ended.stderr);
        assert_eq!(
            more.contains(&"bypass"),
            !ended.stderr.contains("it waits 24 h for you"),
            "{}",
            ended.stderr
        );
        until_over(&stage).await;
    }
}

/// Half of the credits was said. When an answer says that they count less than we thought, it is less in dollars.
#[tokio::test(flavor = "multi_thread")]
async fn the_limit_follows_what_a_credit_counts() {
    let usage = json!({"prompt_tokens": 100, "completion_tokens": 10, "cost": 0.5, "credits": 5,
        "paid_with": "plan_credits"});
    let call = json!({"index": 0, "id": "w", "function": {"name": "Write",
        "arguments": json!({"file_path": "note.txt", "content": "plums\n"}).to_string()}});
    let asks = Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [call]}, "finish_reason": "tool_calls"}]}),
        json!({"choices": [], "usage": usage}),
    ]);
    let stage = Stage::new([asks]).await;
    let account = json!({"data": {"remaining": 0, "plan_credits": 120}});
    stage.model.route("/api/v1/ai/credits", Reply::json(account));
    let id = start(&stage, "go", ASKS).await;
    eventually(|| recorded(&stage, &id).iter().any(|event| event["type"] == "permission_requested")).await;
    stage.model.push(Reply::text("Done."));
    let more = ["--background", "--max-time", "90s", "--max-budget-usd", "1", "--", "go"];
    let ended = stage.run(&more).await;
    // 40 credits at $0.10 are $4, and $0.50 of it are spent.
    assert!(
        ended.stderr.contains("Together with this one it may spend up to $4.50 more."),
        "{}",
        ended.stderr
    );
    assert_eq!(stage.run(&["agents", "stop", &id]).await.code, Some(0));
    until_over(&stage).await;
}

/// F-0263: from the shell, in the middle of a command. Its command ends too, nothing of it runs any more, and it can be
/// gone on with. What doesn't run can't be stopped.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_in_the_background_is_stopped_from_the_shell() {
    let stage = Stage::new([]).await;
    let long = json!({"command": "touch runs; sleep 600; touch went_on"});
    stage.model.push(Reply::tool_calls(&[("b", "Bash", long)]));
    let id = start(&stage, "Wait for it", &["--permission-mode", "acceptEdits"]).await;
    eventually(|| stage.project.path().join("runs").exists()).await;
    let listed = stage.run(&["agents", "--json"]).await.stdout;
    assert!(listed.contains(&id) && listed.contains(r#""state":"works""#), "{listed}");
    let ended = stage.run(&["agents", "stop", &id]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(ended.stderr.contains(&format!("To go on: blinkcode --resume {id}")), "{}", ended.stderr);
    until_over(&stage).await;
    assert_eq!(stage.run(&["agents"]).await.stdout, "", "nothing is open");
    let said =
        |event: &Value| event["text"].as_str().is_some_and(|text| text.starts_with("Stopped by process "));
    assert!(recorded(&stage, &id).iter().any(said), "the session knows why");
    let again = stage.run(&["agents", "stop", &id]).await;
    assert!(again.code == Some(1) && again.stderr.contains("isn't running"), "{}", again.stderr);

    stage.model.push(Reply::text("It was stopped."));
    let ended = stage.run(&["-p", "What happened?", "--resume", &id]).await;
    assert_eq!(ended.stdout, "It was stopped.\n", "{}", ended.stderr);
    assert!(!stage.project.path().join("went_on").exists());
}

/// Nobody reads later that a limit can't be kept, so it is said before anything starts.
#[tokio::test]
async fn a_model_without_a_price_does_not_start_in_the_background() {
    let stage = Stage::new([]).await;
    let model = json!({"id": "lab/new", "type": "language", "context_window": 200_000, "max_tokens": 8_000,
        "modalities": {"input": ["text"]}, "supported_parameters": ["tools"]});
    stage.model.route("/api/v1/ai/models", Reply::json(json!({ "data": [model] })));
    let ended = stage.run(&["--background", "--model", "lab/new", "Write a note"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(2), ""), "{}", ended.stderr);
    assert!(ended.stderr.contains("no known price") && ended.stderr.contains("$10.00"), "{}", ended.stderr);
    assert!(doors(&stage).is_empty() && stage.asked().is_empty());
}

/// F-0262: `/background` in the middle of a step. The command that runs comes to its end, the window
/// closes, and another process goes on with the same turn: what was typed meanwhile is read, nothing
/// runs twice, and the receipt at the end is for all of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_on_the_screen_goes_on_without_its_window() {
    let stage = Stage::apart().await;
    let work = "echo x >> ran; until [ -e go ]; do sleep 0.02; done; echo '3 passed in 0.01s'";
    stage.write("run_tests.sh", work);
    let bash = json!({"command": "sh ./run_tests.sh"});
    stage.model.push(Reply::tool_calls(&[("w", "Write", json!({"file_path": "a.txt", "content": "a\n"}))]));
    stage.model.push(Reply::tool_calls(&[("b", "Bash", bash)]));
    let gate = Arc::new(Barrier::new(2));
    stage.model.push(Reply::text("Done, and all tests pass.").waits_at(&gate));
    let mut terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "Write a and test it");
    eventually(|| stage.project.path().join("ran").exists()).await;
    say(&terminal, "Tell me what you did");
    terminal.wait_for("Say more while it works").unwrap();
    say(&terminal, "/background");
    terminal.wait_for("It goes to the background after this step.").unwrap();
    stage.write("go", "");
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    let said = terminal.scrollback() + &terminal.screen();
    assert!(said.contains("It works in the background, also when you close this terminal"), "{said}");
    drop(terminal);
    gate.wait().await;
    until_over(&stage).await;

    let asked = stage.asked();
    assert_eq!(asked.len(), 3, "each step once");
    assert!(asked[2]["messages"].to_string().contains("Tell me what you did"), "what was typed goes along");
    assert_eq!(stage.read("ran"), "x\n");
    let id = said.split("--resume ").nth(1).unwrap().split_whitespace().next().unwrap().to_owned();
    let events = recorded(&stage, &id);
    let receipts: Vec<_> = events.iter().filter(|event| event["type"] == "turn_receipt").collect();
    assert_eq!(receipts.len(), 1, "one turn, and one receipt");
    let receipt = &receipts[0]["receipt"];
    assert_eq!(receipt["checks"][0]["command"], "sh ./run_tests.sh", "{receipt}");
    assert_eq!((&receipt["files"]["created"], &receipt["unproved"]), (&json!(3), &json!([])), "{receipt}");
}

/// The way back, also in the middle of a step: the command comes to its end, its process ends, and this window goes on
/// with the same turn. Nothing runs twice, one receipt is for all of it, and everything can be changed again.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_in_the_background_comes_back_into_the_window() {
    let stage = Stage::apart().await;
    let work = "echo x >> ran; until [ -e go ]; do sleep 0.02; done; echo '3 passed in 0.01s'";
    stage.write("run_tests.sh", work);
    let bash = json!({"command": "sh ./run_tests.sh"});
    stage.model.push(Reply::tool_calls(&[("w", "Write", json!({"file_path": "a.txt", "content": "a\n"}))]));
    stage.model.push(Reply::tool_calls(&[("b", "Bash", bash)]));
    stage.model.push(Reply::text("Done, and all tests pass."));
    let options = ["--permission-mode", "acceptEdits", "--append-system-prompt", "Plums are blue."];
    let id = start(&stage, "Write a and test it", &options).await;
    eventually(|| stage.project.path().join("ran").exists()).await;
    let terminal = open(&stage, &["--resume", &id], &[]);
    terminal.wait_for("This session runs in the background.").unwrap();
    say(&terminal, "/mode plan");
    wait_for_words(&terminal, "/foreground brings it back into this window. Or stop it");
    say(&terminal, "/foreground");
    terminal.wait_for("It comes back into this window after this step.").unwrap();
    assert_eq!(stage.asked().len(), 2);
    stage.write("go", "");
    terminal.wait_for("Done, and all tests pass.").unwrap();
    until_over(&stage).await;
    let asked = stage.asked();
    assert_eq!((asked.len(), stage.read("ran").as_str()), (3, "x\n"), "each step once");
    assert!(asked[2].to_string().contains("Plums are blue."), "with the options of its start");
    terminal.wait_until("the prompt again", is_idle).unwrap();
    say(&terminal, "/mode plan");
    terminal.wait_for("Plan mode on").unwrap();
    say(&terminal, "/foreground");
    terminal.wait_for("This session is in this window already.").unwrap();
    assert_eq!(leave(terminal), 0);
    let events = recorded(&stage, &id);
    let receipts: Vec<_> = events.iter().filter(|event| event["type"] == "turn_receipt").collect();
    assert_eq!(receipts.len(), 1, "one turn, and one receipt");
    assert_eq!(receipts[0]["receipt"]["checks"][0]["command"], "sh ./run_tests.sh", "{}", receipts[0]);
}

/// What can't go along is said first, and so is why it can't be done now.
#[tokio::test(flavor = "multi_thread")]
async fn background_says_what_stands_in_its_way() {
    let stage = Stage::apart().await;
    let server = json!({"command": "echo up; exec sleep 600", "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("b", "Bash", server)]));
    stage.model.push(write("note.txt"));
    let never = Arc::new(Barrier::new(100));
    stage.model.push(Reply::text("never").waits_at(&never));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/background");
    terminal.wait_for("Nothing is at work. Leave with /exit").unwrap();
    say(&terminal, "Start it and write a note");
    wait_for_question(&terminal, "note.txt");
    terminal.press(Key::Enter).unwrap();
    stage.until_asked(3).await;
    // One of the person's own belongs to this window too.
    terminal.type_text("!").unwrap();
    terminal.wait_for("Run a command outside the sandbox").unwrap();
    terminal.type_text("touch mine; sleep 600").unwrap();
    terminal.wait_for("touch mine; sleep 600").unwrap();
    terminal.press(Key::Enter).unwrap();
    eventually(|| stage.project.path().join("mine").exists()).await;
    say(&terminal, "/bg");
    terminal.wait_for("2 commands would end, because they belong to this window.").unwrap();
    assert!(doors(&stage).is_empty(), "nothing has gone anywhere");
    // Each key stops one thing, and the person's own comes first.
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("stopped after").unwrap();
    leave_at_once(terminal);
}

/// When the next process doesn't come up, the person still has the session, with the turn at work.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_can_not_go_goes_on_here() {
    let stage = Stage::apart().await;
    // No socket can be made where a file is.
    std::fs::create_dir_all(stage.home.path().join("blinkcode/data")).unwrap();
    std::fs::write(stage.home.path().join("blinkcode/data/run"), "").unwrap();
    let wait = json!({"command": "touch runs; until [ -e go ]; do sleep 0.02; done; echo plums"});
    stage.model.push(Reply::tool_calls(&[("b", "Bash", wait)]));
    stage.model.push(Reply::text("It said plums."));
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "What does it say?");
    eventually(|| stage.project.path().join("runs").exists()).await;
    say(&terminal, "/background");
    terminal.wait_for("after this step").unwrap();
    stage.write("go", "");
    terminal.wait_for("It couldn't go to the background, so it goes on here.").unwrap();
    terminal.wait_for("It said plums.").unwrap();
    assert_eq!(stage.asked().len(), 2, "it goes on with the next step");
    assert!(last_text(&stage.asked()[1]).contains("plums"));
    assert_eq!(leave(terminal), 0);
}

/// It is on its way, and can't write its log yet. What ran now would run once more if it came to nothing.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_runs_before_it_is_ready() {
    let stage = Stage::new([]).await;
    let wait = json!({"command": "touch runs; until [ -e go ]; do sleep 0.02; done; echo plums"});
    stage.model.push(Reply::tool_calls(&[("b", "Bash", wait)]));
    stage.model.push(Reply::text("It said plums."));
    let logs = stage.home.path().join("blinkcode/data/logs");
    std::fs::create_dir_all(&logs).unwrap();
    // Nobody can write into a pipe before somebody reads it.
    let log = logs.join("background.log");
    assert!(std::process::Command::new("mkfifo").arg(&log).status().unwrap().success());
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "What does it say?");
    eventually(|| stage.project.path().join("runs").exists()).await;
    say(&terminal, "/background");
    terminal.wait_for("after this step").unwrap();
    stage.write("go", "");
    terminal.wait_for("It works in the background").unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(stage.asked().len(), 1);
    let _reads = tokio::task::spawn_blocking(move || std::fs::File::open(log)).await.unwrap().unwrap();
    stage.until_asked(2).await;
    until_over(&stage).await;
}

async fn eventually(is_so: impl Fn() -> bool) {
    let look = async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(HANGS, look).await.expect("it comes");
}

/// While something is at work: once to stop it, and twice to leave.
fn leave_at_once(terminal: Terminal) {
    terminal.press(Key::Ctrl('c')).unwrap();
    leave(terminal);
}

/// Nobody comes to answer. It ends after the time that the settings say, and whoever goes on with it
/// is asked again.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_that_nobody_answers_waits_for_whoever_comes_later() {
    let stage = Stage::new([write("note.txt")]).await;
    let settings = r#"{"background": {"waitHours": 0.0001}}"#;
    let id = start(&stage, "Write a note", &[ASKS, &["--settings", settings]].concat()).await;
    until_over(&stage).await;
    let events = recorded(&stage, &id);
    let said = |event: &Value| event["text"].as_str().is_some_and(|text| text.starts_with("Nobody answered"));
    assert!(events.iter().any(said) && !stage.project.path().join("note.txt").exists(), "{events:?}");
    stage.model.push(Reply::text("Written."));
    let terminal = open(&stage, &[&["--resume", id.as_str()], ASKS].concat(), &[]);
    wait_for_question(&terminal, "note.txt");
    assert_eq!(stage.asked().len(), 1, "to ask again costs nothing");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Written.").unwrap();
    assert_eq!(stage.read("note.txt"), "plums\n");
    assert_eq!(leave(terminal), 0);
}

/// AGENT-267: the same for a program that was killed, with a question of the model itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_outlives_a_program_that_is_killed() {
    let stage = Stage::new([]).await;
    let ask = json!({"questions": [{"question": "Plums or pears?", "options": [{"label": "Plums"}, {"label": "Pears"}]}]});
    stage.model.push(Reply::tool_calls(&[("q", "AskUserQuestion", ask)]));
    let id = "0198f0a0-0000-7000-8000-000000000003";
    let mut terminal = open(&stage, &[&["--session-id", id], ASKS].concat(), &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "Buy fruit");
    wait_for_question(&terminal, "Plums or pears?");
    let process = terminal.process_id().unwrap().to_string();
    assert!(std::process::Command::new("kill").args(["-9", &process]).status().unwrap().success());
    terminal.wait_for_exit().unwrap();
    drop(terminal);

    stage.model.push(Reply::text("Pears it is."));
    let terminal = open(&stage, &[&["--resume", id], ASKS].concat(), &[]);
    wait_for_question(&terminal, "Plums or pears?");
    assert_eq!(stage.asked().len(), 1);
    terminal.type_text("2").unwrap();
    terminal.wait_for("Pears it is.").unwrap();
    let sent = &stage.asked()[1]["messages"];
    let result = sent.as_array().unwrap().last().unwrap();
    assert_eq!(result["tool_call_id"], "q", "{result}");
    assert!(result.to_string().contains("Pears"), "{result}");
    assert_eq!(leave(terminal), 0);
}

/// The system tells a person who isn't looking: where something waits, and no more than that. Not
/// when they switched it off.
// On macOS the system's own program does it, by its full path.
#[cfg(not(target_os = "macos"))]
#[tokio::test(flavor = "multi_thread")]
async fn the_person_hears_of_a_question_and_of_the_end() {
    use std::os::unix::fs::PermissionsExt;
    for (settings, words) in [
        ("{}", &["a question waits for you.", "the work is done."][..]),
        (r#"{"screen": {"notify": "off"}}"#, &[]),
    ] {
        let stage = Stage::new([write("note.txt"), Reply::text("Written.")]).await;
        let programs = stage.home.path().join("programs");
        std::fs::create_dir(&programs).unwrap();
        let heard = stage.home.path().join("heard");
        let program = format!("#!/bin/sh\necho \"$*\" >> '{}'\n", heard.display());
        std::fs::write(programs.join("notify-send"), program).unwrap();
        let may_run = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(programs.join("notify-send"), may_run).unwrap();
        // What shows it reads markup.
        let folder = stage.project.path().join("plums <b> & more");
        std::fs::create_dir(&folder).unwrap();
        let path = format!("{}:{}", programs.display(), std::env::var("PATH").unwrap());
        let mut command = stage.command(&[
            "--background",
            "--max-time",
            "90s",
            "--permission-mode",
            "default",
            "--settings",
            settings,
            "Write a note",
        ]);
        command.env("PATH", path).current_dir(&folder);
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let id = ended.stdout.trim().to_owned();
        let is_asked = || recorded(&stage, &id).iter().any(|event| event["type"] == "permission_requested");
        eventually(is_asked).await;
        let heard = || std::fs::read_to_string(&heard).unwrap_or_default();
        eventually(|| heard().lines().count() >= words.len().min(1)).await;
        let screen = open(&stage, &["--resume", &id], &[]);
        wait_for_question(&screen, "note.txt");
        screen.press(Key::Enter).unwrap();
        screen.wait_for("Written.").unwrap();
        assert_eq!(leave(screen), 0);
        until_over(&stage).await;
        eventually(|| heard().lines().count() >= words.len()).await;
        let heard = heard();
        assert_eq!(heard.lines().count(), words.len(), "{heard}");
        for (line, words) in heard.lines().zip(words) {
            assert!(
                line.contains(&format!("plums &lt;b&gt; &amp; more: {words}")) && !line.contains("note"),
                "{line}"
            );
        }
    }
}

/// A command that cuts itself loose from its session looks like any other program of the person, and could say
/// yes to what another session asks. So only the person lets one in: no rule, no hook and no mode does.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_person_lets_a_command_into_another_session() {
    let stage = Stage::new([write("note.txt")]).await;
    let id = start(&stage, "Write a note", ASKS).await;
    stage.until_asked(1).await;
    let hook = json!({"hookSpecificOutput": {"decision": {"behavior": "allow"}}});
    let hook = json!([{"hooks": [{"type": "command", "command": format!("echo '{hook}'")}]}]);
    let settings = json!({"sandbox": {"enabled": false}, "hooks": {"PermissionRequest": hook}}).to_string();
    let program = env!("CARGO_BIN_EXE_blinkcode");
    let lines = [
        format!("setsid {program} --resume {id}"),
        format!("script -qc '{program} --resume {id}' /dev/null"),
        format!("sh -c 'setsid {program} --continue &'"),
    ];
    for mode in ["default", "bypass"] {
        for line in &lines {
            stage.model.push(Reply::tool_calls(&[("b", "Bash", json!({ "command": line }))]));
            stage.model.push(Reply::text("Done."));
            let more = ["--settings", &settings, "--allowed-tools", "Bash", "--permission-mode", mode];
            let ended = stage.run(&[&["-p", "Go in"], &more[..]].concat()).await;
            assert_eq!(ended.code, Some(0), "{}", ended.stderr);
            let result = last_text(stage.asked().last().unwrap());
            assert!(result.contains("goes into a session of yours"), "{mode}, {line}: {result}");
        }
    }
    assert!(!stage.project.path().join("note.txt").exists(), "nobody has said yes");
    stage.model.push(Reply::text("Written."));
    let terminal = open(&stage, &["--resume", id.as_str()], &[]);
    wait_for_question(&terminal, "note.txt");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Written.").unwrap();
    assert_eq!(stage.read("note.txt"), "plums\n");
    leave(terminal);
}

/// Knocks at the door of a session and says what it hears.
const LOOK: &str = "import glob, os, socket\n\
                    door = socket.socket(socket.AF_UNIX)\n\
                    door.connect((glob.glob(os.environ['HOME'] + '/blinkcode/data/run/*') or ['/nobody'])[0])\n\
                    print(door.makefile().readline())";

/// An update puts another program in the place of the one that runs, and the next one deletes that. Commands of the
/// session still don't get in.
#[tokio::test]
async fn after_an_update_no_command_of_a_session_can_connect() {
    let gate = Arc::new(Barrier::new(2));
    let knock = Reply::tool_calls(&[("b", "Bash", json!({"command": "python3 look.py"}))]);
    let stage = Stage::new([knock.waits_at(&gate), Reply::text("Done.")]).await;
    stage.write("look.py", LOOK);
    let programs = stage.home.path().join("programs");
    std::fs::create_dir(&programs).unwrap();
    let (program, kept) = (programs.join("blinkcode"), programs.join("before-0.1.2"));
    std::fs::copy(env!("CARGO_BIN_EXE_blinkcode"), &program).unwrap();
    let settings = r#"{"sandbox": {"enabled": false}}"#;
    let options = ["--settings", settings, "--allowed-tools", "Bash", "--permission-mode", "default"];
    let like =
        stage.command(&[&["--background", "--max-time", "90s"], &options[..], &["--", "Look"]].concat());
    let mut command = tokio::process::Command::new(&program);
    command.args(like.as_std().get_args()).current_dir(stage.project.path()).env_clear();
    command.envs(like.as_std().get_envs().filter_map(|(name, value)| Some((name, value?))));
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    stage.until_asked(1).await;
    std::fs::rename(&program, &kept).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_blinkcode"), &program).unwrap();
    std::fs::remove_file(&kept).unwrap();
    gate.wait().await;
    until_over(&stage).await;
    let result = last_text(&stage.asked()[1]);
    assert!(result.contains("can't connect to a session"), "{result}");
}

/// Whoever is connected can say yes to everything. So no command of a session gets in: in the
/// sandbox it doesn't see the socket, and outside it is refused.
#[tokio::test]
async fn no_command_of_a_session_can_connect() {
    for (settings, words) in [
        ("{}", "No such file or directory"),
        (r#"{"sandbox": {"enabled": false}}"#, "can't connect to a session"),
    ] {
        let stage = Stage::new([]).await;
        stage.write("look.py", LOOK);
        stage.model.push(Reply::tool_calls(&[("b", "Bash", json!({"command": "python3 look.py"}))]));
        stage.model.push(Reply::text("Done."));
        let more = ["--settings", settings, "--allowed-tools", "Bash", "--permission-mode", "default"];
        start(&stage, "Look", &more).await;
        until_over(&stage).await;
        let result = last_text(&stage.asked()[1]);
        assert!(result.contains(words), "{settings}: {result}");
    }
}

/// The task stands in no list of processes. What it may cost and how long it may take is said.
#[tokio::test]
async fn the_task_is_nobody_elses_business_and_the_limits_are_said_first() {
    let never = Arc::new(Barrier::new(100));
    let stage = Stage::new([Reply::text("never").waits_at(&never)]).await;
    let task = "Count the plums in the cellar";
    let ended = stage.run(&["--background", "--max-time", "90s", "--max-budget-usd", "2.5", task]).await;
    assert!(ended.stderr.contains("for $2.50 and 90 s of work at most"), "{}", ended.stderr);
    stage.until_asked(1).await;
    let all = std::process::Command::new("ps").args(["-A", "-ww", "-o", "args="]).output().unwrap();
    let all = String::from_utf8_lossy(&all.stdout).into_owned();
    assert!(all.contains("background-session") && !all.contains("plums in the cellar"), "{all}");
    let id = ended.stdout.trim().to_owned();
    let events = recorded(&stage, &id);
    assert!(events.iter().any(|event| event.to_string().contains(task)), "the session has it");

    // The system can end it like any other program, and it ends in order.
    let ps = std::process::Command::new("ps").args(["-A", "-o", "pid=,args="]).output().unwrap();
    let ps = String::from_utf8_lossy(&ps.stdout).into_owned();
    let ours: Vec<&str> = ps.lines().filter(|line| line.contains("background-session")).collect();
    assert!(!ours.is_empty());
    let door = doors(&stage).pop().unwrap();
    let mut other = tokio::net::UnixStream::connect(&door).await.unwrap();
    let hello = format!(
        "{}\n{}\n{}\n",
        json!({"type": "hello", "version": 1}),
        json!({"type": "attach", "session": "a", "id": id}),
        json!({"type": "send", "session": "a", "command": {"type": "interrupt"}})
    );
    tokio::io::AsyncWriteExt::write_all(&mut other, hello.as_bytes()).await.unwrap();
    drop(other);
    until_over(&stage).await;
}

/// What is wrong is said where the person is, with the exit code that says it, and nothing runs.
#[tokio::test]
async fn one_that_can_not_start_says_why() {
    let stage = Stage::new([]).await;
    let mut command = stage.command(&["--background", "Write a note"]);
    command.env_remove("BLINK_API_KEY");
    let ended = stage.end(command, None).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(3), ""), "{}", ended.stderr);
    assert!(ended.stderr.contains("sign in") || ended.stderr.contains("login"), "{}", ended.stderr);
    for (args, words) in [
        (&["--background"][..], "put it after --background"),
        (&["--background", "-p", "go"], "cannot be used with"),
        (&["background-session"], "is for Blink Code itself"),
        (&["--background", "go", "--resume", "nobody-knows-it"], "nobody-knows-it"),
    ] {
        let ended = stage.run(args).await;
        assert_eq!((ended.code, ended.stdout.as_str()), (Some(2), ""), "{args:?}: {}", ended.stderr);
        assert!(ended.stderr.contains(words), "{args:?}: {}", ended.stderr);
    }
    assert!(doors(&stage).is_empty() && stage.asked().is_empty());
}
