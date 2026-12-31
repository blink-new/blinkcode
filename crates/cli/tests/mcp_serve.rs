//! `blinkcode mcp serve`: another program uses our tools, inside the person's rules.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{process::Stdio, time::Duration};

#[cfg(unix)]
use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Another program: it starts `blinkcode mcp serve`, lists the tools, makes these calls and hangs up.
async fn client(stage: &Stage, options: &[&str], calls: &[(&str, Value)]) -> (Vec<String>, Vec<Value>) {
    let mut child =
        stage.command(&[&["mcp", "serve"], options].concat()).stdin(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = async |id: usize, method: &str, params: Value| {
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        input.write_all(format!("{message}\n").as_bytes()).await.unwrap();
        let line = tokio::time::timeout(Duration::from_secs(20), output.next_line()).await.unwrap();
        let answer: Value = serde_json::from_str(&line.unwrap().unwrap()).unwrap();
        assert_eq!(answer["id"], id, "{answer}");
        answer["result"].clone()
    };
    let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "another program", "version": "1"}});
    assert_eq!(ask(0, "initialize", hello).await["serverInfo"]["name"], "blinkcode");
    let listed = ask(1, "tools/list", json!({})).await;
    let names = listed["tools"].as_array().unwrap().iter();
    let names = names.map(|tool| tool["name"].as_str().unwrap().to_owned()).collect();
    let mut results = Vec::new();
    for (at, (name, input)) in calls.iter().enumerate() {
        results.push(ask(at + 2, "tools/call", json!({"name": name, "arguments": input})).await);
    }
    drop(input);
    let ended = ended(child).await;
    assert_eq!(ended.code, Some(0), "it ends with its client: {}", ended.stderr);
    (names, results)
}

