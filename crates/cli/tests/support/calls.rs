//! A scripted model that calls tools, and what goes back to it.

use blinkcode_testkit::Reply;
use serde_json::Value;

use super::{Ended, Stage, text_of};

/// One answer of the model for each call, then the end.
pub fn plan(stage: &Stage, calls: &[(&str, Value)]) {
    for (index, (name, input)) in calls.iter().enumerate() {
        stage.model.push(Reply::tool_calls(&[(&format!("call_{index}"), name, input.clone())]));
    }
    stage.model.push(Reply::text("Done."));
}

pub const GO: &[&str] = &["-p", "go", "--permission-mode", "bypass"];

/// What the model got back, in the order of the calls. The reminder to check a change stands behind the
/// result of whichever command made one, and has tests of its own.
pub fn results(stage: &Stage) -> Vec<String> {
    let asked = stage.asked();
    let messages = asked.last().unwrap()["messages"].as_array().unwrap();
    let tools = messages.iter().filter(|message| message["role"] == "tool");
    tools.map(|message| without_reminder(text_of(message))).collect()
}

fn without_reminder(mut text: String) -> String {
    const END: &str = "</program-note>";
    if let Some(start) = text.find("\n\n<program-note>\nThis change is not checked yet.") {
        let end = start + text[start..].find(END).unwrap() + END.len();
        text.replace_range(start..end, "");
    }
    text
}

/// Which tools the first request had.
pub fn offered(stage: &Stage) -> Vec<String> {
    let tools = stage.asked()[0]["tools"].as_array().unwrap().clone();
    tools.iter().map(|tool| tool["function"]["name"].as_str().unwrap().to_owned()).collect()
}

pub async fn call(stage: &Stage, calls: &[(&str, Value)]) -> Vec<String> {
    call_with(stage, GO, calls).await
}

pub async fn call_with(stage: &Stage, args: &[&str], calls: &[(&str, Value)]) -> Vec<String> {
    plan(stage, calls);
    let Ended { code, stdout, stderr } = stage.run(args).await;
    assert_eq!((code, stdout.as_str()), (Some(0), "Done.\n"), "{stderr}");
    let results = results(stage);
    assert_eq!(results.len(), calls.len(), "{results:?}");
    results
}

/// The program behind other walls. `more` goes to `bwrap` on Linux.
pub fn behind(
    stage: &Stage,
    args: &[&str],
    more: impl FnOnce(&mut tokio::process::Command),
) -> tokio::process::Command {
    let program = stage.command(args);
    let mut command = if cfg!(target_os = "macos") {
        let mut command = tokio::process::Command::new("/usr/bin/sandbox-exec");
        command.args(["-p", "(version 1)(allow default)"]);
        command
    } else {
        let mut command = tokio::process::Command::new("bwrap");
        command.args(["--dev-bind", "/", "/"]);
        more(&mut command);
        command
    };
    command.arg(env!("CARGO_BIN_EXE_blinkcode")).args(args).current_dir(stage.project.path()).env_clear();
    for (name, value) in program.as_std().get_envs() {
        command.env(name, value.unwrap());
    }
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::piped()).kill_on_drop(true);
    command
}
