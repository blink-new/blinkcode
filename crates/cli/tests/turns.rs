//! How a turn goes on, ends and is kept, and what happens when a conversation gets long.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::time::{Duration, Instant};

use blinkcode_models::estimate_tokens;
use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

fn read_call(stage: &Stage, id: &str, name: &str) -> Reply {
    Reply::tool_calls(&[(id, "Read", json!({"file_path": stage.project.path().join(name)}))])
}

/// F-0204: an empty answer, an announced step and an open list go on; a question waits.
#[tokio::test]
async fn a_turn_ends_when_the_work_does() {
    let todos = |second: &str| {
        let list = json!({"todos": [
            {"content": "Write it", "status": "completed"},
            {"content": "Test it", "status": second},
        ]});
        Reply::tool_calls(&[("t", "TodoWrite", list)])
    };
    let cases: [(&str, Vec<Reply>, usize); 4] = [
        ("empty", vec![Reply::text(""), Reply::text("Done.")], 2),
        ("announced", vec![Reply::text("Now I will edit the file:"), Reply::text("Done.")], 2),
        (
            "open list",
            vec![todos("in_progress"), Reply::text("Finished."), todos("completed"), Reply::text("Done.")],
            4,
        ),
        ("question", vec![todos("in_progress"), Reply::text("Shall I also test on Windows?")], 2),
    ];
    for (name, replies, requests) in cases {
        let stage = Stage::new(replies).await;
        let ended = stage.run(&["-p", "go"]).await;
        assert_eq!((ended.code, stage.asked().len()), (Some(0), requests), "{name}: {}", ended.stderr);
        if name == "open list" {
            assert!(last_text(&stage.asked()[2]).contains("open items: Test it"));
        }
    }
}

/// F-0205: the third time the model hears that it goes in circles.
#[tokio::test]
async fn the_model_hears_that_it_repeats_itself() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "the same as before");
    for id in ["c1", "c2", "c3"] {
        stage.model.push(read_call(&stage, id, "a.txt"));
    }
    stage.model.push(Reply::text("Done."));
    stage.run(&["-p", "go"]).await;
    let hints: Vec<bool> =
        stage.asked()[1..].iter().map(|request| last_text(request).contains("this is call number")).collect();
    assert_eq!(hints, [false, false, true]);
}

/// F-0394: what was sent once is sent again byte for byte, so a provider reads most from its
/// cache.
#[tokio::test]
async fn the_start_of_every_request_stays_the_same() {
    let stage = Stage::new([]).await;
    for n in 0..19 {
        stage.write(&format!("f{n}.txt"), &format!("content number {n}"));
        stage.model.push(read_call(&stage, &format!("c{n}"), &format!("f{n}.txt")));
    }
    stage.model.push(Reply::text("Done."));
    stage.run(&["-p", "read them"]).await;
    let asked = stage.asked();
    assert_eq!(asked.len(), 20);
    // As a provider sees it: the tools, then the messages.
    let sent = |request: &Value| format!("{}{}", request["tools"], request["messages"]);
    for pair in asked.windows(2) {
        let (before, now) = (sent(&pair[0]), sent(&pair[1]));
        let start = before.trim_end_matches(']');
        assert!(now.starts_with(start), "the start changed");
        let share = start.len() as f64 / now.len() as f64;
        assert!(share > 0.9, "only {share} can come from the cache");
    }
}

/// F-0385: a provider that is overloaded is asked again, no sooner than it wants.
#[tokio::test]
async fn a_failed_request_is_sent_again_after_the_wait_it_asks_for() {
    let busy = || {
        let error = json!({"error": {"type": "overloaded_error", "message": "Overloaded"}});
        Reply::error(529, error).with_header("retry-after", "1")
    };
    let stage = Stage::new([busy(), busy(), Reply::text("Here.")]).await;
    let began = Instant::now();
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Here.\n"), "{}", ended.stderr);
    assert!(began.elapsed() >= Duration::from_secs(2));
    assert!(ended.stderr.contains("(1 of 10)") && ended.stderr.contains("(2 of 10)"), "{}", ended.stderr);
    let asked = stage.asked();
    assert_eq!((asked.len(), &asked[0]), (3, &asked[2]), "the same request each time");
}

/// F-0492: killed in the middle, and everything that was finished is there.
#[tokio::test]
async fn a_killed_program_loses_nothing_that_was_finished() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "a finding");
    stage.model.push(Reply::text("Hello there."));
    stage.model.push(read_call(&stage, "c1", "a.txt"));
    stage.model.push(Reply::text("never whole ").with_pause(Duration::from_secs(5)));
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    let id = talk.until("init").await["session_id"].as_str().unwrap().to_owned();
    talk.say(&said("Good morning")).await;
    talk.until("turn_finished").await;
    talk.say(&said("Read the file")).await;
    talk.until("tool_finished").await;
    // The next request is on its way when the end comes.
    stage.until_asked(3).await;
    child.kill().await.unwrap();

    let sessions = stage.home.path().join("blinkcode");
    let file = find(&sessions, &format!("{id}.jsonl")).expect("the session file is there");
    let text = std::fs::read_to_string(file).unwrap();
    for words in ["Good morning", "Hello there.", "Read the file", "a finding"] {
        assert!(text.contains(words), "{words} is missing");
    }
    stage.model.push(Reply::text("I had read it."));
    let ended = stage.run(&["-p", "Go on", "--resume", &id]).await;
    assert_eq!(ended.stdout, "I had read it.\n", "{}", ended.stderr);
    let sent = stage.asked().last().unwrap().to_string();
    assert!(sent.contains("Good morning") && sent.contains("a finding"));
}

