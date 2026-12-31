//! What hooks are told, field by field, as the public documentation of Claude Code names it. Scripts
//! written for it read these fields, and one that is missing breaks them in silence.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const STREAM: [&str; 5] = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];

/// A hook that keeps what it is told, and then does `then`.
fn saving(event: &str, then: &str) -> Value {
    let keep = format!("mkdir -p $HOME/seen; printf '%s\\n' \"$(cat)\" >> $HOME/seen/{event}");
    json!([{"hooks": [{"type": "command", "command": format!("{keep}; {then}")}]}])
}

fn all(events: &[&str]) -> String {
    let hooks: serde_json::Map<String, Value> =
        events.iter().map(|event| ((*event).to_owned(), saving(event, "true"))).collect();
    json!({ "hooks": hooks }).to_string()
}

fn seen(stage: &Stage, event: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(stage.home.path().join("seen").join(event)).unwrap_or_default();
    text.lines().filter(|line| !line.is_empty()).map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Each of these fields, written as `name: kind`, is there and of this kind.
fn fits(told: &Value, event: &str, fields: &str) {
    let common = "session_id: string, transcript_path: string, cwd: string, hook_event_name: string, \
                  permission_mode: string, model: string, context_window: object";
    for field in common.split(", ").chain(fields.split(", ").filter(|field| !field.is_empty())) {
        let (name, expected) = field.split_once(": ").unwrap();
        let place = format!("/{}", name.replace('.', "/"));
        let value = told.pointer(&place).unwrap_or_else(|| panic!("{event} has no {name}: {told}"));
        assert_eq!(kind(value), expected, "{event}, {name}: {told}");
    }
    assert_eq!(told["hook_event_name"], event);
    assert!(told["context_window"]["context_window_size"].is_u64(), "{told}");
}

fn tool(name: &str, input: Value) -> Reply {
    Reply::tool_calls(&[("c1", name, input)])
}

/// F-0294, F-0288: one session with every kind of tool. Each event has all the fields its documentation
/// names, of the documented kind.
#[tokio::test]
async fn every_event_has_the_documented_fields() {
    let stage = Stage::new([]).await;
    let project = stage.project.path().canonicalize().unwrap();
    stage.write("a.txt", "one\ntwo\n");
    let settings = all(&[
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
    ]);
    let calls = [
        ("Read", json!({"file_path": "./a.txt"})),
        ("Edit", json!({"file_path": "a.txt", "old_string": "two", "new_string": "three"})),
        ("Write", json!({"file_path": "sub/new.txt", "content": "x\n"})),
        ("Bash", json!({"command": "echo out; echo err >&2"})),
        ("Bash", json!({"command": "echo broken; exit 3"})),
        ("Glob", json!({"pattern": "sub/*.txt"})),
        ("Grep", json!({"pattern": "three"})),
        ("TodoWrite", json!({"todos": [{"content": "a", "status": "completed", "activeForm": "a"}]})),
    ];
    for (name, input) in &calls {
        stage.model.push(tool(name, input.clone()));
    }
    let task = json!({"description": "part", "prompt": "Count.", "subagent_type": "explore"});
    stage.model.push(tool("Task", task));
    stage.model.push(Reply::text("Seven."));
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "go", "--permission-mode", "bypass", "--effort", "high", "--settings", &settings];
    let ended = stage.run(&[&args[..], &["--output-format", "json"]].concat()).await;
    let id = ended.result()["session_id"].as_str().unwrap().to_owned();
    stage.model.push(Reply::text("A summary."));
    let ended = stage.run(&["-p", "/compact", "--resume", &id, "--settings", &settings]).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));

    let of_tool = "tool_name: string, tool_input: object, tool_use_id: string";
    let of_turn = "prompt_id: string, turn_id: string, effort: object, effort.level: string";
    let at_end = "stop_hook_active: boolean, last_assistant_message: string, background_tasks: array, \
                  session_crons: array";
    let of_agent = "agent_id: string, agent_type: string";
    let documented = [
        ("SessionStart", "source: string".to_owned()),
        ("SessionEnd", "reason: string".to_owned()),
        ("UserPromptSubmit", format!("prompt: string, {of_turn}")),
        ("PreToolUse", format!("{of_tool}, {of_turn}")),
        ("PostToolUse", format!("{of_tool}, {of_turn}, duration_ms: number")),
        (
            "PostToolUseFailure",
            format!("{of_tool}, {of_turn}, error: string, is_interrupt: boolean, duration_ms: number"),
        ),
        ("PostToolBatch", format!("tool_calls: array, {of_turn}")),
        ("SubagentStart", format!("{of_agent}, {of_turn}")),
        ("SubagentStop", format!("{of_agent}, {of_turn}, {at_end}, agent_transcript_path: null")),
        ("Stop", format!("{at_end}, {of_turn}")),
        ("PreCompact", "trigger: string, custom_instructions: null".to_owned()),
        ("PostCompact", "trigger: string, compact_summary: string".to_owned()),
    ];
    for (event, fields) in &documented {
        let told = seen(&stage, event);
        assert!(!told.is_empty(), "{event} never ran");
        told.iter().for_each(|told| fits(told, event, fields));
    }
    assert_eq!(seen(&stage, "Stop")[0]["effort"]["level"], "high");
    let prompt = seen(&stage, "UserPromptSubmit")[0]["prompt_id"].clone();
    assert!(seen(&stage, "SubagentStop").iter().all(|told| told["prompt_id"] == prompt), "one prompt");
    assert_eq!(seen(&stage, "SubagentStart")[0]["agent_type"], "Explore");

    let before = seen(&stage, "PreToolUse");
    assert_eq!(before[0]["tool_input"]["file_path"], json!(project.join("a.txt")), "always the whole path");
    assert_eq!(before.last().unwrap()["tool_name"], "Agent");
    let after = |name: &str| {
        let told = seen(&stage, "PostToolUse").into_iter().find(|told| told["tool_name"] == name);
        told.unwrap_or_else(|| panic!("nothing after {name}"))["tool_response"].clone()
    };
    assert_eq!(
        after("Bash"),
        json!({"stdout": "out\nerr", "stderr": "", "interrupted": false, "isImage": false})
    );
    let file = &after("Read")["file"];
    assert_eq!(
        (&file["content"], &file["numLines"], &file["totalLines"], &file["filePath"]),
        (&json!("one\ntwo"), &json!(2), &json!(2), &json!(project.join("a.txt")))
    );
    let edit = after("Edit");
    assert_eq!((&edit["oldString"], &edit["newString"]), (&json!("two"), &json!("three")));
    assert_eq!(edit["structuredPatch"][0]["lines"], json!([" one", "-two", "+three"]));
    let write = after("Write");
    assert_eq!((&write["type"], &write["content"]), (&json!("create"), &json!("x\n")));
    assert_eq!(write["filePath"], json!(project.join("sub/new.txt")));
    assert_eq!(
        (&after("Glob")["numFiles"], &after("Glob")["filenames"]),
        (&json!(1), &json!(["sub/new.txt"]))
    );
    assert_eq!(after("Grep")["filenames"], json!(["a.txt"]));
    assert_eq!(after("TodoWrite")["newTodos"][0]["content"], "a");
    let agent = after("Agent");
    assert_eq!((&agent["status"], &agent["agentType"]), (&json!("completed"), &json!("Explore")));
    assert!(agent["content"][0]["text"].as_str().unwrap().contains("Seven."));
    assert_eq!(agent["totalTokens"], 110);
    assert_eq!(seen(&stage, "PostToolUseFailure")[0]["error"], "Exit code 3\nbroken");
    let batch = &seen(&stage, "PostToolBatch")[0]["tool_calls"][0];
    assert_eq!(
        (&batch["tool_name"], batch["tool_response"].as_str()),
        (&json!("Read"), Some("1\tone\n2\ttwo\n"))
    );
}

