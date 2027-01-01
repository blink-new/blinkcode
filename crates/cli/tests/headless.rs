//! `blinkcode -p`, as a script uses it: the real program, a scripted model, and what comes out.

mod support;

use std::{process::Stdio, time::Duration};

use tokio::io::AsyncWriteExt;

use blinkcode_models::estimate_tokens;
use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

/// F-0033, CX-041, OC-021
#[tokio::test]
async fn the_answer_is_printed_and_nothing_else() {
    let stage = Stage::new([Reply::text("It is a shop.")]).await;
    let ended = stage.run(&["-p", "What is this?"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "It is a shop.\n"), "{}", ended.stderr);
    assert_eq!(ended.stderr, "");
    let request = &stage.asked()[0];
    assert_eq!(request["model"], MODEL);
    assert_eq!(request["stream"], true);
    let first = &request["messages"][0];
    assert_eq!(first["role"], "system");
    assert!(text_of(first).starts_with("You are Blink Code"));
    let task = last_text(request);
    assert!(task.contains("Working folder: ") && task.contains("Nobody can answer questions"));
    assert!(task.ends_with("What is this?"), "{task}");
}

#[tokio::test]
async fn it_reads_and_edits_real_files() {
    let stage = Stage::new([]).await;
    let path = stage.write("greeting.txt", "hello wrold\n");
    let path = path.to_str().unwrap();
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    let edit = json!({"file_path": path, "old_string": "wrold", "new_string": "world"});
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit)]));
    stage.model.push(Reply::text("Fixed."));
    let args = ["-p", "Fix the typo", "--permission-mode", "bypass", "--output-format", "json"];
    let ended = stage.run(&args).await;
    let result = ended.result();
    assert_eq!(ended.code, Some(0), "{}\n{}", ended.stdout, ended.stderr);
    assert_eq!(stage.read("greeting.txt"), "hello world\n");
    assert_eq!((result["result"].as_str(), result["num_turns"].as_u64()), (Some("Fixed."), Some(3)));
    assert!(last_text(&stage.asked()[1]).contains("hello wrold"));
}

/// F-0037, CC-100
#[tokio::test]
async fn json_output_has_the_keys_scripts_look_for() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    // With a limit in dollars the price is looked up before the first call.
    let ended = stage.run(&["-p", "hi", "--output-format", "json", "--max-budget-usd", "1"]).await;
    assert_eq!(ended.stdout.lines().count(), 1);
    let result = ended.result();
    for key in [
        "type",
        "subtype",
        "is_error",
        "result",
        "session_id",
        "total_cost_usd",
        "usage",
        "modelUsage",
        "num_turns",
        "duration_ms",
        "duration_api_ms",
        "permission_denials",
    ] {
        assert!(result.get(key).is_some(), "{key} is missing: {result}");
    }
    assert_eq!((result["subtype"].as_str(), result["is_error"].as_bool()), (Some("success"), Some(false)));
    assert_eq!(result["usage"]["input_tokens"], 100);
    assert_eq!(result["usage"]["output_tokens"], 10);
    assert_eq!(result["total_cost_usd"], 0.00015, "worked out from the price list");
    let of_model = &result["modelUsage"][MODEL];
    assert_eq!((&of_model["inputTokens"], &of_model["outputTokens"]), (&json!(100), &json!(10)));
    assert_eq!((&of_model["costUSD"], &of_model["costIsReported"]), (&json!(0.00015), &json!(false)));
}

/// F-0036, CC-104, MODEL-306, MODEL-308
#[tokio::test]
async fn stream_json_is_one_event_a_line_with_the_result_last() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "two\u{2028}lines\0");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "read", "--output-format", "stream-json"]).await;
    let lines = ended.lines();
    assert_eq!(lines[0]["type"], "init");
    assert_eq!(lines[0]["model"], MODEL);
    assert!(lines[0]["tools"].as_array().unwrap().contains(&json!("Read")));
    assert_eq!(lines[0]["key_source"], "BLINK_API_KEY");
    let kinds: Vec<&str> = lines.iter().map(|line| line["type"].as_str().unwrap()).collect();
    for kind in
        ["session_started", "turn_started", "message_added", "tool_started", "tool_finished", "turn_finished"]
    {
        assert!(kinds.contains(&kind), "no {kind} in {kinds:?}");
    }
    assert!(!kinds.contains(&"text_delta"), "live pieces only when asked for");
    assert_eq!(ended.result()["result"], "Done.");
    assert!(!ended.stdout.contains(KEY));
}