fn find(folder: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find_map(|path| if path.is_dir() { find(&path, name) } else { path.ends_with(name).then_some(path) })
}

/// An answer of about `tokens` that also reads a file.
fn long_step(stage: &Stage, n: u64, tokens: u64) -> Reply {
    let path = stage.project.path().join("a.txt");
    // Not the same words over and over: a model that does that is stopped.
    let thoughts: Vec<String> = (0..tokens / 3).map(|at| format!("thought {}", at * 7 + n)).collect();
    let words = format!("Step {n}. {}", thoughts.join(", "));
    let input = json!({"file_path": path, "offset": n + 1}).to_string();
    let call = json!([{"index": 0, "id": format!("c{n}"), "type": "function",
        "function": {"name": "Read", "arguments": input}}]);
    // Without a count of tokens: one that didn't shrink with the conversation would be a lie.
    Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": {"content": words}}]}),
        json!({"choices": [{"index": 0, "delta": {"tool_calls": call}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
    ])
}

/// F-0220, F-0222, F-0224: a task longer than the window goes on to its end. A summary comes
/// when the settings want it, keeps what they want, and can be read.
#[tokio::test]
async fn a_long_conversation_makes_room_by_itself() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", &"a line\n".repeat(40));
    let steps = 14;
    for n in 0..steps {
        stage.model.push(long_step(&stage, n, 2_400));
    }
    stage.model.push(Reply::text("The task is done."));
    let summary = "The first steps are done; port 8080 is taken.";
    stage.model.answer_to("This conversation is getting too long", Reply::text(summary));
    let settings = json!({
        "models": {MODEL: {"contextWindow": 30_000}},
        "compaction": {"atPercent": 50, "instructions": "Always keep the port numbers."},
    });
    let args = ["-p", "The long task", "--output-format", "stream-json", "--settings", &settings.to_string()];
    let ended = stage.run(&args).await;
    assert_eq!(ended.code, Some(0), "{}", ended.result()["error"]);
    assert_eq!(ended.result()["result"], "The task is done.");
    let (summaries, asked): (Vec<Value>, Vec<Value>) = stage
        .asked()
        .into_iter()
        .partition(|request| last_text(request).contains("This conversation is getting too long"));
    assert_eq!(asked.len() as u64, steps + 1, "no step was lost or done twice");
    assert!(!summaries.is_empty());
    assert!(last_text(&summaries[0]).contains("Always keep the port numbers."));

    // All of it would not have fit. No request held much more than the half that was allowed.
    let size = |request: &Value| estimate_tokens(&request["messages"].to_string());
    let largest = asked.iter().map(size).max().unwrap();
    assert!((9_000..17_000).contains(&largest), "{largest}");
    let steps = asked.windows(2).filter(|pair| size(&pair[1]) > size(&pair[0]));
    let whole: u64 = steps.map(|pair| size(&pair[1]) - size(&pair[0])).sum();
    assert!(whole > 30_000, "{whole} tokens are no long task");
    let last = asked.last().unwrap().to_string();
    assert!(last.contains("The long task") && last.contains("port 8080 is taken"));
    assert!(!last.contains("Step 0."));

    let lines = ended.lines();
    let shown = lines.iter().find(|line| line["type"] == "compacted").unwrap();
    assert_eq!(shown["summary"], summary);
    let id = lines[0]["session_id"].as_str().unwrap();
    let file = find(&stage.home.path().join("blinkcode"), &format!("{id}.jsonl")).unwrap();
    assert!(std::fs::read_to_string(file).unwrap().contains("Step 0."), "the file keeps everything");
}

/// CC-549, CC-568: a run in plan mode changes no file and gives the plan as its answer.
#[tokio::test]
async fn plan_mode_changes_nothing_and_answers_with_the_plan() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one");
    let new = stage.project.path().join("b.txt");
    let plan = "1. Change a.txt.\n2. Add b.txt.";
    stage.model.push(read_call(&stage, "c1", "a.txt"));
    let edit = json!({"file_path": path, "old_string": "one", "new_string": "two"});
    let write = json!({"file_path": new, "content": "x"});
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit), ("c3", "Write", write)]));
    stage.model.push(Reply::tool_calls(&[("c4", "ExitPlanMode", json!({"plan": plan}))]));
    stage.model.push(Reply::text(plan));
    let ended = stage.run(&["-p", "change both", "--permission-mode", "plan"]).await;
    assert_eq!((ended.code, ended.stdout.trim_end()), (Some(0), plan), "{}", ended.stderr);
    assert_eq!((stage.read("a.txt").as_str(), new.exists()), ("one", false));
    let asked = stage.asked();
    assert!(asked[0]["tools"].to_string().contains("ExitPlanMode"));
    assert!(last_text(&asked[2]).contains("Plan mode changes no file"));
}

