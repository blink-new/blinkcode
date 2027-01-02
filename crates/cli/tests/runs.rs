//! Starting the program and running it without the screen, feature by feature of
//! `docs/parity/cli.md`.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::path::{Path, PathBuf};

use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use support::{person::*, *};

/// Longer than any test.
const NEVER: std::time::Duration = std::time::Duration::from_secs(3_600);

fn refusal(status: u16, code: &str) -> Reply {
    Reply::error(status, json!({"error": {"code": code, "message": "No."}}))
}

/// An answer with what the provider says it took and cost.
fn answer(text: &str, usage: Value) -> Reply {
    let chunk = |delta: Value, reason: Value| json!({"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]});
    Reply::chunks(vec![
        chunk(json!({"content": text}), Value::Null),
        chunk(json!({}), json!("stop")),
        json!({"choices": [], "usage": usage}),
    ])
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let paths = entries.map(|entry| entry.unwrap().path());
    paths.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}

/// F-0020: also with a home that can't be written and a proxy that would see every request.
#[tokio::test]
async fn version_and_help_need_nothing() {
    let proxy = FakeModel::start([]).await.unwrap();
    for (flag, says) in [("--version", env!("CARGO_PKG_VERSION")), ("--help", "Usage: blinkcode")] {
        let home = tempfile::tempdir().unwrap();
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_blinkcode"));
        command.arg(flag).current_dir(home.path()).env_clear();
        command.env("HOME", home.path().join("not-there")).env("ALL_PROXY", proxy.url());
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert!(String::from_utf8(output.stdout).unwrap().contains(says));
        assert_eq!((output.stderr.len(), files(home.path()).len()), (0, 0));
    }
    assert!(proxy.requests().is_empty());
}

/// F-0026
#[tokio::test]
async fn settings_for_one_run_beat_mine_and_the_projects_but_not_the_companys() {
    let stage = Stage::new((0..2).map(|_| Reply::text("ok"))).await;
    let mine = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
    std::fs::write(mine, r#"{"model": "mine/model"}"#).unwrap();
    stage.write(".blinkcode/settings.json", r#"{"model": "project/model"}"#);
    stage.write("ci.json", r#"{"model": "ci/model"}"#);
    let company = stage.home.path().join("company");
    std::fs::create_dir(&company).unwrap();
    std::fs::write(company.join("managed.json"), r#"{"policy": {"deniedModels": ["forbidden/*"]}}"#).unwrap();
    let run = async |settings: &str| {
        let mut command = stage.command(&["-p", "go", "--trust", "--settings", settings]);
        command.env_remove("BLINKCODE_MODEL").env("BLINKCODE_POLICY", &company);
        stage.end(command, None).await
    };
    assert_eq!(run("ci.json").await.code, Some(0));
    assert_eq!(run(r#"{"model": "inline/model"}"#).await.code, Some(0));
    let refused = run(r#"{"model": "forbidden/model", "policy": {"deniedModels": []}}"#).await;
    assert_eq!(refused.code, Some(2));
    assert!(refused.stderr.contains("forbidden/model is refused by your company"), "{}", refused.stderr);
    let models: Vec<Value> = stage.asked().into_iter().map(|request| request["model"].clone()).collect();
    assert_eq!(models, ["ci/model", "inline/model"]);
}

/// F-0033
#[tokio::test]
async fn the_answer_goes_to_stdout_and_everything_else_to_stderr() {
    let stage = Stage::new([refusal(503, "SERVER_BUSY")]).await;
    let path = stage.write("a.txt", "one\n");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text("It says one."));
    let ended = stage.run(&["-p", "read it", "--verbose", "--settings", r#"{"modle": 1}"#]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "It says one.\n"));
    for said in ["modle", "Trying again", "Read"] {
        assert!(ended.stderr.contains(said), "{said}: {}", ended.stderr);
    }
}

/// F-0033: a terminal shows an answer as text, whatever script it is in, and a pipe gets every letter as it came.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_is_whole_in_a_terminal_and_in_a_pipe() {
    let answer = "one\rtwo\tthree\nمرحبا 漢字 👩‍👩‍👧 é";
    let stage = Stage::new([Reply::text(answer), Reply::text(answer)]).await;
    assert_eq!(stage.run(&["-p", "go"]).await.stdout, format!("{answer}\n"));
    let mut terminal = open(&stage, &["-p", "go"], &[]);
    terminal.wait_for("two     three").unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    assert!(terminal.screen().contains("one"), "{}", terminal.screen());
    #[cfg(unix)]
    {
        let all = String::from_utf8(terminal.raw_output()).unwrap();
        assert!(all.contains("one\r\ntwo\tthree\r\nمرحبا 漢字 👩‍👩‍👧 é\r\n"), "{all:?}");
    }
}

/// F-0034
#[tokio::test]
async fn a_pipe_is_the_prompt_or_stands_beside_it() {
    let stage = Stage::new([Reply::text("a"), Reply::text("b")]).await;
    stage.run_with_stdin(&["-p", "sum"], "data").await;
    stage.run_with_stdin(&["-p"], "only the pipe").await;
    let asked = stage.asked();
    assert!(last_text(&asked[0]).ends_with("sum\n\n<stdin>\ndata\n</stdin>"));
    assert!(last_text(&asked[1]).ends_with("only the pipe"));
    let mut large = stage.command(&["-p", "sum"]);
    let file = stage.write("large", &"0123456789".repeat(1024 * 1024 + 1));
    large.stdin(std::fs::File::open(file).unwrap());
    let ended = stage.end(large, None).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(2), ""));
    assert!(ended.stderr.contains("More than 10 MB came through stdin"), "{}", ended.stderr);
    assert_eq!(stage.asked().len(), 2, "nothing was sent");
}

/// F-0035, F-0036: each cause has its own number, and what a program reads stays whole.
#[tokio::test]
async fn why_a_run_failed_is_in_the_exit_code_and_in_valid_json() {
    let again = || Reply::tool_calls(&[("c", "TodoWrite", json!({"todos": []}))]);
    // The server never comes to an end, so only the limit can end the run, on any machine.
    let endless = || Reply::text("one two").with_pause(NEVER);
    type Case = (Vec<Reply>, &'static [&'static str], i32, &'static str);
    let cases: Vec<Case> = vec![
        (vec![refusal(401, "invalid_api_key")], &[], 3, "sign_in"),
        (vec![refusal(402, "insufficient_quota")], &[], 4, "payment"),
        (vec![again(), again(), again()], &["--max-turns", "2"], 5, "turn_limit"),
        (vec![again(), again()], &["--max-budget-usd", "0.00001"], 6, "budget_limit"),
        (vec![refusal(403, "CONTENT_POLICY_BLOCKED")], &[], 8, "refused"),
        (vec![endless()], &["--max-time", "1s"], 10, "out_of_time"),
    ];
    let help = stage_help();
    for (replies, more, code, reason) in cases {
        for format in ["text", "json", "stream-json"] {
            let stage = Stage::new(replies.clone()).await;
            let ended = stage.run(&[&["-p", "go", "--output-format", format], more].concat()).await;
            assert_eq!(ended.code, Some(code), "{reason} as {format}: {}", ended.stderr);
            if format == "text" {
                assert_eq!(ended.stdout, "", "{reason}");
                assert!(!ended.stderr.trim().is_empty(), "{reason}");
            } else {
                // `result` reads every line as JSON and wants one result, at the end.
                assert_eq!(ended.result()["reason"], reason);
                assert!(format != "json" || ended.lines().len() == 1);
            }
        }
        assert!(help.contains(&format!("{code} ")), "{code} is in --help");
    }
    let stage = Stage::new([Reply::text("Hi.")]).await;
    assert_eq!(stage.run(&["-p", "go", "--output-format", "text"]).await.stdout, "Hi.\n");
}

fn stage_help() -> String {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_blinkcode")).arg("--help").output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text[text.find("Exit codes of -p").expect("they are documented")..].to_owned()
}

/// F-0035: someone presses Ctrl+C, or the computer shuts down.
#[cfg(unix)]
#[tokio::test]
async fn an_interruption_has_its_own_exit_code() {
    for (signal, code, reason) in [("-INT", 130, "interrupted"), ("-TERM", 143, "terminated")] {
        let stage = Stage::new([Reply::text("one two").with_pause(NEVER)]).await;
        let child = stage.command(&["-p", "go", "--output-format", "json"]).spawn().unwrap();
        let asked = async {
            while stage.asked().is_empty() {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(HANGS, asked).await.unwrap();
        let id = child.id().unwrap().to_string();
        std::process::Command::new("kill").args([signal, &id]).status().unwrap();
        let ended = ended(child).await;
        assert_eq!((ended.code, ended.result()["reason"].as_str()), (Some(code), Some(reason)));
    }
}

/// F-0037: the numbers are the provider's, for each model, and nothing is worked out twice.
#[tokio::test]
async fn one_object_says_what_it_took() {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 200_000), ("other/model", 200_000)]);
    let agent = json!({"poet": {"description": "Writes.", "prompt": "You write.", "model": "other/model"}});
    let task = json!({"description": "part", "prompt": "Write a line.", "subagent_type": "poet"});
    let write = json!({"file_path": stage.project.path().join("x"), "content": "x"});
    stage.model.push(Reply::tool_calls(&[("c1", "Task", task), ("c2", "Write", write)]));
    let of_agent = json!({"prompt_tokens": 50, "completion_tokens": 7, "cost": 0.002});
    stage.model.answer_to("Write a line.", answer("A line.", of_agent));
    let last = json!({"prompt_tokens": 1200, "completion_tokens": 34, "cost": 0.0123,
        "prompt_tokens_details": {"cached_tokens": 1000}, "completion_tokens_details": {"reasoning_tokens": 10}});
    stage.model.push(answer("Done.", last));
    let args =
        ["-p", "go", "--output-format", "json", "--agents", &agent.to_string(), "--session-id", "mine"];
    let args = [&args[..], &["--permission-mode", "default"]].concat();
    let result = stage.run(&args).await.result();
    assert_eq!((&result["result"], &result["session_id"]), (&json!("Done."), &json!("mine")), "{result}");
    assert_eq!(result["num_turns"], 3);
    assert!(result["duration_ms"].as_u64().unwrap() >= result["duration_api_ms"].as_u64().unwrap());
    assert_eq!(result["permission_denials"][0]["tool_name"], "Write");
    let other = &result["modelUsage"]["other/model"];
    assert_eq!((&other["inputTokens"], &other["outputTokens"]), (&json!(50), &json!(7)), "{result}");
    assert_eq!((&other["costUSD"], &other["costIsReported"]), (&json!(0.002), &json!(true)));
    // The first answer of the main model comes from the test kit: 100 tokens in, 10 out, no price.
    let main = &result["modelUsage"][MODEL];
    assert_eq!(
        (&main["inputTokens"], &main["cacheReadInputTokens"]),
        (&json!(300), &json!(1000)),
        "{result}"
    );
    assert_eq!(main["outputTokens"], 44);
    let from_the_list = (100.0 * 1.0 + 10.0 * 5.0) / 1e6;
    let dollars = result["total_cost_usd"].as_f64().unwrap();
    assert!((dollars - (0.002 + 0.0123 + from_the_list)).abs() < 1e-9, "{dollars}");
}

/// F-0069
#[tokio::test]
async fn nothing_is_left_when_nothing_should_be() {
    let stage = Stage::new([]).await;
    let write = json!({"file_path": stage.project.path().join("b.txt"), "content": "hello\n"});
    stage.model.push(Reply::tool_calls(&[("c1", "Write", write)]));
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "go", "--permission-mode", "bypass", "--no-session-persistence"];
    let ended = stage.run(&args).await;
    assert_eq!((ended.code, stage.read("b.txt").as_str()), (Some(0), "hello\n"), "{}", ended.stderr);
    assert_eq!(files(stage.home.path()), Vec::<PathBuf>::new());
}

/// F-0055: a model that never stops gets exactly so many requests.
#[tokio::test]
async fn a_run_has_as_many_model_calls_as_it_may() {
    for most in [1, 3] {
        let again = |at: usize| Reply::tool_calls(&[("c", "Glob", json!({"pattern": format!("*{at}")}))]);
        let stage = Stage::new((0..9).map(again)).await;
        let count = most.to_string();
        let ended = stage.run(&["-p", "go", "--max-turns", &count, "--output-format", "json"]).await;
        assert_eq!((ended.code, stage.asked().len()), (Some(5), most), "{}", ended.stderr);
        assert_eq!(ended.result()["num_turns"], most);
    }
}

/// F-0056: what the server reported, the agent's calls included, never passes the amount.
#[tokio::test]
async fn a_run_never_costs_more_than_it_may() {
    let took = |cost: f64| json!({"prompt_tokens": 100, "completion_tokens": 10, "cost": cost});
    let calls = |name: &str, input: Value| {
        let call = json!([{"index": 0, "id": "c", "type": "function",
            "function": {"name": name, "arguments": input.to_string()}}]);
        Reply::chunks(vec![
            json!({"choices": [{"index": 0, "delta": {"tool_calls": call}, "finish_reason": null}]}),
            json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
            json!({"choices": [], "usage": took(0.02)}),
        ])
    };
    let stage = Stage::new([]).await;
    let task = json!({"description": "part", "prompt": "Write a line.", "subagent_type": "general"});
    stage.model.push(calls("Task", task));
    stage.model.answer_to("Write a line.", answer("A line.", took(0.02)));
    for at in 0..9 {
        stage.model.push(calls("Glob", json!({"pattern": format!("*{at}")})));
    }
    let ended = stage.run(&["-p", "go", "--max-budget-usd", "0.05", "--output-format", "json"]).await;
    let (result, reported) = (ended.result(), stage.asked().len() as f64 * 0.02);
    assert_eq!((ended.code, result["reason"].as_str()), (Some(6), Some("budget_limit")), "{result}");
    assert!(reported <= 0.05 + 1e-9, "{reported} dollars were spent");
    assert!((result["total_cost_usd"].as_f64().unwrap() - reported).abs() < 1e-9, "{result}");
    // Whatever the model does with it: no answer may be longer than the rest pays for, at $5 a million.
    for (at, asked) in stage.asked().iter().enumerate() {
        let most = asked["max_tokens"].as_u64().unwrap_or_else(|| panic!("no end is asked for: {asked}"));
        assert!(0.02 * at as f64 + most as f64 * 5e-6 <= 0.05 + 1e-9, "call {at} may write {most} tokens");
    }
}
