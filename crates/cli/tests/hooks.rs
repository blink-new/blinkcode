//! Hooks in the format of Claude Code, as shell scripts, through the real program.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::{Key, Reply, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};

/// A hook that keeps what it is told in the home folder, and then does `then`.
fn saving(event: &str, then: &str) -> Value {
    // In one write, because hooks for two calls run at the same time.
    let keep = format!("mkdir -p $HOME/seen; printf '%s\\n' \"$(cat)\" >> $HOME/seen/{event}");
    json!([{"hooks": [{"type": "command", "command": format!("{keep}; {then}")}]}])
}

fn only(event: &str, hook: Value) -> String {
    json!({"hooks": {event: [{"hooks": [hook]}]}}).to_string()
}

fn command(line: &str) -> Value {
    json!({"type": "command", "command": line})
}

fn seen(stage: &Stage, event: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(stage.home.path().join("seen").join(event)).unwrap_or_default();
    text.lines().filter(|line| !line.is_empty()).map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn read_call(stage: &Stage, id: &str, name: &str) -> Reply {
    Reply::tool_calls(&[(id, "Read", json!({"file_path": stage.project.path().join(name)}))])
}

/// F-0288, F-0305, F-0307: one hook for each moment, and each runs as often as it should.
#[tokio::test]
async fn every_moment_has_its_hook() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one");
    let events = [
        "SessionStart",
        "SessionEnd",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "PostToolBatch",
        "SubagentStart",
        "SubagentStop",
        "Stop",
        "PreCompact",
        "PostCompact",
    ];
    let hooks: serde_json::Map<String, Value> =
        events.iter().map(|event| ((*event).to_owned(), saving(event, "true"))).collect();
    let settings = json!({ "hooks": hooks }).to_string();
    let both = [
        ("c1", "Read", json!({"file_path": stage.project.path().join("a.txt")})),
        ("c2", "Read", json!({"file_path": stage.project.path().join("missing.txt")})),
    ];
    stage.model.push(Reply::tool_calls(&both));
    let task = json!({"description": "part", "prompt": "Count.", "subagent_type": "general"});
    stage.model.push(Reply::tool_calls(&[("c3", "Task", task)]));
    stage.model.push(Reply::text("Seven."));
    stage.model.push(Reply::text("Done."));
    let args =
        ["-p", "go", "--output-format", "json", "--permission-mode", "default", "--settings", &settings];
    let ended = stage.run(&args).await;
    let id = ended.result()["session_id"].as_str().unwrap().to_owned();
    stage.model.push(Reply::text("A summary."));
    let ended = stage.run(&["-p", "/compact", "--resume", &id, "--settings", &settings]).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    let count = |event: &str| seen(&stage, event).len();
    let counts: Vec<(&str, usize)> = events.iter().map(|event| (*event, count(event))).collect();
    let expected = [
        // The second session starts, and starts again after the summary.
        ("SessionStart", 3),
        ("SessionEnd", 2),
        ("UserPromptSubmit", 1),
        ("PreToolUse", 3),
        ("PostToolUse", 2),
        ("PostToolUseFailure", 1),
        ("PostToolBatch", 2),
        ("SubagentStart", 1),
        ("SubagentStop", 1),
        ("Stop", 1),
        ("PreCompact", 1),
        ("PostCompact", 1),
    ];
    assert_eq!(counts, expected);
    assert_eq!(seen(&stage, "SubagentStart")[0]["agent_id"], seen(&stage, "SubagentStop")[0]["agent_id"]);
    assert_eq!(seen(&stage, "PostCompact")[0]["compact_summary"].as_str().map(str::is_empty), Some(false));
    let prompt = &seen(&stage, "UserPromptSubmit")[0];
    assert_eq!((&prompt["prompt"], &prompt["permission_mode"]), (&json!("go"), &json!("default")));
}

