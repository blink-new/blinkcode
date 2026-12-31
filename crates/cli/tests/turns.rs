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
            let pushed = last_text(&stage.asked()[2]);
            assert!(pushed.contains("open items: Test it"));
            assert!(pushed.contains("Do nothing that the person didn't ask for"), "{pushed}");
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
    assert!(ended.stderr.contains("(1 of 26)") && ended.stderr.contains("(2 of 26)"), "{}", ended.stderr);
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
    assert!(last_text(&asked[2]).contains("nothing is changed while a plan is made. Show your plan"));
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
    let settings = r#"{"review": {"when": "always"}}"#;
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

/// MODEL-123: marks that end a call or a thought somewhere else are text in a file, also when they
/// arrive in small pieces.
#[tokio::test]
async fn marks_of_models_in_a_file_arrive_whole() {
    let stage = Stage::new([]).await;
    let content =
        "a </think> b\n</parameter>\n</invoke></tool_call>\n<｜DSML｜ calls>\n<|tool_calls_section_end|>\n";
    let write = json!({"file_path": "marks.txt", "content": content});
    stage.model.push(Reply::tool_calls(&[("w", "Write", write)]).split_every(3));
    stage.model.push(Reply::text("Written."));
    let ended = stage.run(&["-p", "Write the marks", "--permission-mode", "bypass"]).await;
    assert_eq!(ended.stdout, "Written.\n", "{}", ended.stderr);
    assert_eq!(stage.read("marks.txt"), content);
}

/// MODEL-160: a file that a provider refuses to read blocks neither this turn nor the session when
/// it goes on in another program.
#[tokio::test]
async fn what_a_provider_refuses_to_read_blocks_no_later_turn() {
    let stage = Stage::new([]).await;
    stage.write("exploit.log", "x31xc0 shell code");
    stage.write("notes.txt", "seven plums");
    // This model gives every call the same id, and only the refused result goes.
    stage.model.push(read_call(&stage, "c1", "notes.txt"));
    let no = json!({"error": {"code": "CONTENT_POLICY_BLOCKED", "message": "This content was blocked."}});
    stage.model.push(read_call(&stage, "c1", "exploit.log"));
    stage.model.push(Reply::error(403, no));
    stage.model.push(Reply::text("I can't read that log."));
    let first = stage.run(&["-p", "Read the log", "--output-format", "json"]).await.result();
    assert_eq!(first["result"], "I can't read that log.", "{first}");
    let id = first["session_id"].as_str().unwrap();
    stage.model.push(Reply::text("Still here."));
    let second = stage.run(&["-p", "And now?", "--resume", id]).await;
    assert_eq!(second.stdout, "Still here.\n", "{}", second.stderr);
    let asked = stage.asked();
    let have =
        |words: &str| asked.iter().map(|request| request.to_string().contains(words)).collect::<Vec<_>>();
    assert_eq!(have("shell code"), [false, false, true, false, false]);
    assert_eq!(have("seven plums"), [false, true, true, true, true]);
}

/// F-0225: nothing is asked of a model for it, and the parts add up.
#[tokio::test]
async fn the_person_sees_what_fills_the_context() {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 60_000)]);
    stage.write("AGENTS.md", &"Name every function after what it gives back. ".repeat(900));
    stage.write("long.txt", &"one more line of the log that nobody reads twice\n".repeat(1_500));
    stage.model.push(read_call(&stage, "c1", "long.txt"));
    stage.model.push(Reply::text("Read."));
    let first = stage.run(&["-p", "Read the log", "--output-format", "json"]).await;
    let id = first.result()["session_id"].as_str().unwrap().to_owned();
    let ended = stage.run(&["-p", "/context", "--resume", &id, "--output-format", "stream-json"]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(0), 2), "{}", ended.stderr);
    let shown = ended.lines().into_iter().find(|line| line["type"] == "context").unwrap();
    let report = &shown["report"];
    let parts = report["parts"].as_array().unwrap();
    let sum: u64 = parts.iter().map(|part| part["tokens"].as_u64().unwrap()).sum();
    assert_eq!((sum, &report["window"]), (report["used"].as_u64().unwrap(), &json!(60_000)));
    let has = |kind: &str, name: &str| {
        parts.iter().any(|part| part["kind"] == kind && part["name"].as_str().unwrap().contains(name))
    };
    assert!(has("instructions", "AGENTS.md") && has("tool", "Read") && has("program", ""), "{report}");
    assert!(has("result", "long.txt") && has("prompts", ""), "{report}");
    let advice = report["advice"].to_string();
    assert!(advice.contains("Keep in ") && advice.contains("AGENTS.md"), "{advice}");
    assert!(advice.contains("`/compact` makes about 1"), "{advice}");
    let text = stage.run(&["-p", "/context", "--resume", &id]).await.stdout;
    assert!(text.contains("of 60,000 tokens are used") && text.contains("AGENTS.md"), "{text}");
}

/// F-0239: the work goes on meanwhile, and its next request knows nothing of the question.
#[tokio::test]
async fn a_question_beside_the_work_leaves_no_trace_in_it() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one");
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    stage.model.push(Reply::text("It is a shop."));
    talk.say(&said("What is this project?")).await;
    talk.until("result").await;
    stage.model.answer_to("What did I ask first?", Reply::text("What this project is."));
    // The work doesn't end before the question was answered.
    stage.model.push(Reply::text("working ").with_pause(std::time::Duration::from_secs(600)));
    talk.say(&said("Work on it")).await;
    stage.until_asked(2).await;
    talk.say(r#"{"type":"beside","question":"What did I ask first?"}"#).await;
    let beside = talk.until("beside").await;
    assert_eq!(beside["answer"], "What this project is.");
    talk.say(r#"{"type":"interrupt"}"#).await;
    talk.until("result").await;
    stage.model.push(Reply::text("Done."));
    talk.say(&said("Go on")).await;
    talk.until("result").await;
    talk.finish().await;
    ended(child).await;
    let asked = stage.asked();
    assert!(asked[2]["messages"].to_string().contains("It is a shop."), "it knows the conversation");
    assert!(!asked[3]["messages"].to_string().contains("ask first"), "{}", asked[3]["messages"]);
}