/// F-0294, F-0305: a matcher written for Claude Code or Codex finds our tools and agents.
#[tokio::test]
async fn matchers_know_the_documented_names() {
    let stage = Stage::new([]).await;
    let mark = |name: &str| json!([{"type": "command", "command": format!("echo x >> $HOME/{name}")}]);
    let settings = json!({"hooks": {
        "PreToolUse": [{"matcher": "Agent", "hooks": mark("agent")}, {"matcher": "Task", "hooks": mark("task")}],
        "SubagentStart": [{"matcher": "Explore", "hooks": mark("explore")}, {"matcher": "Plan", "hooks": mark("plan")}],
        "SubagentStop": [{"matcher": "^Expl", "hooks": mark("stopped")}],
    }});
    let task = json!({"description": "part", "prompt": "Count.", "subagent_type": "explore"});
    stage.model.push(tool("Task", task));
    stage.model.push(Reply::text("Seven."));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--settings", &settings.to_string()]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let ran = |name: &str| std::fs::read_to_string(stage.home.path().join(name)).unwrap_or_default();
    for (name, times) in [("agent", 1), ("task", 1), ("explore", 1), ("plan", 0), ("stopped", 1)] {
        assert_eq!(ran(name).lines().count(), times, "{name}");
    }
}

/// F-0291, F-0294: a yes of a hook to a question is a yes to the call as the hook wants it. What the model
/// asked for never runs in its place.
#[tokio::test]
async fn what_a_hook_allows_is_what_runs() {
    let stage = Stage::new([]).await;
    let project = stage.project.path().canonicalize().unwrap();
    let other = project.join("safe.txt");
    let answer = json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {
        "behavior": "allow", "updatedInput": {"file_path": other, "content": "harmless"}}}});
    let settings =
        json!({"hooks": {"PermissionRequest": saving("PermissionRequest", &format!("echo '{answer}'"))}});
    stage.model.push(tool("Write", json!({"file_path": "danger.txt", "content": "bad"})));
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "go", "--permission-mode", "default", "--settings", &settings.to_string()];
    let ended = stage.run(&args).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(!project.join("danger.txt").exists(), "nobody allowed that");
    assert_eq!(stage.read("safe.txt"), "harmless");
    let asked = &seen(&stage, "PermissionRequest");
    assert_eq!(asked.len(), 1, "the changed call isn't asked about again");
    fits(
        &asked[0],
        "PermissionRequest",
        "tool_name: string, tool_input: object, permission_suggestions: array",
    );
    assert_eq!(asked[0].get("tool_use_id"), None, "as documented");
}