/// F-0042, CC-044
#[tokio::test]
async fn partial_messages_join_to_the_answer() {
    let stage = Stage::new([Reply::text("One two three 银行 four.")]).await;
    let args = ["-p", "hi", "--output-format", "stream-json", "--include-partial-messages"];
    let lines = stage.run(&args).await.lines();
    let joined: String = lines
        .iter()
        .filter(|line| line["type"] == "text_delta")
        .filter_map(|line| line["text"].as_str())
        .collect();
    assert_eq!(joined, "One two three 银行 four.");
}

/// F-0034, CX-042, MODEL-311
#[tokio::test]
async fn a_pipe_brings_the_task_or_adds_to_it() {
    let stage = Stage::new([Reply::text("a"), Reply::text("b"), Reply::text("c")]).await;
    stage.run_with_stdin(&["-p"], "from the pipe").await;
    stage.run_with_stdin(&["-p", "why?"], "ERROR 42\n").await;
    stage.run_with_stdin(&["-p", "-"], "with a dash").await;
    let asked = stage.asked();
    assert!(last_text(&asked[0]).ends_with("from the pipe"));
    assert!(last_text(&asked[1]).ends_with("why?\n\n<stdin>\nERROR 42\n\n</stdin>"));
    assert!(last_text(&asked[2]).ends_with("with a dash"));
    // The program stops reading at its limit, so the pipe may break under us.
    let mut program = stage.command(&["-p", "why?"]).stdin(Stdio::piped()).spawn().unwrap();
    let mut pipe = program.stdin.take().unwrap();
    let flood = tokio::spawn(async move { pipe.write_all(&vec![b'x'; 11 << 20]).await.is_ok() });
    let ended = ended(program).await;
    flood.abort();
    assert_eq!((ended.code, stage.asked().len()), (Some(2), 3), "{}", ended.stderr);
    assert!(ended.stderr.contains("More than 10 MB"), "{}", ended.stderr);
}

/// MODEL-310: cron and parent programs often leave stdin open and never write to it.
#[tokio::test]
async fn a_silent_pipe_does_not_hold_the_run() {
    let stage = Stage::new([Reply::text("Went on.")]).await;
    let mut command = stage.command(&["-p", "go"]);
    let mut child = command.stdin(Stdio::piped()).spawn().unwrap();
    let open = child.stdin.take();
    let ended = ended(child).await;
    drop(open);
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Went on.\n"));
    assert!(ended.stderr.contains("No input on stdin after 3 seconds"));
}

/// F-0035, F-0036, F-0038, MODEL-307, CC-101: every way to fail has its own code and says why.
#[tokio::test]
async fn each_failure_has_its_exit_code() {
    let error = |status, code: &str, message: &str| {
        Reply::error(status, json!({"error": {"code": code, "message": message}}))
    };
    let again = || Reply::tool_calls(&[("c", "TodoWrite", json!({"todos": []}))]);
    let json_output = ["--output-format", "json"];
    type Case<'a> = (Vec<Reply>, Vec<&'a str>, i32, &'a str, &'a str);
    let cases: Vec<Case> = vec![
        (vec![error(401, "invalid_api_key", "Bad key")], vec![], 3, "sign_in", "error_during_execution"),
        (vec![error(402, "insufficient_quota", "No money")], vec![], 4, "payment", "error_during_execution"),
        ((0..5).map(|_| again()).collect(), vec!["--max-turns", "2"], 5, "turn_limit", "error_max_turns"),
        (
            vec![again(), again()],
            vec!["--max-budget-usd", "0.00001"],
            6,
            "budget_limit",
            "error_max_budget_usd",
        ),
        (
            vec![error(403, "CONTENT_POLICY_BLOCKED", "Blocked")],
            vec![],
            8,
            "refused",
            "error_during_execution",
        ),
        (vec![error(400, "invalid_request_error", "Bad")], vec![], 1, "failed", "error_during_execution"),
        // Nobody waits for a day. Everything shorter is waited for, for ten minutes.
        (
            vec![error(503, "SERVER_BUSY", "Busy").with_header("retry-after", "86400")],
            vec![],
            7,
            "unavailable",
            "error_during_execution",
        ),
    ];
    for (replies, extra, code, reason, subtype) in cases {
        let stage = Stage::new(replies).await;
        let args: Vec<&str> = ["-p", "go"].into_iter().chain(json_output).chain(extra).collect();
        let ended = stage.run(&args).await;
        let result = ended.result();
        assert_eq!(ended.code, Some(code), "{reason}: {result}\n{}", ended.stderr);
        assert_eq!((result["reason"].as_str(), result["subtype"].as_str()), (Some(reason), Some(subtype)));
        assert_eq!(
            (result["is_error"].as_bool(), result["exit_code"].as_i64()),
            (Some(true), Some(code.into()))
        );
        assert!(!result["error"]["message"].as_str().unwrap().is_empty());
        assert!(!ended.stdout.contains(KEY) && !ended.stderr.contains(KEY));
        if reason == "turn_limit" {
            assert_eq!(stage.asked().len(), 2, "F-0055: exactly as many requests as were allowed");
        }
    }
}