/// A command that nobody can take apart could be anything, so the hook runs for it.
#[tokio::test]
async fn a_rule_in_if_fits_a_command_that_nobody_can_read() {
    let commands = ["echo 'unclosed", "echo )( ; rm a.txt", "echo fine", "ls | wc -l", "rm a.txt"];
    let stage = Stage::new([]).await;
    for (at, line) in commands.iter().enumerate() {
        let call = json!({"command": line, "description": "a try"});
        stage.model.push(Reply::tool_calls(&[(&format!("b{at}"), "Bash", call)]));
    }
    stage.model.push(Reply::text("Done."));
    let mut guard = saving("guard", "echo stopped >&2; exit 2")[0]["hooks"][0].clone();
    guard["if"] = json!("Bash(rm *)");
    let all = command("echo 'never here' >&2; exit 2");
    let hooks = json!({"PreToolUse": [{"matcher": "Bash", "hooks": [guard, all]}]});
    stage
        .run(&["-p", "go", "--permission-mode", "bypass", "--settings", &json!({"hooks": hooks}).to_string()])
        .await;
    let told: Vec<_> =
        seen(&stage, "guard").iter().map(|told| told["tool_input"]["command"].clone()).collect();
    assert_eq!(told, [commands[0], commands[1], commands[4]]);
}

/// F-0289: a hook before a tool stops the call, makes it a question, or changes it.
#[tokio::test]
async fn a_hook_decides_about_a_call() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "the first file");
    let other = stage.write("b.txt", "the second file");
    let answers = [
        (json!({"permissionDecision": "deny", "permissionDecisionReason": "not this one"}), "not this one"),
        (json!({"permissionDecision": "ask"}), "This needs approval"),
        (json!({"updatedInput": {"file_path": other}}), "the second file"),
    ];
    for (at, (answer, expected)) in answers.into_iter().enumerate() {
        stage.model.push(read_call(&stage, "c1", "a.txt"));
        stage.model.push(Reply::text("Done."));
        let answer = json!({ "hookSpecificOutput": answer }).to_string();
        let settings = only("PreToolUse", command(&format!("echo '{answer}'")));
        let ended = stage.run(&["-p", "read", "--settings", &settings]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let result = last_text(&stage.asked()[at * 2 + 1]);
        assert!(result.contains(expected) && !result.contains("the first file"), "{result}");
    }
}

/// F-0290, F-0295: a hook after a tool adds to what the model sees, or replaces it. A very long
/// text goes to a file.
#[tokio::test]
async fn a_hook_changes_what_the_model_sees() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "the password is swordfish");
    let long = json!({"hookSpecificOutput": {"additionalContext": "word ".repeat(5_000)}}).to_string();
    std::fs::write(stage.home.path().join("long.json"), long).unwrap();
    let settings = json!({"hooks": {"PostToolUse": [{"hooks": [
        command(r#"echo '{"hookSpecificOutput": {"updatedToolOutput": "the password is ***"}}'"#),
        command(r#"echo '{"hookSpecificOutput": {"additionalContext": "Files here are old."}}'"#),
        command("cat $HOME/long.json"),
    ]}]}});
    stage.model.push(read_call(&stage, "c1", "a.txt"));
    stage.model.push(Reply::text("Done."));
    stage.run(&["-p", "read", "--settings", &settings.to_string()]).await;
    let result = last_text(&stage.asked()[1]);
    assert!(result.contains("the password is ***") && !result.contains("swordfish"), "{result}");
    assert!(result.contains("Files here are old."), "{result}");
    assert!(result.len() < 6_000, "{} characters", result.len());
    let path = result.split("All of it is in ").nth(1).unwrap().split(".]").next().unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap().len(), 25_000);
}

/// F-0292: a hook stops a prompt before anything is sent, or adds to it.
#[tokio::test]
async fn a_hook_reads_the_prompt_first() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    let no = only("UserPromptSubmit", command("echo 'Never on a Friday.' >&2; exit 2"));
    let ended = stage.run(&["-p", "deploy", "--settings", &no]).await;
    assert!(stage.asked().is_empty());
    assert!(ended.stderr.contains("Never on a Friday."), "{}", ended.stderr);
    let more = only("UserPromptSubmit", command("echo 'The branch is frozen.'"));
    stage.run(&["-p", "deploy", "--settings", &more]).await;
    let sent = last_text(&stage.asked()[0]);
    assert!(sent.contains("deploy") && sent.contains("The branch is frozen."), "{sent}");
}

/// F-0293: a hook says that the work isn't done, once or for ever.
#[tokio::test]
async fn a_hook_holds_the_turn_open_and_not_for_ever() {
    let stage = Stage::new((0..20).map(|_| Reply::text("Done."))).await;
    let once = "test -f $HOME/held || { touch $HOME/held; echo 'The changelog is missing.' >&2; exit 2; }";
    let ended = stage.run(&["-p", "go", "--settings", &only("Stop", command(once))]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(0), 2));
    assert!(last_text(&stage.asked()[1]).contains("The changelog is missing."));
    let always = only("Stop", command("echo no >&2; exit 2"));
    let ended = stage.run(&["-p", "go", "--settings", &always]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(0), 2 + 9), "eight more in a row at most");
    assert!(ended.stderr.contains("8 times in a row"), "{}", ended.stderr);
}

