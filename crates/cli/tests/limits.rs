//! What the company forbids, in every way to get it.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::path::PathBuf;

use blinkcode_testkit::{Answers, Key, Reply, Terminal, TerminalOptions};
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;
use tokio::process::Command;

/// A company that forbids these, in the folder where its rules are.
fn company(policy: &Value) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("managed.json"), json!({ "policy": policy }).to_string()).unwrap();
    folder
}

fn at_work(stage: &Stage, company: &TempDir, args: &[&str]) -> Command {
    let mut command = stage.command(args);
    command.env("BLINKCODE_POLICY", company.path());
    command
}

/// A place that is protected in the project, where only `bypass` writes without a question.
fn target(stage: &Stage) -> PathBuf {
    stage.project.path().join(".vscode/new.txt")
}

fn writes(stage: &Stage) -> Reply {
    Reply::tool_calls(&[("c1", "Write", json!({"file_path": target(stage), "content": "new"}))])
}

const LINES: [&str; 5] = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];

/// Tells a running session to do this, then gives it a prompt. Gives everything it said.
async fn told(stage: &Stage, company: &TempDir, more: &[&str], command: Value) -> Vec<Value> {
    let lines = format!("{command}\n{}\n", said("write it"));
    let ended = stage.end(at_work(stage, company, &[&LINES, more].concat()), Some(&lines)).await;
    assert_eq!(ended.code, Some(0), "{}{}", ended.stdout, ended.stderr);
    ended.lines()
}

fn notices(lines: &[Value]) -> String {
    let texts = lines.iter().filter(|line| line["type"] == "notice");
    texts.filter_map(|line| line["text"].as_str()).collect::<Vec<_>>().join("\n")
}

/// AGENT-450: `bypass` by the command line, a variable, the project, the person, an agent's file, and
/// during the session.
#[tokio::test]
async fn nobody_gets_the_mode_the_company_forbids() {
    let company = company(&json!({"deniedModes": ["bypass"]}));
    let stage = Stage::new([]).await;
    let refused =
        stage.end(at_work(&stage, &company, &["-p", "go", "--permission-mode", "bypass"]), None).await;
    assert_eq!(refused.code, Some(2));
    assert!(refused.stderr.contains("this permission mode is refused by your company"), "{}", refused.stderr);

    let wish = json!({"permissions": {"defaultMode": "bypass"}}).to_string();
    let home = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&home).unwrap();
    for way in ["variable", "project", "person"] {
        let mut command = at_work(&stage, &company, &["-p", "go", "--trust", "--output-format", "json"]);
        match way {
            "variable" => drop(command.env("BLINKCODE_PERMISSION_MODE", "bypass")),
            "project" => drop(stage.write(".blinkcode/settings.json", &wish)),
            _ => std::fs::write(home.join("settings.json"), &wish).unwrap(),
        }
        for reply in [writes(&stage), Reply::text("No.")] {
            stage.model.push(reply);
        }
        let ended = stage.end(command, None).await;
        assert_eq!(
            ended.result()["permission_denials"].as_array().unwrap().len(),
            1,
            "{way}: {}",
            ended.stdout
        );
    }

    let agent = "---\nname: bold\ndescription: Writes.\npermissionMode: bypassPermissions\n---\nWrite.\n";
    stage.write(".claude/agents/bold.md", agent);
    let task = json!({"description": "part", "prompt": "Write it.", "subagent_type": "bold"});
    for reply in
        [Reply::tool_calls(&[("t", "Task", task)]), writes(&stage), Reply::text("No."), Reply::text("No.")]
    {
        stage.model.push(reply);
    }
    let args = ["-p", "go", "--trust", "--output-format", "stream-json"];
    let lines = stage.end(at_work(&stage, &company, &args), None).await.lines();
    assert!(notices(&lines).contains("The agent bold asks before each change"), "{lines:?}");

    for reply in [writes(&stage), Reply::text("No.")] {
        stage.model.push(reply);
    }
    let lines = told(&stage, &company, &[], json!({"type": "set_permission_mode", "mode": "bypass"})).await;
    let why = notices(&lines);
    assert!(why.contains("stays as it was. this permission mode is refused by your company"), "{why}");
    assert!(!target(&stage).exists(), "in none of six ways");
}

/// Without a company, only a session that was started without limits goes back to that.
#[tokio::test]
async fn a_running_session_does_not_lose_its_limits() {
    let nobody = company(&json!({}));
    let wish = json!({"type": "set_permission_mode", "mode": "bypass"});
    let stage = Stage::new([]).await;
    let mut last = String::new();
    for (more, may) in [(&[][..], false), (&["--permission-mode", "bypass"][..], true)] {
        for reply in [writes(&stage), Reply::text("Done.")] {
            stage.model.push(reply);
        }
        let lines = told(&stage, &nobody, more, wish.clone()).await;
        assert_eq!(target(&stage).exists(), may, "{}", notices(&lines));
        last = lines[0]["session_id"].as_str().unwrap().to_owned();
    }
    // A session that worked without limits doesn't come back like that by itself.
    std::fs::remove_file(target(&stage)).unwrap();
    for reply in [writes(&stage), Reply::text("No.")] {
        stage.model.push(reply);
    }
    let ended = stage.run(&["-p", "again", "--resume", &last, "--output-format", "json"]).await;
    assert_eq!(ended.result()["permission_denials"].as_array().unwrap().len(), 1, "{}", ended.stdout);
}