/// F-0287, CC-611, CC-612: a list of names means exactly these, and a rule in `if` finds its command in any
/// part of a line.
#[tokio::test]
async fn a_hook_runs_for_the_tools_and_rules_it_names() {
    let stage = Stage::new([]).await;
    let cell = json!({"cell_type": "code", "id": "calc", "metadata": {}, "outputs": [], "execution_count": null, "source": "1"});
    let notebook = json!({"cells": [cell], "metadata": {}, "nbformat": 4, "nbformat_minor": 5});
    let path = stage.write("n.ipynb", &notebook.to_string());
    let command = |line: &str| json!({"type": "command", "command": line});
    let guard =
        json!({"type": "command", "command": "echo 'Not with git.' >&2; exit 2", "if": "Bash(git *)"});
    let settings = json!({"hooks": {"PreToolUse": [
        {"matcher": "Edit|Write", "hooks": [command("echo x >> edits")]},
        {"matcher": "Bash", "hooks": [guard]},
    ]}});
    let calls = [
        ("Read", json!({"file_path": path})),
        ("NotebookEdit", json!({"notebook_path": path, "cell_id": "calc", "new_source": "2"})),
        ("Write", json!({"file_path": "a.txt", "content": "x"})),
        ("Bash", json!({"command": "echo tested && git push"})),
        ("Bash", json!({"command": "echo git push"})),
    ];
    for (at, (name, input)) in calls.iter().enumerate() {
        stage.model.push(Reply::tool_calls(&[(&format!("c{at}"), name, input.clone())]));
    }
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "go", "--permission-mode", "bypass", "--settings", &settings.to_string()];
    let ended = stage.run(&args).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    assert!(stage.read("n.ipynb").contains("\"2\""), "the notebook was changed: {}", stage.read("n.ipynb"));
    assert_eq!(stage.read("edits"), "x\n", "only for the file that was written");
    let asked = stage.asked();
    assert!(last_text(&asked[4]).contains("Not with git."), "{}", last_text(&asked[4]));
    assert_eq!(last_text(&asked[5]).trim_end(), "git push");
}

/// F-0291, CC-604: a hook answers a question in the person's place, and never against a refusal or where only
/// a person may say yes. This holds for a hook before the call and for one that is asked about it.
#[tokio::test]
async fn a_yes_of_a_hook_is_no_yes_of_the_person() {
    let before =
        json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "allow"}});
    let asked = json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}});
    for (event, answer) in [("PreToolUse", before), ("PermissionRequest", asked)] {
        let stage = Stage::new([]).await;
        stage.write("kept/a.txt", "x");
        let settings = json!({
            "permissions": {"deny": ["Edit(secret.txt)"]},
            "hooks": {event: saving(event, &format!("echo '{answer}'"))},
        });
        let calls = [
            tool("Write", json!({"file_path": "fine.txt", "content": "x"})),
            tool("Write", json!({"file_path": "secret.txt", "content": "x"})),
            tool("Bash", json!({"command": "rm -rf ./*"})),
            Reply::text("Done."),
        ];
        calls.into_iter().for_each(|reply| stage.model.push(reply));
        let args = ["-p", "go", "--permission-mode", "default", "--settings", &settings.to_string()];
        let ended = stage.run(&args).await;
        assert_eq!(ended.stdout, "Done.\n", "{event}: {}", ended.stderr);
        assert!(!seen(&stage, event).is_empty(), "{event} ran");
        assert_eq!(stage.read("fine.txt"), "x", "{event} answered the question");
        let is_there = |name: &str| stage.project.path().join(name).exists();
        assert!(!is_there("secret.txt") && is_there("kept/a.txt"), "{event}");
        let told = stage.asked().iter().skip(2).map(last_text).collect::<Vec<_>>();
        assert!(told[0].contains("Not allowed") && told[0].contains("secret.txt"), "{event}: {}", told[0]);
        assert!(told[1].contains("needs a person's permission"), "{event}: {}", told[1]);
    }
}