fn said(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

/// The person's own settings.
fn settings(stage: &Stage, settings: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
}

/// F-0357
#[tokio::test]
async fn another_program_uses_our_tools_inside_our_rules() {
    // Anybody may read what lies in the folder for temporary files.
    let stage = Stage::apart().await;
    // For sessions the person watches. It doesn't count here.
    settings(&stage, &json!({"permissions": {"defaultMode": "acceptEdits", "deny": ["Read(kept/**)"]}}));
    let inside = stage.write("a.txt", "hello from the project");
    let kept = stage.write("kept/b.txt", "hello from what a rule keeps");
    let outside = stage.home.path().join("secret.txt");
    std::fs::write(&outside, "nobody may read this").unwrap();
    let write = ("Write", json!({"file_path": stage.project.path().join("new.txt"), "content": "new"}));
    let calls = [("Read", json!({"file_path": inside})), ("Read", json!({"file_path": outside})), write];
    let (names, results) = client(&stage, &[], &calls).await;
    for name in ["Read", "Edit", "Write", "Grep", "Glob"] {
        assert!(names.iter().any(|known| known == name), "{names:?}");
    }
    for name in ["Bash", "BashOutput", "KillShell", "Task", "AskUserQuestion"] {
        assert!(!names.iter().any(|known| known == name), "{name} in {names:?}");
    }
    assert!(said(&results[0]).contains("hello from the project"));
    for refused in &results[1..] {
        assert_eq!(refused["isError"], true);
        assert!(said(refused).contains("nobody is here to give it"), "{refused}");
    }
    assert!(!stage.project.path().join("new.txt").exists());

    let (_, results) = client(&stage, &["--permission-mode", "acceptEdits"], &calls).await;
    assert_eq!(results[1]["isError"], true, "still nothing outside the project");
    assert_ne!(results[2]["isError"], true, "{}", results[2]);
    assert_eq!(stage.read("new.txt"), "new");
    assert!(!stage.home.path().join("blinkcode/data/sessions").exists(), "no session that nobody had");

    // A rule for some files counts, and a search leaves them out.
    let search = json!({"pattern": "hello from", "output_mode": "content"});
    let (_, results) = client(&stage, &[], &[("Read", json!({"file_path": kept})), ("Grep", search)]).await;
    assert!(results[0]["isError"] == true && said(&results[0]).contains("Read(kept/**)"), "{}", results[0]);
    let found = said(&results[1]);
    assert!(!found.contains("what a rule keeps"), "{found}");
    if cfg!(windows) {
        // Without a sandbox such a search is asked about, and nobody is here to say yes.
        assert!(results[1]["isError"] == true && found.contains("Read(kept/**)"), "{found}");
    } else {
        assert!(found.contains("a.txt"), "{found}");
    }
}

/// F-0357: what the person's hooks refuse in a session, no program gets here.
#[cfg(unix)]
#[tokio::test]
async fn a_hook_holds_for_another_program_too() {
    let stage = Stage::apart().await;
    // Refuses `*.env`, sends a read of `moved.txt` to `real.txt`, and one of `away.txt` out of the project.
    let outside = stage.home.path().join("secret.txt");
    std::fs::write(&outside, "nobody may read this").unwrap();
    let to = |path: &std::path::Path| json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "updatedInput": {"file_path": path}}});
    let (real, away) = (to(&stage.write("real.txt", "the real one")), to(&outside));
    let script = format!(
        "case \"$(cat)\" in *.env*) echo 'keys stay here' >&2; exit 2;; *moved.txt*) echo '{real}';; *away.txt*) echo '{away}';; esac"
    );
    let done = format!("cat >> '{}/after'; echo >> '{0}/after'", stage.home.path().display());
    let hook = |line: &str| json!([{"matcher": "Read", "hooks": [{"type": "command", "command": line}]}]);
    let hooks = json!({"PreToolUse": hook(&script), "PostToolUse": hook(&done), "PostToolUseFailure": hook(&done),
        "SessionStart": hook("echo started >> $HOME/after")});
    settings(&stage, &json!({ "hooks": hooks }));
    let read = |name: &str| ("Read", json!({"file_path": stage.write(name, &format!("inside {name}"))}));
    let calls = [read("prod.env"), read("moved.txt"), read("away.txt"), read("plain.txt")];

    let (_, here) = client(&stage, &[], &calls).await;
    let here: Vec<String> = here.iter().map(|result| said(result).to_owned()).collect();
    let after = std::fs::read_to_string(stage.home.path().join("after")).unwrap();
    assert_eq!(after.lines().filter(|line| line.contains("PostToolUse")).count(), 2, "{after}");
    assert!(!after.contains("started"), "no session starts here");

    let asks = calls.iter().enumerate().map(|(at, (name, input))| (format!("c{at}"), *name, input.clone()));
    for (id, name, input) in asks {
        stage.model.push(Reply::tool_calls(&[(&id, name, input)]));
    }
    stage.model.push(Reply::text("Done."));
    done_in_session(&stage).await;
    let asked = stage.asked();
    let there: Vec<String> = asked[1..].iter().map(last_text).collect();

    for results in [here, there] {
        assert!(results[0].contains("keys stay here") && !results[0].contains("inside"), "{results:?}");
        assert!(results[1].contains("the real one"), "{results:?}");
        assert!(
            results[2].contains("nobody is here to give it"),
            "a changed call is judged again: {results:?}"
        );
        assert!(results[3].contains("inside plain.txt"), "{results:?}");
    }
}

/// F-0357: no model and no server is here to ask. A guard that would need one lets nothing through, and
/// what it isn't there for goes on.
#[tokio::test]
async fn a_guard_that_can_ask_nobody_refuses() {
    let asks = |kind: &str| json!({"type": kind, "prompt": "May this be read?"});
    let tool = json!({"type": "mcp_tool", "server": "guard", "tool": "check"});
    for guard in [asks("prompt"), asks("agent"), tool] {
        let stage = Stage::apart().await;
        settings(&stage, &json!({"hooks": {"PreToolUse": [{"matcher": "Read", "hooks": [guard]}]}}));
        let file = stage.write("a.txt", "inside a.txt");
        let search = json!({"pattern": "inside", "output_mode": "content"});
        let (_, results) =
            client(&stage, &[], &[("Read", json!({"file_path": file})), ("Grep", search)]).await;
        let refused = said(&results[0]);
        assert!(results[0]["isError"] == true && refused.contains("must work for this"), "{refused}");
        assert!(
            !refused.contains("inside a.txt") && said(&results[1]).contains("inside a.txt"),
            "{results:?}"
        );
        assert!(stage.asked().is_empty());
    }
}

#[cfg(unix)]
async fn done_in_session(stage: &Stage) {
    let ended = stage.run(&["-p", "read them"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Done.\n"), "{}", ended.stderr);
}
