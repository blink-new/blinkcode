//! What a script or another program can choose about a run, and hears from it.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const STREAM: [&str; 5] = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];

fn of_kind(lines: &[Value], kind: &str) -> Vec<Value> {
    lines.iter().filter(|line| line["type"] == kind).cloned().collect()
}

fn tools(request: &Value) -> Vec<String> {
    let tools = request["tools"].as_array().cloned().unwrap_or_default();
    tools.iter().map(|tool| tool["function"]["name"].as_str().unwrap().to_owned()).collect()
}

/// F-0021
#[tokio::test]
async fn a_mistyped_command_is_no_prompt() {
    let stage = Stage::new([Reply::text("ok")]).await;
    let ended = stage.run(&["udpate"]).await;
    assert_eq!(ended.code, Some(2));
    assert!(ended.stderr.contains("Try `blinkcode update`"), "{}", ended.stderr);
    let ended = stage.run(&["lgoin", "--with-key"]).await;
    assert!(ended.code == Some(2) && ended.stderr.contains("`blinkcode login`"), "{}", ended.stderr);
    assert!(stage.model.requests().is_empty(), "nothing was sent");
    let ended = stage.run(&["-p", "udpate"]).await;
    assert_eq!((ended.code, last_text(&stage.asked()[0]).ends_with("udpate")), (Some(0), true));
}

/// F-0020: `help` is no prompt. Nobody is signed in, and no request goes out.
#[tokio::test]
async fn help_and_version_are_commands() {
    let stage = Stage::new([]).await;
    let run = async |args: &[&str]| {
        let mut command = stage.command(args);
        command.env_remove("BLINK_API_KEY");
        stage.end(command, None).await
    };
    for (word, option) in [
        (&["help"][..], &["--help"][..]),
        (&["help", "login"], &["login", "--help"]),
        (&["help", "auth", "switch"], &["auth", "switch", "--help"]),
        (&["version"], &["--version"]),
    ] {
        let (word, option) = (run(word).await, run(option).await);
        assert_eq!((word.code, option.code), (Some(0), Some(0)), "{}{}", word.stderr, option.stderr);
        assert!(!word.stdout.is_empty() && word.stdout == option.stdout, "{}", word.stdout);
    }
    let unknown = run(&["help", "nosuchthing"]).await;
    assert!(unknown.code == Some(2) && unknown.stderr.contains("nosuchthing"), "{}", unknown.stderr);
    // The names of other agents.
    let ended = run(&["resume"]).await;
    assert!(ended.code == Some(2) && ended.stderr.contains("`blinkcode --resume`"), "{}", ended.stderr);
    assert!(stage.model.requests().is_empty(), "nothing was sent");
    assert!(std::fs::read_dir(stage.home.path()).unwrap().next().is_none(), "nothing was written");
}

/// F-0022: what the shell asks our script gives the command. The scripts of the others load.
#[cfg(unix)]
#[tokio::test]
async fn a_shell_completes_our_commands() {
    let stage = Stage::new([]).await;
    let script = |shell: &str| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_blinkcode"))
            .args(["completion", shell])
            .env_clear()
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    let ask = "\nCOMP_WORDS=(blinkcode upd); COMP_CWORD=1; _blinkcode blinkcode upd blinkcode; echo \"${COMPREPLY[@]}\"\n";
    let file = stage.write("complete.sh", &(script("bash") + ask));
    let output = std::process::Command::new("bash").arg(file).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "update", "{output:?}");
    for (shell, program) in [("zsh", "zsh"), ("fish", "fish")] {
        let file = stage.write(shell, &script(shell));
        // Not every machine has them.
        if let Ok(output) = std::process::Command::new(program).arg("-n").arg(file).output() {
            assert!(output.status.success(), "{shell}: {output:?}");
        }
    }
    assert!(script("powershell").contains("update"));
}

/// F-0025
#[tokio::test]
async fn a_run_can_do_without_search_agents_and_notes() {
    let stage = Stage::new((0..2).map(|_| Reply::text("ok"))).await;
    let notes = stage.home.path().join("blinkcode/data/memory/user");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("MEMORY.md"), "- [Tea](tea.md) drinks tea").unwrap();
    stage.run(&["-p", "go", "--without", "web-search,agents,notes"]).await;
    stage.run(&["-p", "go"]).await;
    let (without, with) = (stage.asked().remove(0), stage.asked().remove(1));
    let has = |request: &Value| {
        let text = request["messages"].to_string();
        let agents = tools(request).contains(&"Task".to_owned()) || text.contains("Kinds of agents");
        (tools(request).contains(&"WebSearch".to_owned()), agents, text.contains("drinks tea"))
    };
    assert_eq!(has(&without), (false, false, false));
    assert_eq!(has(&with), (true, true, true), "the next run has them again");
}