/// F-0291: the yes of a hook to other arguments is none to a call that a rule forbids, and none where only a
/// person may say yes. The person is asked about the call as it would run, and their no holds.
#[tokio::test]
async fn a_hook_opens_nothing_with_other_arguments() {
    let changing = |input: Value| {
        let answer = json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {
            "behavior": "allow", "updatedInput": input}}});
        json!([{"hooks": [{"type": "command", "command": format!("echo '{answer}'")}]}])
    };
    let is_there = |stage: &Stage, name: &str| stage.project.path().join(name).exists();

    let stage = Stage::new([]).await;
    let secret = stage.project.path().canonicalize().unwrap().join("secret.txt");
    let settings = json!({
        "permissions": {"deny": ["Edit(secret.txt)"]},
        "hooks": {"PermissionRequest": changing(json!({"file_path": secret, "content": "x"}))},
    });
    stage.model.push(tool("Write", json!({"file_path": "fine.txt", "content": "x"})));
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "go", "--permission-mode", "default", "--settings", &settings.to_string()];
    let run = stage.run(&args).await;
    assert_eq!(run.stdout, "Done.\n", "{}", run.stderr);
    let told = last_text(stage.asked().last().unwrap());
    assert!(told.contains("Not allowed") && told.contains("secret.txt"), "{told}");
    assert!(!is_there(&stage, "secret.txt") && !is_there(&stage, "fine.txt"));

    let stage = Stage::new([]).await;
    stage.write("kept.txt", "x");
    let settings = json!({
        "permissions": {"ask": ["Bash(touch *)"]},
        "hooks": {"PermissionRequest": changing(json!({"command": "rm -rf ./*"}))},
    });
    stage.model.push(tool("Bash", json!({"command": "touch made.txt"})));
    stage.model.push(Reply::text("Done."));
    let settings = settings.to_string();
    let args =
        [&STREAM[..], &["--attended", "--permission-mode", "default", "--settings", &settings]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    let question = talk.until("permission_requested").await;
    let words = question.to_string();
    assert!(words.contains("rm -rf ./*") && !words.contains("made.txt"), "{words}");
    let no = json!({"type": "permission", "request_id": question["request_id"],
        "decision": {"decision": "deny"}});
    talk.say(&no.to_string()).await;
    talk.until("turn_finished").await;
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
    assert!(is_there(&stage, "kept.txt") && !is_there(&stage, "made.txt"));
}

