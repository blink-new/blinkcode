//! Hooks at moments that belong to no tool, through the real program.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::process::Stdio;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const STREAM: [&str; 5] = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];

/// Hooks for some events. Each keeps what it is told, and then does what stands beside its name.
fn hooks(events: &[(&str, &str)]) -> String {
    let hook = |event: &str, then: &str| {
        let keep = format!(
            "mkdir -p $HOME/seen; cat > $HOME/now-{event}; cat $HOME/now-{event} >> $HOME/seen/{event}; echo >> $HOME/seen/{event}"
        );
        json!([{"hooks": [{"type": "command", "command": format!("{keep}; {then}")}]}])
    };
    let all: serde_json::Map<String, Value> =
        events.iter().map(|(event, then)| ((*event).to_owned(), hook(event, then))).collect();
    json!({ "hooks": all }).to_string()
}

fn seen(stage: &Stage, event: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(stage.home.path().join("seen").join(event)).unwrap_or_default();
    text.lines().filter(|line| !line.is_empty()).map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn command(stage: &Stage) {
    let path = stage.home.path().join(".claude/commands/deploy.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "---\ndescription: Deploys.\n---\nDeploy to $ARGUMENTS.").unwrap();
}

/// F-0310: a hook sees a command the person typed before its text goes in. It stops it, or adds to it.
#[tokio::test]
async fn a_hook_sees_a_command_before_its_text_goes_in() {
    let stage = Stage::new([Reply::text("ok")]).await;
    command(&stage);
    let no = hooks(&[("UserPromptExpansion", "echo 'Not on a Friday.' >&2; exit 2")]);
    let ended = stage.run(&["-p", "/deploy staging", "--settings", &no]).await;
    assert!(stage.asked().is_empty(), "a stopped command sends no request");
    assert!(ended.stderr.contains("Not on a Friday."), "{}", ended.stderr);
    let told = &seen(&stage, "UserPromptExpansion")[0];
    let fields = ["expansion_type", "command_name", "command_args", "command_source", "prompt"];
    let expected = ["slash_command", "deploy", "staging", "userSettings", "/deploy staging"];
    for (field, expected) in fields.iter().zip(expected) {
        assert_eq!(told[*field], expected, "{field}");
    }

    let more = hooks(&[("UserPromptExpansion", "echo 'The freeze ends at noon.'")]);
    let ended = stage.run(&["-p", "/deploy staging", "--settings", &more]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let sent = last_text(&stage.asked()[0]);
    assert!(sent.contains("Deploy to staging.") && sent.contains("The freeze ends at noon."), "{sent}");

    // What isn't a command is a prompt like any other.
    stage.model.push(Reply::text("ok"));
    stage.run(&["-p", "/tmp is full", "--settings", &no]).await;
    assert_eq!((stage.asked().len(), seen(&stage, "UserPromptExpansion").len()), (2, 2));
}

/// F-0312: a hook refuses a step, and keeps one open that isn't done. The model hears why.
#[tokio::test]
async fn a_hook_keeps_a_step_open() {
    let stage = Stage::new([]).await;
    let steps = |status: &str, more: bool| {
        let mut steps = vec![json!({"content": "Write the parser", "status": status})];
        if more {
            steps.push(json!({"content": "misc", "status": "pending"}));
        }
        Reply::tool_calls(&[("c1", "TodoWrite", json!({ "todos": steps }))])
    };
    let settings = hooks(&[
        (
            "TaskCreated",
            "grep -q '\"task_subject\":\"misc\"' $HOME/now-TaskCreated && { echo 'Say what it is.' >&2; exit 2; }; true",
        ),
        ("TaskCompleted", "echo 'The tests still fail.' >&2; exit 2"),
    ]);
    stage.model.push(steps("in_progress", true));
    stage.model.push(steps("completed", false));
    (0..3).for_each(|_| stage.model.push(Reply::text("Is there anything else?")));
    let args = [&STREAM[..], &["--settings", &settings]].concat();
    let ended = stage.run_with_stdin(&args, &format!("{}\n", said("go"))).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let created: Vec<Value> =
        seen(&stage, "TaskCreated").iter().map(|told| told["task_subject"].clone()).collect();
    assert_eq!(created, ["Write the parser", "misc"], "each once");
    let done = seen(&stage, "TaskCompleted");
    assert_eq!(
        (done.len(), &done[0]["task_id"], &done[0]["task_subject"]),
        (1, &json!("1"), &json!("Write the parser"))
    );
    let lists: Vec<Value> = ended
        .lines()
        .into_iter()
        .filter(|line| line["type"] == "todos_changed")
        .map(|line| line["todos"].clone())
        .collect();
    let open = json!([{"text": "Write the parser", "status": "in_progress"}]);
    assert_eq!(lists, [open.clone(), open], "refused, and still open");
    let asked = stage.asked();
    assert!(last_text(&asked[1]).contains("Say what it is."), "{}", last_text(&asked[1]));
    assert!(last_text(&asked[2]).contains("The tests still fail."), "{}", last_text(&asked[2]));
}

/// F-0309: a hook refuses another model, and the next request still goes to the old one. One that lets it
/// through can tell the new model something.
#[tokio::test]
async fn a_hook_refuses_another_model() {
    let stage = Stage::new((0..3).map(|_| Reply::text("ok"))).await;
    stage.has_models(&[(MODEL, 200_000), ("test/old", 100_000), ("test/new", 100_000)]);
    let settings = hooks(&[
        (
            "PreModelSwitch",
            "grep -q '\"to_model\":\"test/old\"' $HOME/now-PreModelSwitch && { echo 'It is retired.' >&2; exit 2; }; true",
        ),
        ("PostModelSwitch", "echo 'Keep answers short.'"),
    ]);
    let args = [&STREAM[..], &["--settings", &settings]].concat();
    let mut child = stage.command(&args).stdin(Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("one")).await;
    talk.until_all(&["turn_finished"]).await;
    let choose = |model: &str| json!({"type": "set_model", "model": model}).to_string();
    // The prompt behind it waits for the hook, so none begins with the wrong model.
    talk.say(&choose("test/old")).await;
    talk.say(&said("two")).await;
    talk.until_all(&["turn_finished"]).await;
    talk.say(&choose("test/new")).await;
    talk.until_all(&["model_changed"]).await;
    talk.say(&said("three")).await;
    talk.until_all(&["turn_finished"]).await;
    talk.finish().await;
    let ended = ended(child).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let models: Vec<Value> = stage.asked().iter().map(|request| request["model"].clone()).collect();
    assert_eq!(models, [MODEL, MODEL, "test/new"]);
    let told = seen(&stage, "PreModelSwitch");
    assert_eq!(
        (told.len(), &told[0]["from_model"], &told[0]["to_model"]),
        (2, &json!(MODEL), &json!("test/old"))
    );
    assert!(told[0]["context_tokens"].as_u64().unwrap() > 0 && told[0]["estimated_cache_write_usd"].is_f64());
    let after = seen(&stage, "PostModelSwitch");
    assert_eq!((after.len(), &after[0]["to_model"]), (1, &json!("test/new")));
}

/// F-0308: a changed file, a changed setting, another folder and a file of instructions each run their hook
/// once.
#[tokio::test]
async fn hooks_hear_of_files_settings_folders_and_instructions() {
    let stage = Stage::new([]).await;
    let project = stage.project.path().canonicalize().unwrap();
    stage.write("AGENTS.md", "Be brief.");
    stage.write("sub/AGENTS.md", "Here everything is generated.");
    let file = stage.write("sub/a.txt", "one");
    stage.write(".envrc", "A=1");
    let mut settings: Value = serde_json::from_str(&hooks(&[
        ("InstructionsLoaded", "true"),
        ("ConfigChange", "true"),
        ("CwdChanged", "true"),
        ("FileChanged", "true"),
    ]))
    .unwrap();
    settings["hooks"]["FileChanged"][0]["matcher"] = json!(".envrc|.env");
    let settings = settings.to_string();
    let args = [&STREAM[..], &["--permission-mode", "bypass", "--settings", &settings]].concat();
    let mut child = stage.command(&args).stdin(Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": file}))]));
    stage.model.push(Reply::tool_calls(&[(
        "c2",
        "Bash",
        json!({"command": "cd sub && echo A=2 >> ../.envrc"}),
    )]));
    stage.model.push(Reply::text("Done."));
    talk.say(&said("go")).await;
    talk.until_all(&["turn_finished"]).await;
    let own = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, r#"{"language": "German"}"#).unwrap();
    stage.model.push(Reply::text("Again."));
    talk.say(&said("go on")).await;
    talk.until_all(&["turn_finished"]).await;
    let heard = async {
        while ["InstructionsLoaded", "ConfigChange", "CwdChanged", "FileChanged"]
            .iter()
            .any(|event| seen(&stage, event).is_empty())
        {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(HANGS, heard).await.expect("each hook hears of its moment");
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));

    let read: Vec<(Value, Value)> = seen(&stage, "InstructionsLoaded")
        .iter()
        .map(|told| (told["file_path"].clone(), told["load_reason"].clone()))
        .collect();
    let expected = [("AGENTS.md", "session_start"), ("sub/AGENTS.md", "nested_traversal")];
    assert_eq!(read, expected.map(|(file, reason)| (json!(project.join(file)), json!(reason))));
    let changed = seen(&stage, "ConfigChange");
    assert_eq!((changed.len(), &changed[0]["source"]), (1, &json!("user_settings")), "{changed:?}");
    let moved = seen(&stage, "CwdChanged");
    assert_eq!(
        (moved.len(), &moved[0]["old_cwd"], &moved[0]["new_cwd"]),
        (1, &json!(project), &json!(project.join("sub")))
    );
    let files = seen(&stage, "FileChanged");
    assert_eq!(
        (files.len(), &files[0]["event"], &files[0]["file_path"]),
        (1, &json!("change"), &json!(project.join(".envrc")))
    );
}

/// F-0314: what prepares a project runs once with `--init-only`, to its end, and no request is sent. In a
/// normal run it doesn't run at all.
#[tokio::test]
async fn a_project_is_prepared_once() {
    let stage = Stage::new([Reply::text("ok"), Reply::text("ok")]).await;
    let settings = hooks(&[
        ("Setup", "sleep 2; touch $HOME/installed"),
        ("SessionStart", "test -f $HOME/installed && touch $HOME/after"),
    ]);
    let ended = stage.run(&["--init-only", "--settings", &settings]).await;
    assert_eq!((ended.code, ended.stdout.as_str(), ended.stderr.as_str()), (Some(0), "", ""));
    assert!(stage.asked().is_empty());
    assert!(stage.home.path().join("after").exists(), "first the one, to its end, and then the other");
    assert_eq!(seen(&stage, "Setup")[0]["trigger"], "init");

    stage.run(&["-p", "go", "--settings", &settings]).await;
    assert_eq!(seen(&stage, "Setup").len(), 1);
    stage.run(&["-p", "go", "--maintenance", "--settings", &settings]).await;
    let told = seen(&stage, "Setup");
    assert_eq!((told.len(), &told[1]["trigger"]), (2, &json!("maintenance")));
}