#[tokio::test]
async fn in_text_a_failure_goes_to_stderr() {
    let stage = Stage::new([Reply::error(
        402,
        json!({"error": {"code": "insufficient_quota", "message": "No money"}}),
    )])
    .await;
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(4), ""));
    assert!(!ended.stderr.trim().is_empty());
}

/// CC-107, MODEL-306
#[tokio::test]
async fn a_busy_provider_is_asked_again() {
    let busy = Reply::error(503, json!({"error": {"code": "SERVER_BUSY", "message": "Busy"}}));
    let stage = Stage::new([busy.clone(), Reply::text("Here.")]).await;
    let ended = stage.run(&["-p", "go", "--output-format", "stream-json"]).await;
    let retries: Vec<Value> = ended.lines().into_iter().filter(|line| line["type"] == "retrying").collect();
    assert_eq!((retries.len(), retries[0]["attempt"].as_u64()), (1, Some(1)));
    assert_eq!(ended.result()["result"], "Here.");
    let stage = Stage::new([busy, Reply::text("Here.")]).await;
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!(ended.stdout, "Here.\n");
    // As many as fit into ten minutes.
    assert!(ended.stderr.contains("(1 of 26)"), "{}", ended.stderr);
}

/// CC-110, CC-117, MODEL-312
#[tokio::test]
async fn what_needs_a_person_is_refused_and_listed() {
    let stage = Stage::new([]).await;
    let path = stage.project.path().join("new.txt");
    stage.model.push(Reply::tool_calls(&[("c1", "Write", json!({"file_path": path, "content": "x"}))]));
    stage.model.push(Reply::text("I could not write it."));
    let ended = stage.run(&["-p", "write", "--output-format", "json", "--permission-mode", "default"]).await;
    let denied = &ended.result()["permission_denials"];
    assert_eq!(ended.code, Some(0));
    assert_eq!(
        (denied[0]["tool_name"].as_str(), denied[0]["tool_input"]["content"].as_str()),
        (Some("Write"), Some("x"))
    );
    assert!(!path.exists());
    assert!(last_text(&stage.asked()[1]).contains("this run can't ask for it"));
}