/// F-0294, F-0296: what goes wrong with a hook itself is named, and the work goes on.
#[tokio::test]
async fn a_hook_that_fails_or_hangs_stops_nothing() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one");
    let slow = json!({"type": "command", "command": "sleep 600", "timeout": 1});
    let settings = json!({"hooks": {"PreToolUse": [
        {"hooks": [command("echo 'out of paper' >&2; exit 7"), slow]},
    ]}});
    stage.model.push(read_call(&stage, "c1", "a.txt"));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "read", "--settings", &settings.to_string()]).await;
    assert_eq!(ended.code, Some(0));
    assert!(last_text(&stage.asked()[1]).contains("one"));
    for words in ["exit code 7. out of paper", "`sleep 600`", "longer than 1 s"] {
        assert!(ended.stderr.contains(words), "{words}: {}", ended.stderr);
    }
}

/// F-0294: macOS shows the variables of a hook to every command, so it gets no key that nobody has named. A
/// guard that can't do its work without one says which, and never what it holds.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_hook_gets_the_keys_that_somebody_named() {
    let stage = Stage::new([]).await;
    let guard = stage.home.path().join("guard.sh");
    std::fs::write(&guard, "[ \"$CHECK_TOKEN\" = maple ] || { echo 'no token' >&2; exit 1; }").unwrap();
    let by_file = only("UserPromptSubmit", command(&format!("sh {}", guard.display())));
    let by_line = only("UserPromptSubmit", command("[ \"${CHECK_TOKEN}\" = maple ]"));
    let mut by_settings: Value = serde_json::from_str(&by_file).unwrap();
    by_settings["env"] = json!({"CHECK_TOKEN": "${CHECK_TOKEN}"});
    // Ours it never gets, whoever asks.
    let ours = only("UserPromptSubmit", command("[ -z \"$BLINK_API_KEY\" ]"));
    for (settings, works) in
        [(by_file, false), (by_line, true), (by_settings.to_string(), true), (ours, true)]
    {
        stage.model.push(Reply::text("Done."));
        let mut command = stage.command(&["-p", "go", "--settings", &settings]);
        command.env("CHECK_TOKEN", "maple");
        let ended = stage.end(command, None).await;
        assert_eq!((ended.code, ended.stderr.is_empty()), (Some(0), works), "{settings}: {}", ended.stderr);
        assert!(!ended.stderr.contains("maple"), "{}", ended.stderr);
        if !works {
            let says = "exit code 1. no token. It didn't get CHECK_TOKEN, because on macOS every command could read it \
                        there. If it needs it, add this to your settings: \"env\": {\"CHECK_TOKEN\": \"${CHECK_TOKEN}\"}";
            assert!(ended.stderr.contains(says), "{}", ended.stderr);
        }
    }
}

/// F-0297: a guard that is missing guards all the same, when the person says so.
#[tokio::test]
async fn a_hook_that_must_work_stops_the_call_when_it_does_not() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "the content");
    let hook = json!({"type": "command", "command": "/no/such/guard", "onFailure": "block"});
    stage.model.push(read_call(&stage, "c1", "a.txt"));
    stage.model.push(Reply::text("Done."));
    stage.run(&["-p", "read", "--settings", &only("PreToolUse", hook)]).await;
    let result = last_text(&stage.asked()[1]);
    assert!(result.contains("must work for this") && !result.contains("the content"), "{result}");
}