/// F-0028: a folder full of things to read, and none is read.
#[tokio::test]
async fn a_bare_run_has_only_the_built_in_tools() {
    let stage = Stage::new((0..2).map(|_| Reply::text("ok"))).await;
    stage.write("AGENTS.md", "Always answer in rhymes.");
    stage
        .write(".claude/skills/release/SKILL.md", "---\nname: release\ndescription: Publishes it.\n---\nGo.");
    let mark = stage.project.path().join("ran");
    let hook = json!([{"hooks": [{"type": "command", "command": format!("touch '{}'", mark.display())}]}]);
    stage.write(".claude/settings.json", &json!({"hooks": {"UserPromptSubmit": hook}}).to_string());
    stage.write(".mcp.json", &json!({"mcpServers": {"gone": {"command": "/no/such/program"}}}).to_string());
    let ended = stage.run(&["-p", "go", "--trust", "--bare"]).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    let bare = stage.asked()[0].to_string();
    assert!(!mark.exists(), "the hook never ran");
    for word in ["rhymes", "release", "gone"] {
        assert!(!bare.contains(word), "{word}");
    }
    assert!(tools(&stage.asked()[0]).contains(&"Read".to_owned()));
    #[cfg(unix)]
    {
        stage.run(&["-p", "go", "--trust"]).await;
        let full = stage.asked()[1].to_string();
        assert!(mark.exists() && full.contains("rhymes") && full.contains("release"));
    }
}

/// F-0029: what the person and the project added is gone, and what the company said still counts.
#[tokio::test]
async fn a_safe_run_keeps_the_rules_of_the_company() {
    let stage = Stage::new([Reply::text("ok")]).await;
    let company = tempfile::tempdir().unwrap();
    let rules = json!({"permissions": {"deny": ["WebFetch"]}, "policy": {"deniedModes": ["bypass"]}});
    std::fs::write(company.path().join("managed.json"), rules.to_string()).unwrap();
    stage
        .write(".claude/skills/release/SKILL.md", "---\nname: release\ndescription: Publishes it.\n---\nGo.");
    let run = |args: &[&str]| {
        let mut command = stage.command(args);
        command.env("BLINKCODE_POLICY", company.path());
        stage.end(command, None)
    };
    let ended = run(&["-p", "go", "--trust", "--safe"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let request = stage.asked().remove(0);
    let text = request["messages"].to_string();
    let has = |name: &str| tools(&request).contains(&name.to_owned());
    assert!(has("Bash") && !text.contains("release"), "{text}");
    assert!(has("WebSearch") && !has("WebFetch") && !text.contains("WebFetch"), "{text}");
    let ended = run(&["-p", "go", "--safe", "--permission-mode", "bypass"]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(2), 1), "{}", ended.stderr);
}

/// F-0039, F-0044
#[tokio::test]
async fn the_first_event_lists_what_there_is_and_what_is_broken() {
    let stage = Stage::new([Reply::text("ok")]).await;
    stage
        .write(".claude/skills/release/SKILL.md", "---\nname: release\ndescription: Publishes it.\n---\nGo.");
    stage.write(".claude/agents/critic.md", "---\nname: critic\ndescription: Finds faults.\n---\nFind them.");
    let servers = json!({"gone": {"command": "/no/such/program"}, "odd": {"command": 7}});
    let args =
        ["-p", "go", "--trust", "--output-format", "stream-json", "--mcp-config", &servers.to_string()];
    let ended = stage.run(&args).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let first = ended.lines().remove(0);
    let names = |key: &str| first[key].as_array().unwrap().clone();
    assert!(names("skills").contains(&json!("release")), "{first}");
    assert!(names("agents").contains(&json!("critic")) && names("agents").contains(&json!("explore")));
    assert!(names("mcp_servers").iter().any(|server| server["name"] == "gone"), "{first}");
    assert!(names("problems").iter().any(|problem| problem["message"].as_str().unwrap().contains("command")));
    for key in ["model", "cwd", "permission_mode", "version"] {
        assert!(first[key].is_string(), "{key}: {first}");
    }
}

/// F-0043
#[tokio::test]
async fn a_retry_says_its_number_its_wait_and_its_cause() {
    let busy = Reply::error(529, json!({"error": {"message": "Overloaded"}}));
    let stage = Stage::new([busy, Reply::text("ok")]).await;
    let ended = stage.run(&["-p", "go", "--output-format", "stream-json"]).await;
    let retries = of_kind(&ended.lines(), "retrying");
    assert_eq!(retries.len(), 1, "{}", ended.stdout);
    assert_eq!((&retries[0]["attempt"], &retries[0]["status"]), (&json!(1), &json!(529)));
    assert!(retries[0]["delay_ms"].as_u64().unwrap() > 0 && retries[0]["reason"].is_string());
}

/// F-0048
#[cfg(unix)]
#[tokio::test]
async fn hooks_are_events_only_when_asked_for() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one");
    let hook = json!([{"matcher": "Read", "hooks": [{"type": "command", "command": "exit 3"}]}]);
    let settings = json!({"hooks": {"PreToolUse": hook}}).to_string();
    let args = ["-p", "read", "--output-format", "stream-json", "--settings", &settings];
    for more in [&["--include-hook-events"][..], &[]] {
        stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
        stage.model.push(Reply::text("Done."));
        let lines = stage.run(&[&args[..], more].concat()).await.lines();
        let (started, finished) = (of_kind(&lines, "hook_started"), of_kind(&lines, "hook_finished"));
        if more.is_empty() {
            assert_eq!((started.len(), finished.len()), (0, 0));
        } else {
            assert_eq!((started.len(), &started[0]["event"]), (1, &json!("PreToolUse")));
            assert_eq!((finished.len(), &finished[0]["exit_code"]), (1, &json!(3)));
        }
    }
}