/// F-0053, CC-048, CC-124, CX-048, MODEL-315
#[tokio::test]
async fn an_answer_is_held_to_a_schema() {
    let schema = r#"{"type":"object","required":["name"],"properties":{"name":{"type":"string"}}}"#;
    let stage = Stage::new([
        Reply::text("It is Ada."),
        Reply::text(r#"{"name": 7}"#),
        Reply::text(r#"{"name": "Ada"}"#),
    ])
    .await;
    let ended = stage.run(&["-p", "who?", "--output-schema", schema, "--output-format", "json"]).await;
    let result = ended.result();
    assert_eq!((ended.code, &result["structured_output"]), (Some(0), &json!({"name": "Ada"})));
    let asked = stage.asked();
    assert!(last_text(&asked[0]).contains("fits this JSON Schema"));
    assert!(last_text(&asked[1]).contains("not one JSON value"));
    assert!(last_text(&asked[2]).contains("does not fit the schema"));

    let stage = Stage::new((0..6).map(|_| Reply::text("no"))).await;
    let ended = stage.run(&["-p", "who?", "--json-schema", schema, "--output-format", "json"]).await;
    assert_eq!((ended.code, ended.result()["reason"].as_str()), (Some(9), Some("schema")));
    assert_eq!(stage.asked().len(), 5);

    let stage = Stage::new([]).await;
    let ended = stage.run(&["-p", "who?", "--output-schema", r#"{"type":"nope"}"#]).await;
    assert_eq!(ended.code, Some(2));
    assert!(stage.asked().is_empty(), "nothing is paid for a wrong schema");
}

/// CC-043, CC-116
#[tokio::test]
async fn a_program_can_drive_it_line_by_line() {
    let stage = Stage::new([Reply::text("One."), Reply::text("Two.")]).await;
    let input = concat!(
        r#"{"type":"prompt","parts":[{"type":"text","text":"first"}]}"#,
        "\n\n",
        r#"{"type":"set_permission_mode","mode":"plan"}"#,
        "\n",
    );
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let ended = stage.run_with_stdin(&args, input).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(
        ended.lines().iter().any(|line| line["type"] == "permission_mode_changed" && line["mode"] == "plan")
    );
    let ended =
        stage.run_with_stdin(&args, r#"{"type":"user","message":{"role":"user","content":"second"}}"#).await;
    assert_eq!(ended.result()["result"], "Two.");
    let ended = stage.run_with_stdin(&args, "not json\n").await;
    assert_eq!((ended.code, ended.result()["reason"].as_str()), (Some(2), Some("usage")));
}

/// F-0058, CC-051, CC-052, CC-034, CC-039, CC-040
#[tokio::test]
async fn options_reach_the_request() {
    let stage = Stage::new((0..3).map(|_| Reply::text("ok"))).await;
    let file = stage.write("extra.md", "From the file.\n");
    let args = [
        "-p",
        "go",
        "--append-system-prompt-file",
        file.to_str().unwrap(),
        "--append-system-prompt",
        "Inline.",
    ];
    stage.run(&args).await;
    stage.run(&["-p", "go", "--system-prompt", "Only this.", "--effort", "low"]).await;
    stage.run(&["-p", "go", "--tools", "Read,Edit", "--disallowed-tools", "Edit"]).await;
    let asked = stage.asked();
    assert!(text_of(&asked[0]["messages"][0]).ends_with("From the file.\n\nInline."));
    assert_eq!(text_of(&asked[1]["messages"][0]), "Only this.");
    assert_eq!(asked[1]["reasoning"]["effort"], "low");
    let tools: Vec<&str> = asked[2]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["function"]["name"].as_str())
        .collect();
    assert_eq!(tools, ["Read"]);

    // GPT models write with another tool, and whoever lets a model write means that one.
    stage.has_models(&[("openai/gpt-6-luna", 200_000)]);
    for (wanted, refused, model, offered) in [
        ("Write,Read", "Bash", "openai/gpt-6-luna", &["Read", "apply_patch"][..]),
        ("Edit,Read", "Bash", "openai/gpt-6-luna", &["Read", "apply_patch"]),
        ("Edit,Read", "Edit", "openai/gpt-6-luna", &["Read"]),
        ("Write,Read", "Bash", MODEL, &["Read", "Write"]),
    ] {
        // Only what was asked counts here, and a refusal is understood in every form.
        stage.model.push(Reply::error(400, json!({"error": {"message": "No."}})));
        let before = stage.model.requests().len();
        stage.run(&["-p", "go", "--tools", wanted, "--disallowed-tools", refused, "--model", model]).await;
        let sent = stage.model.requests().split_off(before);
        let request = sent.iter().find(|request| request.body["tools"].is_array()).unwrap();
        let tools = request.body["tools"].as_array().unwrap().iter();
        let mut names: Vec<&str> =
            tools.filter_map(|tool| tool["function"]["name"].as_str().or(tool["name"].as_str())).collect();
        names.sort_unstable();
        assert_eq!(names, offered, "{wanted} with {model}");
    }
}

/// The project's own words reach the model, once and in front of the first task.
#[tokio::test]
async fn instruction_files_come_first() {
    let stage = Stage::new([Reply::text("ok")]).await;
    stage.write("AGENTS.md", "Always use tabs.\n@docs/style.md\n");
    stage.write("docs/style.md", "Names are short.\n");
    stage.run(&["-p", "go"]).await;
    let request = &stage.asked()[0];
    let task = last_text(request);
    let place = |text: &str| task.find(text).unwrap_or_else(|| panic!("no {text:?} in {task}"));
    assert!(place("Working folder") < place("Always use tabs.") && place("Names are short.") < place("\ngo"));
    assert!(
        !text_of(&request["messages"][0]).contains("tabs"),
        "the system prompt stays the same everywhere"
    );
}

/// F-0070, CC-057, CC-058, CX-051, MODEL-213, MODEL-270
#[tokio::test]
async fn a_session_goes_on_where_it_stopped() {
    let stage = Stage::new(["one", "two", "three", "four"].map(Reply::text)).await;
    let json_output = ["--output-format", "json"];
    let run = async |args: &[&str]| stage.run(&[args, &json_output[..]].concat()).await;
    let first = run(&["-p", "first", "--session-id", "my-session"]).await.result();
    assert_eq!(first["session_id"], "my-session");
    let second = run(&["-p", "second", "--resume", "my-session"]).await.result();
    assert_eq!(second["session_id"], "my-session");
    assert_eq!((first["num_turns"].as_u64(), second["usage"]["output_tokens"].as_u64()), (Some(1), Some(20)));
    let fork = run(&["-p", "third", "--resume", "my-session", "--fork-session"]).await.result();
    assert_ne!(fork["session_id"], "my-session");
    let asked = stage.asked();
    let (one, two) = (asked[0]["messages"].as_array().unwrap(), asked[1]["messages"].as_array().unwrap());
    assert_eq!(one[..], two[..one.len()], "the start of the request is the same, so the cache works");
    assert_eq!(text_of(&two[two.len() - 2]), "one");
    assert_eq!(asked[2]["messages"].as_array().unwrap().len(), two.len() + 2);
    assert_eq!(asked[0]["session_id"], asked[1]["session_id"]);

    let before = stage.asked().len();
    assert_eq!(run(&["-p", "x", "--session-id", "../../etc"]).await.code, Some(2));
    assert_eq!(stage.asked().len(), before, "refused before anything was sent");
    let ended = run(&["-p", "x", "--resume", "no-such-session"]).await;
    assert_eq!(ended.code, Some(2));
    run(&["-p", "fourth", "--no-session-persistence", "--session-id", "nothing-left"]).await;
    let ended = run(&["-p", "x", "--resume", "nothing-left"]).await;
    assert_eq!(ended.code, Some(2), "it left no session behind");
}

/// CC-053, MODEL-305
#[tokio::test]
async fn a_reader_that_leaves_ends_the_run() {
    let long = Reply::text(&"word ".repeat(400)).with_pause(Duration::from_millis(20));
    let stage = Stage::new([long]).await;
    let args = ["-p", "go", "--output-format", "stream-json", "--include-partial-messages"];
    let mut child = stage.command(&args).spawn().unwrap();
    drop(child.stdout.take());
    let ended = ended(child).await;
    assert_eq!(ended.code, Some(141), "{}", ended.stderr);
    assert!(!ended.stderr.contains("panicked"));
}

/// F-0035, MODEL-036
#[tokio::test]
async fn a_run_ends_when_its_time_is_up() {
    let slow = Reply::text(&"word ".repeat(400)).with_pause(Duration::from_millis(100));
    let stage = Stage::new([slow]).await;
    let ended = stage.run(&["-p", "go", "--max-time", "1s", "--output-format", "json"]).await;
    let result = ended.result();
    assert_eq!((ended.code, result["reason"].as_str()), (Some(10), Some("out_of_time")));
    assert!(result["result"].as_str().unwrap().starts_with("word word"), "the words so far are kept");
}

/// F-0035, CC-119, MODEL-308
#[cfg(unix)]
#[tokio::test]
async fn signals_end_a_run_with_one_result() {
    for (signal, code, reason) in [("INT", 130, "interrupted"), ("TERM", 143, "terminated")] {
        let slow = Reply::text(&"word ".repeat(400)).with_pause(Duration::from_millis(50));
        let stage = Stage::new([slow]).await;
        let child = stage.command(&["-p", "go", "--output-format", "json"]).spawn().unwrap();
        let id = child.id().unwrap().to_string();
        let asked = async {
            while stage.asked().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(HANGS, asked).await.unwrap();
        std::process::Command::new("kill").args([&format!("-{signal}"), &id]).status().unwrap();
        let ended = ended(child).await;
        assert_eq!((ended.code, ended.result()["reason"].as_str()), (Some(code), Some(reason)));
    }
}

/// CC-083, CC-123
#[tokio::test]
async fn broken_settings_and_wrong_options_are_said() {
    let stage = Stage::new([Reply::text("ok")]).await;
    std::fs::create_dir_all(stage.home.path().join("blinkcode")).unwrap();
    let ended = stage.run(&["-p", "go", "--settings", r#"{"modle": "x"}"#]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "ok\n"));
    assert!(ended.stderr.contains("modle"), "{}", ended.stderr);
    for args in [
        &["-p", "x", "--effort", "huge"][..],
        &["-p"],
        &["-p", ""],
        &["-p", "x", "--add-dir", "/no/such"],
        &["--nonsense"],
    ] {
        assert_eq!(stage.run(args).await.code, Some(2), "{args:?}");
    }
    let ended = stage.run(&["--version"]).await;
    assert_eq!((ended.code, ended.stdout.starts_with("blinkcode ")), (Some(0), true));
    assert_eq!(stage.asked().len(), 1);
}

#[tokio::test]
async fn without_a_sign_in_it_says_what_to_do() {
    let stage = Stage::new([]).await;
    let mut command = stage.command(&["-p", "go", "--output-format", "json"]);
    command.env_remove("BLINK_API_KEY");
    let ended = stage.end(command, None).await;
    let result = ended.result();
    assert_eq!((ended.code, result["reason"].as_str()), (Some(3), Some("sign_in")));
    assert!(result["error"]["message"].as_str().unwrap().contains("blinkcode login"));
}

/// Council: the end of a run says what was changed, and undo knows it.
#[tokio::test]
async fn the_result_has_a_receipt() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\ntwo\n");
    let new = stage.project.path().join("b.txt");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    let edit = json!({"file_path": path, "old_string": "two", "new_string": "2\n3"});
    let write = json!({"file_path": new, "content": "hello\n"});
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit), ("c3", "Write", write)]));
    stage.model.push(Reply::text("Changed. All tests pass."));
    stage.model.push(Reply::text("I did not run the tests."));
    let args = ["-p", "go", "--permission-mode", "bypass", "--output-format", "json"];
    let result = stage.run(&args).await.result();
    let receipt = &result["receipt"];
    let files = json!({"changed": 1, "created": 1, "deleted": 0, "lines_added": 3, "lines_removed": 1});
    assert_eq!(receipt["files"], files, "{result}");
    assert_eq!((&receipt["checks"], &receipt["unproved"]), (&json!([]), &json!([])));
    assert_eq!(result["result"], "Changed. All tests pass.\n\nI did not run the tests.");
}

/// A model that says it again after it was asked is not believed either.
#[tokio::test]
async fn a_claim_without_a_run_is_shown_as_unproved() {
    let stage = Stage::new([]).await;
    let new = stage.project.path().join("b.txt");
    stage.model.push(Reply::tool_calls(&[("c1", "Write", json!({"file_path": new, "content": "x"}))]));
    stage.model.push(Reply::text("Done. All 12 tests pass."));
    stage.model.push(Reply::text("I am sure: all 12 tests pass."));
    let args = ["-p", "go", "--permission-mode", "bypass", "--output-format", "json"];
    let result = stage.run(&args).await.result();
    assert_eq!(stage.asked().len(), 3, "it was asked once");
    assert!(last_text(&stage.asked()[2]).contains("no command showed that after the last change"));
    assert_eq!(result["receipt"]["checks"], json!([]));
    assert!(result["receipt"]["unproved"][0].as_str().unwrap().contains("all 12 tests pass"), "{result}");
}

/// F-0069
#[tokio::test]
async fn a_run_without_a_session_file_leaves_nothing_behind() {
    let stage = Stage::new([]).await;
    let new = stage.project.path().join("b.txt");
    let write = json!({"file_path": new, "content": "hello\n"});
    stage.model.push(Reply::text("The list of models is kept from here on."));
    stage.run(&["-p", "hi"]).await;
    let data = stage.home.path().join("blinkcode");
    let before = walk(&data);
    stage.model.push(Reply::tool_calls(&[("c1", "Write", write)]));
    stage.model.push(Reply::text("Done."));
    let args =
        ["-p", "go", "--permission-mode", "bypass", "--output-format", "json", "--no-session-persistence"];
    let result = stage.run(&args).await.result();
    assert_eq!((&result["result"], &result["receipt"]["files"]["created"]), (&json!("Done."), &json!(1)));
    assert_eq!(walk(&data), before);
}

/// F-0054
#[tokio::test]
async fn the_answer_goes_to_a_file_too() {
    let stage = Stage::new([Reply::text("One line.\nAnd 银行.")]).await;
    let file = stage.home.path().join("answer.txt");
    let ended = stage.run(&["-p", "go", "-o", file.to_str().unwrap()]).await;
    assert_eq!(ended.stdout, "One line.\nAnd 银行.\n");
    assert_eq!(std::fs::read_to_string(file).unwrap(), ended.stdout.trim_end());
}

/// F-0072: a key in a variable is all that a run in CI needs, and it is written nowhere.
#[tokio::test]
async fn a_key_in_a_variable_is_enough() {
    let stage = Stage::new([Reply::text("ok")]).await;
    assert_eq!(stage.run(&["-p", "go"]).await.code, Some(0));
    for path in walk(stage.home.path()) {
        let content = std::fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&content).contains(KEY), "{}", path.display());
    }
}