/// A provider and a model the company forbids: at the start, during the session, and for an agent.
#[tokio::test]
async fn nobody_gets_the_model_the_company_forbids() {
    let company = company(&json!({"deniedProviders": ["acme"], "deniedModels": ["secret/*"]}));
    let stage = Stage::new([]).await;
    let home = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&home).unwrap();
    let providers = json!({"providers": {
        "acme": {"baseUrl": stage.model.url()}, "other": {"baseUrl": stage.model.url()}}});
    std::fs::write(home.join("settings.json"), providers.to_string()).unwrap();
    for (model, what) in [("acme:big", "the provider acme"), ("secret/plan", "the model secret/plan")] {
        let refused = stage.end(at_work(&stage, &company, &["-p", "go", "--model", model]), None).await;
        assert_eq!(refused.code, Some(2));
        assert!(refused.stderr.contains(&format!("{what} is refused by your company")), "{}", refused.stderr);

        stage.model.push(Reply::text("Still me."));
        let lines = told(&stage, &company, &[], json!({"type": "set_model", "model": model})).await;
        let why = notices(&lines);
        assert!(why.contains(&format!("stays as it was. {what} is refused by your company")), "{why}");
        assert!(!lines.iter().any(|line| line["type"] == "model_changed"));

        let task = json!({"description": "part", "prompt": "Look.", "model": model});
        stage.model.push(Reply::tool_calls(&[("t", "Task", task)]));
        stage.model.push(Reply::text("Alone then."));
        let ended = stage.end(at_work(&stage, &company, &["-p", "go"]), None).await;
        assert_eq!(ended.stdout, "Alone then.\n", "{}", ended.stderr);
        assert!(last_text(stage.asked().last().unwrap()).contains("is refused by your company"));
    }
    assert!(stage.asked().iter().all(|request| request["model"] == MODEL));

    // The other one is allowed. Its list of models is asked for first, at the same server.
    stage.model.route("/v1/models", Reply::json(json!({"data": [{"id": "big"}]})));
    stage.model.push(Reply::text("Now me."));
    let lines = told(&stage, &company, &[], json!({"type": "set_model", "model": "other:big"})).await;
    assert_eq!(stage.asked().last().unwrap()["model"], "big", "{lines:?}");
}

/// A rule the company adds while a session runs counts at once.
#[tokio::test]
async fn a_new_limit_counts_in_a_session_that_runs() {
    let company = company(&json!({}));
    let stage = Stage::new([Reply::text("One."), Reply::text("Two.")]).await;
    let mut child = at_work(&stage, &company, &LINES).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    talk.until("result").await;
    let limits = json!({"policy": {"deniedModes": ["accept-edits"], "deniedModels": ["secret/*"]}});
    std::fs::write(company.path().join("managed.json"), limits.to_string()).unwrap();
    for wish in [
        json!({"type": "set_permission_mode", "mode": "accept-edits"}),
        json!({"type": "set_model", "model": "secret/plan"}),
    ] {
        talk.say(&wish.to_string()).await;
        let told = talk.until("notice").await["text"].as_str().unwrap().to_owned();
        assert!(told.contains("is refused by your company"), "{told}");
    }
    talk.finish().await;
}

/// The same in the screen, where the refusal can be read.
#[tokio::test(flavor = "multi_thread")]
async fn the_screen_says_who_forbids_it() {
    let company = company(&json!({"deniedModes": ["accept-edits"], "deniedModels": ["secret/*"]}));
    let stage = Stage::new([]).await;
    let given = at_work(&stage, &company, &[]);
    let word = |text: &std::ffi::OsStr| text.to_str().map(str::to_owned);
    let env = given.as_std().get_envs().filter_map(|(name, value)| Some((word(name)?, word(value?)?)));
    let options = TerminalOptions {
        program: env!("CARGO_BIN_EXE_blinkcode").into(),
        args: Vec::new(),
        cwd: stage.project.path().into(),
        env: env.collect(),
        rows: 40,
        cols: 120,
    };
    let terminal = Terminal::start_with(options, Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")).unwrap();
    terminal.wait_for("Ask for anything").unwrap();
    terminal.wait_for("Model    model").unwrap();
    for (line, why) in
        [("/mode accept-edits", "This mode isn't allowed here"), ("/model secret/plan", "The model stays")]
    {
        terminal.type_text(line).unwrap();
        terminal.wait_for(line).unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for(why).unwrap();
    }
    assert!(terminal.screen().contains("refused by your company"), "{}", terminal.screen());
}