/// F-0051: both lines are there at once, and each still gets a turn and a result of its own.
#[tokio::test]
async fn each_prompt_on_stdin_has_a_result() {
    let stage = Stage::new(["One.", "Two.", "Three."].map(Reply::text)).await;
    let input = [said("first"), said("second")].join("\n");
    let args = [&STREAM[..], &["--replay-user-messages"]].concat();
    let ended = stage.run_with_stdin(&args, &input).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let lines = ended.lines();
    let results = of_kind(&lines, "result");
    let answers: Vec<&str> = results.iter().map(|line| line["result"].as_str().unwrap()).collect();
    assert_eq!(answers, ["One.", "Two."]);
    assert_eq!(results[0]["session_id"], results[1]["session_id"]);
    let heard: Vec<Value> =
        of_kind(&lines, "user").iter().map(|line| line["message"]["content"].clone()).collect();
    assert_eq!(heard, ["first", "second"]);
    assert!(stage.asked()[1]["messages"].to_string().contains("One."), "it is one session");
    let ended = stage.run_with_stdin(&STREAM, &said("third")).await;
    assert!(of_kind(&ended.lines(), "user").is_empty(), "only when asked for");
}

/// F-0052: an interrupt, another mode in between, and a question that a line answers.
#[tokio::test]
async fn another_program_can_steer_a_run() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    stage.model.push(Reply::text("never whole ").with_pause(std::time::Duration::from_secs(600)));
    let write = |id: &str, text: &str| {
        Reply::tool_calls(&[(id, "Write", json!({"file_path": path, "content": text}))])
    };
    stage.model.push(read_call(&path));
    stage.model.push(write("w1", "two\n"));
    stage.model.push(Reply::text("Written."));
    let args = [&STREAM[..], &["--attended", "--permission-mode", "default"]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("think long")).await;
    stage.until_asked(1).await;
    talk.say(r#"{"type":"interrupt"}"#).await;
    assert_eq!(talk.until("turn_finished").await["outcome"], "interrupted");
    talk.say(r#"{"type":"set_permission_mode","mode":"accept-edits"}"#).await;
    talk.until("permission_mode_changed").await;
    talk.say(r#"{"type":"set_permission_mode","mode":"default"}"#).await;
    talk.say(&said("change it")).await;
    let question = talk.until("permission_requested").await;
    assert_eq!((question["call"]["name"].as_str(), stage.read("a.txt").as_str()), (Some("Write"), "one\n"));
    let yes = json!({"type": "permission", "request_id": question["request_id"],
        "decision": {"decision": "allow"}});
    talk.say(&yes.to_string()).await;
    let result = talk.until("result").await;
    assert_eq!((&result["result"], &result["is_error"]), (&json!("Written."), &json!(false)));
    assert_eq!(stage.read("a.txt"), "two\n");
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

fn read_call(path: &std::path::Path) -> Reply {
    Reply::tool_calls(&[("r1", "Read", json!({"file_path": path}))])
}

/// A question whose reader has gone away ends the run and doesn't wait for ever.
#[tokio::test]
async fn a_question_nobody_can_answer_ends_the_run() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    stage.model.push(read_call(&path));
    stage.model.push(Reply::tool_calls(&[("w", "Write", json!({"file_path": path, "content": "two"}))]));
    let args = [&STREAM[..], &["--attended", "--permission-mode", "default"]].concat();
    let ended = stage.run_with_stdin(&args, &said("change it")).await;
    let result = ended.lines().pop().unwrap();
    assert_eq!((ended.code, stage.read("a.txt").as_str()), (Some(1), "one\n"), "{}", ended.stdout);
    assert!(result["error"]["message"].as_str().unwrap().contains("Nobody is left"), "{result}");
}

/// F-0210
#[tokio::test]
async fn what_nobody_can_see_does_not_reach_the_model() {
    let stage = Stage::new([Reply::text("ok")]).await;
    let ended = stage.run(&["-p", "Fix\u{200b} the\u{e0041}\u{e0042} tests"]).await;
    assert!(last_text(&stage.asked()[0]).ends_with("Fix the tests"));
    assert!(ended.stderr.contains("3 characters that nobody can see"), "{}", ended.stderr);
}

/// F-0040, F-0045: a refused call is an event with its reason, and is in the result again.
#[tokio::test]
async fn calls_and_refusals_are_events_that_name_each_other() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one");
    // Outside the sandbox it needs a yes, and nobody is there to give it.
    let bash = ("c2", "Bash", json!({"command": "rm a.txt", "unconfined_reason": "I want to"}));
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path})), bash]));
    stage.model.push(Reply::text("Done."));
    let lines = stage.run(&["-p", "go", "--output-format", "stream-json"]).await.lines();
    let place = |kind: &str| lines.iter().position(|line| line["type"] == kind).unwrap();
    let (started, finished) = (&lines[place("tool_started")], &lines[place("tool_finished")]);
    assert_eq!((&started["call"]["id"], &finished["result"]["call_id"]), (&json!("c1"), &json!("c1")));
    assert!(place("turn_started") < place("tool_started") && place("tool_finished") < place("turn_finished"));
    let denied = &lines[place("permission_denied")];
    let again = &lines.last().unwrap()["permission_denials"][0];
    assert_eq!((&denied["call"]["name"], &again["tool_name"]), (&json!("Bash"), &json!("Bash")));
    assert_eq!(denied["reason"], again["reason"]);
}