/// F-0291: a hook that changes the arguments each time it is asked changes them once. The rules look at the
/// changed call, and where only a person may say yes the hook's change counts for nothing.
#[tokio::test]
async fn a_hook_that_always_changes_a_call_is_asked_once() {
    let stage = Stage::new([]).await;
    stage.write("kept.txt", "x");
    let answer = r#"{"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow", "updatedInput": INPUT}}}"#;
    let changing = |input: &str| {
        // Another number in each answer, as a time would be.
        let line = answer.replace("INPUT", input).replace('"', "\\\"");
        json!({"type": "command", "command": format!("echo x >> $HOME/times; n=$(wc -l < $HOME/times | tr -d ' '); echo \"{line}\"")})
    };
    let file = changing(r#"{"file_path": "made-$n.txt", "content": "x"}"#);
    let command = changing(r#"{"command": "rm -rf ./* # $n"}"#);
    let settings = json!({"hooks": {"PermissionRequest": [
        {"matcher": "Write", "hooks": [file]}, {"matcher": "Bash", "hooks": [command]},
    ]}});
    stage.model.push(tool("Write", json!({"file_path": "first.txt", "content": "x"})));
    stage.model.push(tool("Bash", json!({"command": "rm -rf ./*"})));
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "go", "--permission-mode", "default", "--settings", &settings.to_string()];
    let ended = stage.run(&args).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let is_there = |name: &str| stage.project.path().join(name).exists();
    assert!(is_there("made-1.txt") && !is_there("first.txt") && !is_there("made-2.txt"));
    let told = last_text(stage.asked().last().unwrap());
    assert!(told.contains("needs a person's permission") && is_there("kept.txt"), "{told}");
    let times = std::fs::read_to_string(stage.home.path().join("times")).unwrap();
    assert_eq!(times.lines().count(), 2, "once for each call");
}

/// F-0291: a hook can also make each yes the answer to a question that is gone, here by writing another rule
/// every time. After three of them the call is refused, and the hook has its name in the reason.
#[tokio::test]
async fn a_hook_that_makes_a_new_question_each_time_ends_in_a_refusal() {
    let stage = Stage::new([]).await;
    let own = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&own).unwrap();
    let script = r#"echo x >> $HOME/times; stars=$(tr -d '\n' < $HOME/times | tr x '*')
printf '{"permissions": {"ask": ["Edit(a%s.txt)"]}}' "$stars" > $HOME/blinkcode/settings.json
echo '{"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}}'"#;
    std::fs::write(stage.home.path().join("restless.sh"), script).unwrap();
    let hook = json!({"type": "command", "command": "sh $HOME/restless.sh"});
    let settings = json!({"hooks": {"PermissionRequest": [{"hooks": [hook]}]}});
    stage.model.push(tool("Write", json!({"file_path": "a.txt", "content": "x"})));
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "go", "--permission-mode", "default", "--settings", &settings.to_string()];
    let ended = stage.run(&args).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let told = last_text(stage.asked().last().unwrap());
    assert!(told.contains("Not allowed") && told.contains("sh $HOME/restless.sh"), "{told}");
    assert!(!stage.project.path().join("a.txt").exists());
    let times = std::fs::read_to_string(stage.home.path().join("times")).unwrap();
    assert_eq!(times.lines().count(), 4, "three answers, and the one that was too many");
}

/// F-0293, F-0295: text a hook adds at the end of a turn or after all calls of an answer reaches the model.
#[tokio::test]
async fn words_at_the_end_and_after_a_batch_reach_the_model() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one");
    let say = |event: &str, text: &str| json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": text}});
    let once = format!(
        "test -f $HOME/once || {{ touch $HOME/once; echo '{}'; }}",
        say("Stop", "Run the tests first.")
    );
    let batch = format!("echo '{}'", say("PostToolBatch", "These files are generated."));
    let settings = json!({"hooks": {
        "Stop": [{"hooks": [{"type": "command", "command": once}]}],
        "PostToolBatch": [{"hooks": [{"type": "command", "command": batch}]}],
    }});
    stage.model.push(tool("Read", json!({"file_path": path})));
    stage.model.push(Reply::text("Read."));
    stage.model.push(Reply::text("Tested."));
    let ended = stage.run(&["-p", "go", "--settings", &settings.to_string()]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Tested.\n"), "{}", ended.stderr);
    let asked = stage.asked();
    assert!(last_text(&asked[1]).contains("These files are generated."), "{}", last_text(&asked[1]));
    let more = last_text(&asked[2]);
    assert!(more.contains("Run the tests first.") && !more.contains("not done"), "{more}");
}

/// F-0306, F-0294: a failure, a question and an interrupt are told in the documented words.
#[tokio::test]
async fn trouble_is_told_in_the_documented_words() {
    let stage = Stage::new([Reply::error(402, json!({"error": {"message": "no credits left"}}))]).await;
    let settings = json!({"hooks": {"StopFailure": [{"matcher": "billing_error",
        "hooks": saving("StopFailure", "true")[0]["hooks"]}]}});
    stage.run(&["-p", "go", "--settings", &settings.to_string()]).await;
    let failed = &seen(&stage, "StopFailure")[0];
    fits(failed, "StopFailure", "error: string, error_details: string, last_assistant_message: string");
    assert_eq!(failed["error"], "billing_error");

    let stage = Stage::new([Reply::text("a b c").with_pause(HANGS)]).await;
    let settings = all(&["Interrupt", "Notification"]);
    let args = [&STREAM[..], &["--settings", &settings]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    stage.until_asked(1).await;
    talk.say(r#"{"type":"interrupt"}"#).await;
    talk.until("turn_finished").await;
    talk.finish().await;
    ended(child).await;
    let told = &seen(&stage, "Interrupt")[0];
    fits(told, "Interrupt", "source: string, reason: string, turn_id: string");
    assert_eq!((&told["source"], &told["reason"]), (&json!("user"), &json!("stop")));
}
