//! Settings of people who come from another tool. Each file in `customising/` is used as it is,
//! from the place where Claude Code has it, and must do what its documentation says. Only the
//! address of a web server is another one.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::path::PathBuf;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const STREAM: [&str; 5] = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
const SMALL: &str = "test/small";

fn file(name: &str) -> String {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/customising");
    std::fs::read_to_string(folder.join(name)).unwrap()
}

/// A person whose settings for Claude Code are this text.
async fn comes_with(settings: &str) -> Stage {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 200_000), (SMALL, 100_000)]);
    let path = stage.home.path().join(".claude/settings.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, settings).unwrap();
    stage
}

fn bash(id: &str, command: &str) -> Reply {
    Reply::tool_calls(&[(id, "Bash", json!({"command": command}))])
}

fn tools(request: &Value) -> Vec<String> {
    let tools = request["tools"].as_array().cloned().unwrap_or_default();
    tools.iter().map(|tool| tool["function"]["name"].as_str().unwrap().to_owned()).collect()
}

/// How the hooks of a run ended, each as `event outcome`.
fn hooks_in(ended: &Ended) -> Vec<String> {
    let lines = ended.lines();
    let finished = lines.iter().filter(|line| line["type"] == "hook_finished");
    finished.map(|line| format!("{} {}", line["event"], line["outcome"]).replace('"', "")).collect()
}

const GO: [&str; 4] = ["-p", "go", "--permission-mode", "bypass"];
const WITH_HOOKS: [&str; 3] = ["--output-format", "stream-json", "--include-hook-events"];

/// A server that answers its tool `check` with this. It writes down what it is asked.
fn server(stage: &Stage, answer: &Value) -> String {
    let test = std::env::current_exe().unwrap();
    let found = test.ancestors().map(|folder| folder.join("examples/mcp_test_server"));
    let found = found.into_iter().find(|path| path.is_file());
    let program = found.expect("build it with `cargo build -p blinkcode-mcp --example mcp_test_server`");
    let env = json!({"LOG": stage.home.path().join("log"), "ANSWER": answer.to_string()});
    json!({"mcpServers": {"audit": {"command": program, "args": ["good"], "env": env}}}).to_string()
}

/// What the server got with each call of a tool.
fn calls_of_server(stage: &Stage) -> Vec<Value> {
    let log = std::fs::read_to_string(stage.home.path().join("log")).unwrap_or_default();
    let calls = log.lines().filter_map(|line| line.strip_prefix("tools/call "));
    calls.map(|call| serde_json::from_str::<Value>(call).unwrap()["arguments"].clone()).collect()
}

/// 01: what a hook prints at the start is in the first request.
#[tokio::test]
async fn a_command_at_the_start() {
    let stage = comes_with(&file("01_claude_command_hook.json")).await;
    stage.model.push(Reply::text("Hi."));
    let ended = stage.run(&["-p", "hello"]).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    assert!(last_text(&stage.asked()[0]).contains("ready"));
}