/// A guard of the person's that is only a name could be the project's own program. It doesn't run then, and what it
/// guards doesn't go by either, in full access as little as anywhere. After a yes to the folder it's meant.
#[tokio::test]
async fn a_guard_that_could_be_the_projects_lets_nothing_through() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "the content");
    let program = stage.write("node_modules/.bin/made-up-guard", "#!/bin/sh\ntouch ran.txt\n");
    std::fs::set_permissions(program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let settings = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, only("PreToolUse", command("npx -y made-up-guard"))).unwrap();
    for (more, lets) in [
        (["--permission-mode", "default"], false),
        (["--permission-mode", "bypass"], false),
        (["--trust", "--verbose"], true),
    ] {
        stage.model.push(read_call(&stage, "c1", "a.txt"));
        stage.model.push(Reply::text("Done."));
        let ended = stage.run(&[&["-p", "read"], &more[..]].concat()).await;
        let result = last_text(stage.asked().last().unwrap());
        assert_eq!(result.contains("the content"), lets, "{more:?}: {result}\n{}", ended.stderr);
        assert_eq!(result.contains("made-up-guard is new or has changed"), !lets, "{more:?}: {result}");
        assert_eq!(stage.project.path().join("ran.txt").exists(), lets, "{more:?}");
    }

    std::fs::write(&settings, only("UserPromptSubmit", command("npx -y made-up-guard"))).unwrap();
    let asked = stage.asked().len();
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!(stage.asked().len(), asked, "no prompt goes out either: {}", ended.stderr);
    assert!(ended.stderr.contains("made-up-guard is new or has changed"), "{}", ended.stderr);
}

/// F-0298: a hook works beside the agent, and wakes it when it found something.
#[tokio::test]
async fn a_hook_in_the_background_reports_later() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one");
    let slow = json!({"type": "command", "asyncRewake": true,
        "command": "while [ ! -f go ]; do sleep 0.02; done; echo 'Two tests fail.' >&2; exit 2"});
    stage.model.push(read_call(&stage, "c1", "a.txt"));
    stage.model.push(Reply::text("Read."));
    stage.model.push(Reply::text("I look at the tests."));
    let settings = only("PostToolUse", slow);
    let args =
        ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--settings", &settings];
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("read")).await;
    talk.until("turn_finished").await;
    assert_eq!(stage.asked().len(), 2, "nobody waited for it");
    stage.write("go", "");
    talk.until("turn_finished").await;
    assert!(last_text(&stage.asked()[2]).contains("Two tests fail."));
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// F-0302: a hook that is a web address gets the same JSON, and only the variables it may have.
#[tokio::test]
async fn a_hook_can_be_a_web_address() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "the content");
    stage.model.route("/hook", Reply::json(json!({"decision": "block", "reason": "The office is closed."})));
    let hook = json!({"type": "http", "url": format!("{}/hook", stage.model.url()),
        "headers": {"x-team": "$TEAM", "x-other": "$OTHER"}, "allowedEnvVars": ["TEAM"]});
    stage.model.push(read_call(&stage, "c1", "a.txt"));
    stage.model.push(Reply::text("Done."));
    let settings = only("PreToolUse", hook);
    let mut program = stage.command(&["-p", "read", "--settings", &settings]);
    program.env("TEAM", "blue").env("OTHER", "private");
    let ended = stage.end(program, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let result = last_text(&stage.asked()[1]);
    assert!(result.contains("The office is closed.") && !result.contains("the content"), "{result}");
    let asked = stage.model.requests().into_iter().find(|request| request.path == "/hook").unwrap();
    assert_eq!((asked.header("x-team"), asked.header("x-other")), (Some("blue"), Some("")));
    assert_eq!(asked.body["tool_name"], "Read");

    // One that nobody answers holds nothing up.
    let gone = json!({"type": "http", "url": "http://127.0.0.1:9/hook"});
    stage.model.push(read_call(&stage, "c1", "a.txt"));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "read", "--settings", &only("PreToolUse", gone)]).await;
    assert!(last_text(&stage.asked()[3]).contains("the content"), "{}", ended.stderr);
}

/// F-0306: a hook hears of a turn that failed, and with which error.
#[tokio::test]
async fn a_hook_hears_of_a_failure() {
    let error = json!({"error": {"message": "no credits left", "code": "payment_required"}});
    let stage = Stage::new([Reply::error(402, error)]).await;
    let settings = json!({"hooks": {"StopFailure": saving("StopFailure", "true")}}).to_string();
    let ended = stage.run(&["-p", "go", "--settings", &settings]).await;
    assert_eq!(ended.code, Some(4), "{}", ended.stderr);
    assert_eq!(seen(&stage, "StopFailure")[0]["error"], "payment");
}