/// F-0073: what differs between two folders comes after the start they can share.
#[tokio::test]
async fn the_system_prompt_is_the_same_in_every_folder() {
    let stage = Stage::new([Reply::text("a"), Reply::text("b")]).await;
    stage.write("AGENTS.md", "Use tabs.");
    let other = tempfile::tempdir().unwrap();
    stage.run(&["-p", "go"]).await;
    stage.run(&["-C", other.path().to_str().unwrap(), "-p", "go"]).await;
    let asked = stage.asked();
    assert_eq!(asked[0]["messages"][0], asked[1]["messages"][0]);
    assert_eq!(asked[0]["tools"], asked[1]["tools"]);
    assert_ne!(last_text(&asked[0]), last_text(&asked[1]));
}

/// F-0023, F-0024: a flag counts for one run and changes no file.
#[tokio::test]
async fn a_flag_beats_the_variable_and_the_settings() {
    let stage = Stage::new((0..4).map(|_| Reply::text("ok"))).await;
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    let settings = "{\n  // mine\n  \"model\": \"from/settings\",\n  \"effort\": \"high\",\n}\n";
    std::fs::write(folder.join("settings.json"), settings).unwrap();
    let run = async |args: &[&str], variable: Option<&str>| {
        let mut program = stage.command(args);
        program.env_remove("BLINKCODE_MODEL");
        if let Some(model) = variable {
            program.env("BLINKCODE_MODEL", model);
        }
        let ended = stage.end(program, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    };
    run(&["-p", "go"], None).await;
    run(&["-p", "go"], Some("from/variable")).await;
    run(&["-p", "go", "--model", MODEL], Some("from/variable")).await;
    run(&["-p", "go", "--model", MODEL, "--effort", "low"], None).await;
    let asked = stage.asked();
    let models: Vec<&str> = asked.iter().map(|request| request["model"].as_str().unwrap()).collect();
    assert_eq!(models, ["from/settings", "from/variable", MODEL, MODEL]);
    assert_eq!(
        (&asked[2]["reasoning"]["effort"], &asked[3]["reasoning"]["effort"]),
        (&json!("high"), &json!("low"))
    );
    assert_eq!(std::fs::read_to_string(folder.join("settings.json")).unwrap(), settings);
}

/// F-0067: a broken file could have held a refusal, so nothing runs without a question.
#[tokio::test]
async fn a_broken_settings_file_makes_every_call_a_question() {
    let stage = Stage::new([]).await;
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), r#"{"permissions": {"deny": ["Read"],,}}"#).unwrap();
    let path = stage.write("a.txt", "the content");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text("I may not."));
    let ended = stage.run(&["-p", "read"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "I may not.\n"));
    assert!(ended.stderr.contains("settings.json"), "{}", ended.stderr);
    assert!(!last_text(&stage.asked()[1]).contains("the content"));
}