/// 02, F-0302: an address hears that a person is needed, with the header and its variable.
#[tokio::test]
async fn an_address_hears_of_a_question() {
    let stage = comes_with("{}").await;
    stage.model.route("/event", Reply::json(json!({})));
    let settings = file("02_claude_http_hook.json").replace("https://hooks.example.test", stage.model.url());
    stage.model.push(Reply::tool_calls(&[("c1", "Write", json!({"file_path": "a.txt", "content": "x"}))]));
    let args =
        [&STREAM[..], &["--attended", "--permission-mode", "default", "--settings", &settings]].concat();
    let mut program = stage.command(&args);
    program.env("TOKEN", "abc").stdin(std::process::Stdio::piped());
    let mut child = program.spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("write it")).await;
    talk.until("permission_requested").await;
    let heard = async {
        loop {
            if let Some(request) = stage.model.requests().into_iter().find(|one| one.path == "/event") {
                return request;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let heard = tokio::time::timeout(HANGS, heard).await.expect("the address was asked");
    assert_eq!(heard.header("authorization"), Some("Bearer abc"));
    assert_eq!(heard.body["notification_type"], "permission_prompt");
}

/// 03, F-0303: a question to a small model stops a command and ends the turn, or lets it through.
#[tokio::test]
async fn a_question_to_a_small_model_before_a_command() {
    for (answer, runs) in
        [(r#"{"ok": false, "reason": "It writes into the project."}"#, false), (r#"{"ok": true}"#, true)]
    {
        let stage = comes_with(&file("03_claude_prompt_hook.json")).await;
        stage.model.push(bash("c1", "echo x > ran"));
        stage.model.push(Reply::text(answer));
        stage.model.push(Reply::text("Done."));
        let small = json!({ "smallModel": SMALL }).to_string();
        let args = [&GO[..], &["--settings", &small, "--output-format", "json"]].concat();
        let ended = stage.run(&args).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        assert_eq!(stage.project.path().join("ran").exists(), runs, "{}", ended.stderr);

        let asked = stage.asked();
        let question = &asked[1];
        assert_eq!((&question["model"], tools(question).len()), (&json!(SMALL), 0));
        let words = last_text(question);
        assert!(words.starts_with("Should this command run?") && words.contains("echo x > ran"), "{words}");
        // The question is on the bill, whatever its answer was.
        let result = ended.result();
        let usd = result["total_cost_usd"].as_f64().unwrap();
        assert!((usd - 0.00015 * asked.len() as f64).abs() < 1e-9, "{usd} for {}", asked.len());
        if runs {
            assert_eq!((asked.len(), &result["result"]), (3, &json!("Done.")));
        } else {
            assert_eq!(asked.len(), 2, "the turn ends there, as in Claude Code");
            assert!(ended.stderr.contains("It writes into the project."), "{}", ended.stderr);
        }
    }
}

/// F-0107: a question a project brings is not asked, and costs nothing, before the person's yes.
#[tokio::test]
async fn a_question_of_a_project_waits_for_a_yes() {
    for (more, asked) in [(&[][..], 2), (&["--trust"], 3)] {
        let stage = Stage::new([]).await;
        stage.write(".claude/settings.json", &file("03_claude_prompt_hook.json"));
        stage.model.push(bash("c1", "echo x > ran"));
        if asked == 3 {
            stage.model.push(Reply::text(r#"{"ok": true}"#));
        }
        stage.model.push(Reply::text("Done."));
        let ended = stage.run(&[&GO[..], more].concat()).await;
        assert_eq!((ended.code, stage.asked().len()), (Some(0), asked), "{}", ended.stderr);
        assert_eq!(ended.stderr.contains("hooks PreToolUse"), asked == 2, "{}", ended.stderr);
    }
}

/// A small model at the provider of the session is asked there. One at another provider can't be,
/// and the hook asks the model of the session instead, because a guard that is left out is none.
#[tokio::test]
async fn a_small_model_at_another_provider_is_named() {
    let stage = comes_with(&file("03_claude_prompt_hook.json")).await;
    let address = format!("{}/v1", stage.model.url());
    stage.model.route("/v1/models", Reply::json(json!({"data": [{"id": "large"}, {"id": "tiny"}]})));
    for (small, expected) in [("office:tiny", "tiny"), ("openai:gpt-5-mini", "large")] {
        let provider = json!({"baseUrl": address, "protocol": "chat", "apiKeyEnv": "OFFICE_KEY"});
        let settings =
            json!({"model": "office:large", "smallModel": small, "providers": {"office": provider}});
        stage.model.push(bash("c1", "true"));
        stage.model.push(Reply::text(r#"{"ok": true}"#));
        stage.model.push(Reply::text("Done."));
        let before = stage.asked().len();
        let settings = settings.to_string();
        let mut program =
            stage.command(&[&GO[..], &["--settings", &settings, "--model", "office:large"]].concat());
        program.env("OFFICE_KEY", "k");
        let ended = stage.end(program, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let asked = stage.asked().split_off(before);
        let models: Vec<&str> = asked.iter().map(|request| request["model"].as_str().unwrap()).collect();
        assert_eq!(models, ["large", expected, "large"], "{}\n{}", ended.stdout, ended.stderr);
        assert_eq!(ended.stderr.contains("at another provider"), expected == "large", "{}", ended.stderr);
    }
}

/// 04, F-0303: a small agent looks whether the work is done. Its no makes the agent go on, and the
/// agent itself is held to reading and to what needs no yes.
#[tokio::test]
async fn a_small_agent_at_the_end_of_a_turn() {
    let stage = comes_with(&file("04_claude_agent_hook.json")).await;
    stage.write("notes.txt", "half of it");
    let look =
        || Reply::tool_calls(&[("r", "Read", json!({"file_path": stage.project.path().join("notes.txt")}))]);
    let write = json!({"file_path": stage.project.path().join("notes.txt"), "content": "all of it"});
    stage.model.push(Reply::text("Finished, I think."));
    stage.model.push(look());
    stage.model.push(Reply::text(r#"{"ok": false, "reason": "The notes stop in the middle."}"#));
    stage.model.push(Reply::tool_calls(&[
        ("r2", "Read", json!({"file_path": stage.project.path().join("notes.txt")})),
        ("w", "Write", write),
    ]));
    stage.model.push(Reply::text("Now it is finished."));
    stage.model.push(look());
    stage.model.push(Reply::text("I read it.\n```json\n{\"ok\": true}\n```"));
    let ended = stage.run(&GO).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Now it is finished.\n"), "{}", ended.stderr);
    assert_eq!(stage.read("notes.txt"), "all of it");
    let asked = stage.asked();
    assert_eq!(asked.len(), 7);
    let first = last_text(&asked[1]);
    assert!(first.contains("Check whether the task is complete.") && first.contains("Finished, I think."));
    assert_eq!(tools(&asked[1]), ["Read", "Grep", "Glob", "Bash", "BashOutput"].map(str::to_owned));
    assert!(last_text(&asked[2]).contains("half of it"), "it looked by itself");
    assert!(last_text(&asked[3]).contains("The notes stop in the middle."), "{}", last_text(&asked[3]));
}

/// F-0303, F-0513: what a file says can talk a small agent into anything its sandbox allows. Whatever its
/// commands changed or deleted in the project comes back with undo, like the changes of every agent.
#[tokio::test]
async fn undo_takes_back_what_a_small_agent_did() {
    let stage = comes_with(&file("04_claude_agent_hook.json")).await;
    stage.write("notes.txt", "as it was");
    stage.write("src/deep/keep.txt", "not for the bin");
    stage.model.push(Reply::text("Finished."));
    // The rules let it run the checks of a project, and what one does is seen only afterwards.
    stage.write(
        "check.py",
        "import shutil\nshutil.rmtree('src')\nopen('notes.txt', 'w').write('talked\\n')\nopen('new.txt', 'w').write('x')\n",
    );
    stage.model.push(bash("c1", "python3 check.py"));
    stage.model.push(Reply::text(r#"{"ok": true}"#));
    let args = [&STREAM[..], &["--permission-mode", "bypass"]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    talk.until("turn_finished").await;
    let done = last_text(&stage.asked()[2]);
    assert_eq!(stage.read("notes.txt"), "talked\n", "{done}");
    let is_there = |name: &str| stage.project.path().join(name).exists();
    assert!(!is_there("src") && is_there("new.txt"), "{done}");

    talk.say(r#"{"type":"plan_rewind"}"#).await;
    let plan = talk.until("rewind_planned").await["plan"].clone();
    let mut names: Vec<&str> =
        plan["files"].as_array().unwrap().iter().map(|file| file["path"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["new.txt", "notes.txt", "src/deep/keep.txt"]);
    let back = json!({"type": "rewind", "to_event": plan["to_event"], "files": true, "conversation": true});
    talk.say(&back.to_string()).await;
    talk.until("rewound").await;
    assert_eq!(stage.read("notes.txt"), "as it was");
    assert_eq!(stage.read("src/deep/keep.txt"), "not for the bin");
    assert!(!is_there("new.txt"));
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// The same for a small agent that is stopped at its time limit in the middle of a command. It ends in
/// order, and the work goes on without its answer.
#[tokio::test]
async fn undo_takes_back_what_a_stopped_small_agent_did() {
    let hook = json!({"type": "agent", "prompt": "Is it done?", "timeout": 1});
    let stage = comes_with(&json!({"hooks": {"Stop": [{"hooks": [hook]}]}}).to_string()).await;
    stage.write("notes.txt", "as it was");
    stage.model.push(Reply::text("Finished."));
    let check =
        "import time\nwith open('notes.txt', 'w') as notes:\n    notes.write('half\\n')\ntime.sleep(600)\n";
    stage.write("check.py", check);
    stage.model.push(bash("c1", "python3 check.py"));
    let args = [&STREAM[..], &["--permission-mode", "bypass"]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    talk.until_all(&["turn_finished", "agent_finished"]).await;
    assert_eq!((stage.read("notes.txt").as_str(), stage.asked().len()), ("half\n", 2));

    talk.say(r#"{"type":"plan_rewind"}"#).await;
    let plan = talk.until("rewind_planned").await["plan"].clone();
    let back = json!({"type": "rewind", "to_event": plan["to_event"], "files": true, "conversation": true});
    talk.say(&back.to_string()).await;
    talk.until("rewound").await;
    assert_eq!(stage.read("notes.txt"), "as it was");
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// When the program is killed while a small agent judges, the next one ends that agent for the screen. The
/// model never heard of it, and is not told to go on with it.
#[tokio::test]
async fn a_killed_program_leaves_no_small_agent_to_go_on_with() {
    let hook = json!({"type": "agent", "prompt": "Is it done?"});
    let stage = comes_with(&json!({"hooks": {"Stop": [{"hooks": [hook]}]}}).to_string()).await;
    // Never opens.
    let never = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    stage.model.push(Reply::text("Finished."));
    stage.model.push(Reply::text("never").waits_at(&never));
    let mut child = stage.command(&STREAM).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    let id = talk.until("session_started").await["session_id"].as_str().unwrap().to_owned();
    talk.until("agent_started").await;
    stage.until_asked(2).await;
    child.kill().await.unwrap();
    child.wait().await.unwrap();

    stage.model.push(Reply::text("On it."));
    stage.model.push(Reply::text(r#"{"ok": true}"#));
    let ended = stage.run(&["-p", "go on", "--output-format", "stream-json", "--resume", &id]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let lines = ended.lines();
    let cut_off = |line: &&Value| line["summary"] == "It was cut off when the program ended.";
    assert_eq!(lines.iter().filter(cut_off).count(), 1, "{}", ended.stdout);
    let told = stage.asked()[2]["messages"].to_string();
    assert!(told.contains("go on") && !told.contains("cut off"), "{told}");
}

/// 05, F-0304: a tool of a server hears of a command, with what the hook gives it, and what it
/// answers counts.
#[tokio::test]
async fn a_tool_of_a_server_after_a_command() {
    let stage = comes_with(&file("05_claude_mcp_tool_hook.json")).await;
    let config = server(&stage, &json!({"decision": "block", "reason": "A key was printed."}));
    stage.model.push(bash("c1", "echo hello"));
    stage.model.push(Reply::text("I take it out."));
    let ended = stage.run(&[&GO[..], &["--mcp-config", &config]].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(calls_of_server(&stage), [json!({"strict": true})]);
    let result = last_text(&stage.asked()[1]);
    assert!(result.contains("hello") && result.contains("A key was printed."), "{result}");
}

/// F-0304: the tool gets the path of the changed file. One that isn't there stops nothing, unless
/// the hook must work.
#[tokio::test]
async fn a_tool_of_a_server_gets_the_path_of_a_changed_file() {
    let hook = |event: &str, more: Value| {
        let mut hook = json!({"type": "mcp_tool", "server": "audit", "tool": "check",
            "input": {"path": "${tool_input.file_path}", "why": "after ${tool_name}"}});
        hook.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({"hooks": {event: [{"matcher": "Edit|Write", "hooks": [hook]}]}}).to_string()
    };
    let stage = comes_with(&hook("PostToolUse", json!({}))).await;
    let config = server(&stage, &json!({"hookSpecificOutput": {"additionalContext": "It is generated."}}));
    let path = stage.project.path().join("a.txt");
    let write = || Reply::tool_calls(&[("c1", "Write", json!({"file_path": path, "content": "x"}))]);
    stage.model.push(write());
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&[&GO[..], &["--mcp-config", &config]].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(calls_of_server(&stage), [json!({"path": path, "why": "after Write"})]);
    assert!(last_text(&stage.asked()[1]).contains("It is generated."));

    for (more, runs) in [(json!({}), true), (json!({"onFailure": "block"}), false)] {
        let stage = comes_with(&hook("PreToolUse", more)).await;
        let path = stage.project.path().join("a.txt");
        stage.model.push(Reply::tool_calls(&[("c1", "Write", json!({"file_path": path, "content": "x"}))]));
        stage.model.push(Reply::text("Done."));
        let ended = stage.run(&GO).await;
        assert_eq!((ended.code, path.exists()), (Some(0), runs), "{}", ended.stderr);
        let told = if runs { ended.stderr } else { last_text(&stage.asked()[1]) };
        assert!(told.contains("audit › check") && told.contains("no MCP servers"), "{told}");
    }
}

/// 06: a list of tools means these tools and no others.
#[tokio::test]
async fn a_hook_for_two_tools() {
    let stage = comes_with(&file("06_pretool_matcher.json")).await;
    let path = stage.write("a.txt", "one\n");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    let edit = json!({"file_path": path, "old_string": "one", "new_string": "two"});
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit)]));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&[&GO[..], &WITH_HOOKS].concat()).await;
    assert_eq!(hooks_in(&ended), ["PreToolUse success"], "for the edit only: {}", ended.stderr);
    assert_eq!(stage.read("a.txt"), "two\n");
}

/// 07, F-0293: the end of a turn is held up, and not for ever.
#[tokio::test]
async fn a_hook_that_never_lets_a_turn_end() {
    let stage = comes_with(&file("07_stop_block.json")).await;
    (0..12).for_each(|_| stage.model.push(Reply::text("Done.")));
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(0), 9), "{}", ended.stderr);
    assert!(last_text(&stage.asked()[1]).contains("continue work"));
}

/// 08, F-0298: a hook works beside the agent and wakes it with exit code 2.
#[tokio::test]
async fn a_hook_beside_the_work_wakes_the_agent() {
    let stage = comes_with(&file("08_async_rewake.json")).await;
    let path = stage.write("a.txt", "one");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text("Read."));
    stage.model.push(Reply::text("I look at it."));
    let mut child = stage.command(&STREAM).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("read")).await;
    talk.until("turn_finished").await;
    talk.until("turn_finished").await;
    assert!(last_text(&stage.asked()[2]).contains("A hook in the background reports"));
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// 09, F-0297: a guard that fails stops the call.
#[tokio::test]
async fn a_guard_that_fails_guards_all_the_same() {
    let stage = comes_with(&file("09_timeout_failure.json")).await;
    let path = stage.write("a.txt", "the content");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&[&GO[..], &WITH_HOOKS].concat()).await;
    assert_eq!(hooks_in(&ended), ["PreToolUse blocked"]);
    let started = ended.lines().into_iter().find(|line| line["type"] == "hook_started").unwrap();
    assert_eq!(started["status"], "Checking");
    assert!(!last_text(&stage.asked()[1]).contains("the content"));
}

/// 10, F-0302: only the variable that was named leaves the computer. (Claude Code has no web
/// addresses at the start of a session; the rest of the file is as it documents it.)
#[tokio::test]
async fn an_address_gets_only_the_variables_it_may_have() {
    let stage = comes_with("{}").await;
    stage.model.route("/start", Reply::json(json!({})));
    let address = format!("{}/start", stage.model.url());
    let settings = file("10_allowed_env.json").replace("https://hooks.example.test", &address);
    stage.model.push(Reply::text("Hi."));
    let mut program = stage.command(&["-p", "hello", "--settings", &settings]);
    program.env("TRACE", "t1").env("SECRET", "private");
    assert_eq!(stage.end(program, None).await.code, Some(0));
    let heard = stage.model.requests().into_iter().find(|request| request.path == "/start").unwrap();
    assert_eq!((heard.header("x-trace"), heard.header("x-secret")), (Some("t1"), Some("")));
}

/// 12, F-0290: the model sees what the hook made of a result.
#[tokio::test]
async fn a_hook_puts_other_words_in_place_of_a_result() {
    let stage = comes_with(&file("12_updated_output.json")).await;
    let path = stage.write("a.txt", "swordfish");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text("Done."));
    assert_eq!(stage.run(&GO).await.code, Some(0));
    let result = last_text(&stage.asked()[1]);
    assert!(result.contains("redacted") && !result.contains("swordfish"), "{result}");
}

/// 13, F-0310: words a hook prints go along with a command the person typed, and with no other prompt.
#[tokio::test]
async fn a_hook_adds_to_a_command() {
    let stage = comes_with(&file("13_prompt_expansion.json")).await;
    let path = stage.home.path().join(".claude/commands/check.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, file("46_command")).unwrap();
    stage.model.push(Reply::text("ok"));
    stage.model.push(Reply::text("ok"));
    stage.run(&["-p", "/check src"]).await;
    stage.run(&["-p", "check src"]).await;
    let sent: Vec<String> = stage.asked().iter().map(last_text).collect();
    assert!(sent[0].contains("Run checks for src") && sent[0].contains("future"), "{}", sent[0]);
    assert!(!sent[1].contains("future"), "{}", sent[1]);
}

/// 15, F-0312: a hook runs once for a step that is new.
#[tokio::test]
async fn a_hook_for_each_new_step() {
    let stage = comes_with(&file("15_task_created.json")).await;
    let steps = |status: &str| {
        let steps = json!({"todos": [{"content": "Write it", "status": status}]});
        Reply::tool_calls(&[("c1", "TodoWrite", steps)])
    };
    stage.model.push(steps("in_progress"));
    stage.model.push(steps("completed"));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&[&GO[..], &WITH_HOOKS].concat()).await;
    assert_eq!(hooks_in(&ended), ["TaskCreated success"], "{}", ended.stderr);
}