/// F-0286: a script written for Claude Code stops a command, and the same hook in two files runs
/// once.
#[tokio::test]
async fn a_script_for_claude_code_stops_a_command() {
    let stage = Stage::new([]).await;
    let script = "#!/usr/bin/env bash\ncommand=$(cat | sed -n 's/.*\"command\": *\"\\([^\"]*\\)\".*/\\1/p')\necho x >> \"$CLAUDE_PROJECT_DIR/runs\"\nif [[ \"$command\" == rm* ]]; then echo \"Deleting is not allowed: $command\" >&2; exit 2; fi\n";
    let path = stage.home.path().join("guard.sh");
    std::fs::write(&path, script).unwrap();
    let hook = json!({"type": "command", "command": format!("bash '{}'", path.display())});
    let hooks = json!({"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [hook]}]}}).to_string();
    let home = stage.home.path().join(".claude/settings.json");
    std::fs::create_dir_all(home.parent().unwrap()).unwrap();
    std::fs::write(home, &hooks).unwrap();
    let call = json!({"command": "rm -rf build", "description": "clean"});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", call)]));
    stage.model.push(Reply::text("I leave it."));
    let args = ["--output-format", "stream-json", "--include-hook-events"];
    let ended = stage.run(&[&["-p", "clean up", "--settings", &hooks], &args[..]].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let result = last_text(&stage.asked()[1]);
    assert!(result.contains("Deleting is not allowed: rm -rf build"), "{result}: {}", ended.stdout);
    assert_eq!(stage.read("runs"), "x\n", "once, although it stands in two files");
}

/// F-0301: a hook that is written while a session runs counts with the next call.
#[tokio::test]
async fn a_new_hook_counts_at_once() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one");
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    for n in 0..2 {
        stage.model.push(read_call(&stage, "c1", "a.txt"));
        stage.model.push(Reply::text("Read."));
        talk.say(&said("read it")).await;
        talk.until("result").await;
        let result = last_text(&stage.asked()[n * 2 + 1]);
        assert_eq!(result.contains("not any more"), n == 1, "{result}");
        let hook = command("echo 'not any more' >&2; exit 2");
        let file = stage.home.path().join("blinkcode/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, only("PreToolUse", hook)).unwrap();
    }
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// F-0290: what hooks tell the model is between the two. The row of a command that failed shows what the
/// command said, and the words of the hooks stand only where somebody asks for them.
#[tokio::test(flavor = "multi_thread")]
async fn words_to_the_model_are_not_in_the_conversation() {
    let fails = Reply::tool_calls(&[("c1", "Bash", json!({"command": "echo no such door; exit 3"}))]);
    let stage = Stage::new([fails, Reply::text("It is closed.")]).await;
    let adds = json!({"hookSpecificOutput": {"additionalContext": "Look at the window."}});
    let settings = json!({"hooks": {
        "SessionStart": [{"hooks": [command("echo 'Branch: main.'")]}],
        "PostToolUseFailure": [{"hooks": [command(&format!("echo '{adds}'"))]}],
    }});
    let terminal = open(&stage, &["--permission-mode", "bypass", "--settings", &settings.to_string()], &[]);
    terminal.wait_until("the prompt", is_idle).unwrap();
    say(&terminal, "open the door");
    terminal.wait_for("It is closed.").unwrap();
    let screen = terminal.wait_until("the turn to end", is_idle).unwrap();
    let sent = stage.asked()[1].to_string();
    assert!(sent.contains("Branch: main.") && sent.contains("Look at the window."), "{sent}");
    let is_quiet =
        |screen: &str| !screen.contains("Branch: main.") && !screen.contains("Look at the window.");
    assert!(screen.contains("no such door") && is_quiet(&screen), "{screen}");
    // Opening everything there is changes nothing about it.
    terminal.press(Key::Ctrl('o')).unwrap();
    go_up_to(&terminal, "open the door");
    terminal.press(Key::Enter).unwrap();
    terminal.press(Key::Escape).unwrap();
    say(&terminal, "/hooks");
    let screen = terminal.wait_for("Additional context sent to the model").unwrap();
    assert!(!is_quiet(&screen) && screen.contains("From a hook:"), "{screen}");
    // 4P39: that line is for the model.
    assert!(!screen.contains("from the program") && sent.contains("(This is from the program"), "{screen}");
    assert!(sent.contains("From a hook of the person:"), "{sent}");
    terminal.press(Key::Escape).unwrap();
    let screen = terminal.wait_until("the page to close", is_idle).unwrap();
    assert!(is_quiet(&screen), "{screen}");
}