/// F-0020: these need nothing: no network, no sign-in, no file.
#[tokio::test]
async fn version_and_help_need_nothing() {
    let stage = Stage::new([]).await;
    for arg in ["--version", "--help"] {
        let mut program = stage.command(&[arg]);
        program.env_remove("BLINK_API_KEY").env("BLINK_APIS_URL", "http://127.0.0.1:9");
        let ended = stage.end(program, None).await;
        assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
        assert!(!ended.stdout.is_empty());
    }
    assert!(walk(stage.home.path()).is_empty());
}

fn walk(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let paths = entries.filter_map(|entry| Some(entry.ok()?.path()));
    let mut all: Vec<_> =
        paths.flat_map(|path| if path.is_dir() { walk(&path) } else { vec![path] }).collect();
    all.sort();
    all
}

/// What is sent before the person's first word, with all tools: a list that grew later would cost the
/// whole conversation again. Four letters of their JSON are about one token; our own estimate, made
/// to be on the safe side with words, counts them twice.
#[tokio::test]
async fn the_first_request_is_small() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    stage.run(&["-p", "Hello there"]).await;
    let request = &stage.asked()[0];
    let system = estimate_tokens(&text_of(&request["messages"][0]));
    let opening = estimate_tokens(last_text(request).trim_end_matches("Hello there"));
    let tools: Vec<(String, u64)> = request["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| {
            (tool["function"]["name"].as_str().unwrap().to_owned(), tool.to_string().len() as u64 / 4)
        })
        .collect();
    let all = system + opening + tools.iter().map(|(_, tokens)| tokens).sum::<u64>();
    println!("instructions {system}, opening {opening}, tools {tools:?}: {all}");
    assert!(all <= 2_500, "instructions {system}, opening {opening}, tools {tools:?}: {all}");
}