/// F-0207: a mistake is named by somebody who hasn't seen the work, and repaired before the
/// receipt.
#[tokio::test]
async fn a_change_is_reviewed_once_and_repaired() {
    let stage = Stage::new([]).await;
    let path = stage.write("dates.py", "def days(a, b):\n    return 0\n");
    let edit = |id: &str, old: &str, new: &str| {
        Reply::tool_calls(&[(id, "Edit", json!({"file_path": path, "old_string": old, "new_string": new}))])
    };
    stage.model.push(read_call(&stage, "c1", "dates.py"));
    stage.model.push(edit("c2", "return 0", "return b - a"));
    stage.model.push(Reply::text("days() works."));
    let found =
        "It is negative when a is later.\n\n1. `dates.py:2`: days(3, 1) gives -2.\n\nVERDICT: problems";
    stage.model.answer_to("Check the change against the task.", Reply::text(found));
    stage.model.push(edit("c3", "return b - a", "return abs(b - a)"));
    stage.model.push(Reply::text("days() works in both directions."));
    let settings = r#"{"review": {"auto": true}}"#;
    let args = ["-p", "Count the days between two dates", "--permission-mode", "bypass"];
    let more = ["--output-format", "json", "--settings", settings];
    let ended = stage.run(&[&args[..], &more[..]].concat()).await;
    let result = ended.result();
    assert_eq!(result["result"], "days() works in both directions.", "{}", ended.stderr);
    assert_eq!(stage.read("dates.py"), "def days(a, b):\n    return abs(b - a)\n");
    let review = &result["receipt"]["review"];
    assert_eq!(review["passed"], false, "nobody looked at the repair: {result}");
    assert!(review["summary"].as_str().unwrap().starts_with("It is negative when a is later."));
    let asked = stage.asked();
    let look = asked.iter().map(last_text).find(|text| text.contains("Check the change against")).unwrap();
    assert!(look.contains("Count the days between two dates"));
    assert!(look.contains("-    return 0\n+    return b - a"), "{look}");
    assert!(!look.contains("days() works."));
}

/// F-0389, MODEL-251, MODEL-252, MODEL-253: the next model of the list answers this prompt, and
/// the chosen one is asked again with the next.
#[tokio::test]
async fn another_model_answers_while_the_chosen_one_is_overloaded() {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 200_000), ("test/tiny", 1_000), ("test/spare", 100_000)]);
    let busy = || Reply::error(529, json!({"error": {"message": "Overloaded"}}));
    for reply in [busy(), busy(), busy(), Reply::text("From the spare one."), Reply::text("I am back.")] {
        stage.model.push(reply);
    }
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let spare = ["--fallback-model", "test/tiny,test/spare"];
    let input = [said("first"), said("second")].join("\n");
    let ended = stage.run_with_stdin(&[&args[..], &spare].concat(), &input).await;
    let answers: Vec<Value> = ended.lines().iter().filter(|line| line["type"] == "result").cloned().collect();
    let words: Vec<&str> = answers.iter().map(|line| line["result"].as_str().unwrap()).collect();
    assert_eq!(words, ["From the spare one.", "I am back."], "{}", ended.stderr);
    let asked = stage.asked();
    let models: Vec<&str> = asked.iter().map(|request| request["model"].as_str().unwrap()).collect();
    assert_eq!(models, [MODEL, MODEL, MODEL, "test/spare", MODEL], "one that is too small is passed over");
    assert_eq!(asked[3]["messages"], asked[0]["messages"], "the prompt is there once");
    let said = ended.lines().iter().any(|line| {
        line["type"] == "notice" && line["text"] == "test/spare answers now, until your next prompt."
    });
    assert!(said, "{}", ended.stdout);
    assert!(answers[0]["modelUsage"]["test/spare"].is_object(), "{}", answers[0]);
}

/// F-0389: one that isn't there is asked once, and an agent has the same way out.
#[tokio::test]
async fn an_agent_goes_on_with_another_model_when_its_own_is_gone() {
    let stage = Stage::new([]).await;
    let gone = json!({"error": {"message": "No such model.", "code": "model_not_found"}});
    let agents =
        json!({"old": {"description": "x", "prompt": "You look.", "model": "test/gone"}}).to_string();
    let task = json!({"description": "look", "prompt": "Look around.", "subagent_type": "old"});
    stage.model.push(Reply::tool_calls(&[("c1", "Task", task)]));
    stage.model.push(Reply::error(404, gone));
    stage.model.push(Reply::text("All is well."));
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "go", "--fallback-model", "test/spare", "--agents", &agents];
    let ended = stage.run(&args).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Done.\n"), "{}", ended.stderr);
    let asked = stage.asked();
    let models: Vec<&str> = asked.iter().map(|request| request["model"].as_str().unwrap()).collect();
    assert_eq!(models, [MODEL, "test/gone", "test/spare", MODEL]);
    assert!(last_text(&asked[3]).contains("All is well."));
}