/// The words can be anybody's, such as the title of an issue: with `-p`, through its pipe, and in a line of a program.
/// The model reads them, and nothing runs, whatever is allowed.
#[tokio::test]
async fn words_that_begin_like_a_command_are_text() {
    let words = "!mkdir made";
    let blocks =
        json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": words}]}});
    let ways: [(&[&str], Option<String>); 4] = [
        (&["-p", words], None),
        (&["-p"], Some(words.to_owned())),
        (&STREAM, Some(format!("{}\n", said(words)))),
        (&STREAM, Some(format!("{blocks}\n"))),
    ];
    for (way, stdin) in ways {
        let stage = Stage::new([Reply::text("ok")]).await;
        let args = [way, &["--permission-mode", "bypass"]].concat();
        let ended = stage.end(stage.command(&args), stdin.as_deref()).await;
        assert_eq!(ended.code, Some(0), "{args:?}: {}", ended.stderr);
        assert!(last_text(&stage.asked()[0]).ends_with(words), "{args:?}");
        assert!(!stage.project.path().join("made").exists(), "{args:?}");
    }
}

/// A command that runs outside the sandbox and asks nobody comes from a person at a screen, never
/// from a line another program wrote.
#[tokio::test]
async fn no_line_runs_a_command_of_the_person() {
    for line in [
        json!({"type": "run_own", "id": "1", "command": "touch made"}),
        json!({"type": "run_own", "id": "1", "line": "touch made"}),
        json!({"type": "RunOwn", "id": "1", "line": "touch made"}),
    ] {
        let stage = Stage::new([Reply::text("ok")]).await;
        let args = [&STREAM[..], &["--permission-mode", "bypass"]].concat();
        let ended = stage.run_with_stdin(&args, &format!("{line}\n{}\n", said("hi"))).await;
        let said = format!("{}{}", ended.stdout, ended.stderr);
        assert!(said.contains("is no command") && !said.contains("own_started"), "{said}");
        assert!(!stage.project.path().join("made").exists());
    }
}