/// F-0277: the model sees how this project writes its commits, and the line about us, unless it
/// is switched off.
#[tokio::test]
async fn commits_are_written_in_the_way_of_the_project() {
    let stage = Stage::new((0..3).map(|_| Reply::text("Hi."))).await;
    let git = |args: &[&str]| {
        let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
        let mut command = std::process::Command::new("git");
        assert!(command.args(who).args(args).current_dir(stage.project.path()).status().unwrap().success());
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "fix(shop): round prices up", "-m", "A long story."]);
    stage.run(&["-p", "hi"]).await;
    let sent = last_text(&stage.asked()[0]);
    assert!(sent.contains("- fix(shop): round prices up\n") && !sent.contains("A long story"), "{sent}");
    let line = "End commit messages and pull requests with this line: Made with Blink Code";
    assert!(sent.contains(line), "{sent}");
    let run = async |attribution: Value| {
        stage.run(&["-p", "hi", "--settings", &json!({"attribution": attribution}).to_string()]).await;
        last_text(stage.asked().last().unwrap())
    };
    let sent = run(json!({"commit": "Helped-by: a machine", "pullRequest": ""})).await;
    assert!(sent.contains("End commit messages with this line: Helped-by: a machine"), "{sent}");
    assert!(!sent.contains("Made with") && !sent.contains("End pull requests"), "{sent}");
    let sent = run(json!({"commit": "", "pullRequest": ""})).await;
    assert!(sent.contains("round prices up") && !sent.contains("with this line"), "{sent}");
}
