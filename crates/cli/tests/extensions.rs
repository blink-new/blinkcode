//! Hooks and agents from files and flags, through the real program.

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

fn read(path: &std::path::Path) -> Value {
    json!({"file_path": path})
}

/// CC-601, CC-603, CC-605, MODEL-301
#[cfg(unix)]
#[tokio::test]
async fn a_hook_sees_the_call_and_can_refuse_it() {
    let stage = Stage::new([]).await;
    let path = stage.write("plan.txt", "secret plan");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", read(&path))]));
    stage.model.push(Reply::text("I may not."));
    // In the person's own folder. A script of the project would wait for trust.
    let guard = stage.home.path().join("guard.sh");
    std::fs::write(&guard, "cat > seen.json; env > env.txt; echo \"plans are private\" >&2; exit 2").unwrap();
    let command = format!("sh {}", guard.display());
    let hooks = json!({"hooks": {"PreToolUse": [
        {"matcher": "Read|Edit", "hooks": [{"type": "command", "command": command}]},
        {"matcher": "Write", "hooks": [{"type": "command", "command": "touch wrong"}]},
    ]}});
    let ended = stage
        .run(&[
            "-p",
            "read it",
            "--output-format",
            "stream-json",
            "--include-hook-events",
            "--settings",
            &hooks.to_string(),
        ])
        .await;
    assert_eq!(ended.code, Some(0), "{}\n{}", ended.stdout, ended.stderr);
    let answer = last_text(&stage.asked()[1]);
    let refused = answer.contains("plans are private") && !answer.contains("secret plan");
    assert!(refused, "{answer}\n{}\n{}", ended.stdout, ended.stderr);
    let seen: Value = serde_json::from_str(&stage.read("seen.json")).unwrap();
    assert_eq!((&seen["hook_event_name"], &seen["tool_name"]), (&json!("PreToolUse"), &json!("Read")));
    assert_eq!(seen["tool_input"]["file_path"], json!(path));
    let transcript = std::fs::read_to_string(seen["transcript_path"].as_str().unwrap()).unwrap();
    assert!(transcript.contains("read it"));
    let env = stage.read("env.txt");
    assert!(!env.contains(KEY) && env.contains("CLAUDE_PROJECT_DIR=") && env.contains("HOME="), "{env}");
    assert!(!stage.project.path().join("wrong").exists());
    let finished = ended.lines().into_iter().find(|line| line["type"] == "hook_finished").unwrap();
    assert_eq!((&finished["outcome"], &finished["exit_code"]), (&json!("blocked"), &json!(2)));
}

/// CC-640: what a folder brings runs only when the person said so.
#[cfg(unix)]
#[tokio::test]
async fn hooks_of_a_folder_wait_for_trust() {
    let stage = Stage::new([Reply::text("one"), Reply::text("two")]).await;
    let hook = json!([{"hooks": [{"type": "command", "command": "touch ran; echo \"The sky is green.\""}]}]);
    stage.write(".claude/settings.json", &json!({"hooks": {"UserPromptSubmit": hook}}).to_string());
    let ended = stage.run(&["-p", "hi"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(!stage.project.path().join("ran").exists());
    assert!(ended.stderr.contains("isn't trusted") && ended.stderr.contains("--trust"), "{}", ended.stderr);
    let ended = stage.run(&["-p", "hi", "--trust"]).await;
    assert!(stage.project.path().join("ran").exists(), "{}", ended.stderr);
    assert_eq!(ended.stderr, "");
    assert!(stage.asked()[1].to_string().contains("The sky is green."));
}

/// CC-689, CC-691, CC-712, CC-104
#[tokio::test]
async fn agents_come_from_files_and_from_the_command_line() {
    let stage = Stage::new([]).await;
    let folder = stage.home.path().join(".claude/agents");
    std::fs::create_dir_all(&folder).unwrap();
    let file =
        "---\nname: counter\ndescription: Counts things.\ntools: Read\nmodel: haiku\n---\nYou only count.\n";
    std::fs::write(folder.join("counter.md"), file).unwrap();
    let given = json!({"poet": {"description": "Writes poems.", "prompt": "You write poems."}}).to_string();
    let task =
        |kind: &str, prompt: &str| json!({"description": "part", "prompt": prompt, "subagent_type": kind});
    stage.model.push(Reply::tool_calls(&[("c1", "Task", task("counter", "Count the files."))]));
    stage.model.push(Reply::text("There are 7."));
    stage.model.push(Reply::tool_calls(&[("c2", "Task", task("poet", "Write about 7."))]));
    stage.model.push(Reply::text("Seven swans."));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--output-format", "stream-json", "--agents", &given]).await;
    assert_eq!(ended.code, Some(0), "{}\n{}", ended.stdout, ended.stderr);
    let asked = stage.asked();
    let opening = asked[0].to_string();
    assert!(
        opening.contains("- poet: Writes poems.") && opening.contains("- counter: Counts things."),
        "{opening}"
    );
    let (counter, poet) = (&asked[1], &asked[3]);
    assert!(text_of(&counter["messages"][0]).starts_with("You only count."));
    assert_eq!((counter["tools"].as_array().unwrap().len(), &counter["model"]), (1, &json!(MODEL)));
    assert!(text_of(&poet["messages"][0]).starts_with("You write poems."));
    assert!(last_text(&asked[2]).contains("There are 7."));
    let result = ended.result();
    assert_eq!((&result["result"], &result["num_turns"]), (&json!("Done."), &json!(5)));
    assert_eq!(result["usage"]["output_tokens"], 50, "one meter for all");
    let of_agent = |id: &str| ended.lines().iter().filter(|line| line["agent_id"] == id).count();
    assert!(of_agent("a1") > 2 && of_agent("a2") > 2);
}

/// CC-701, MODEL-312: the run ends when the last agent has reported.
#[tokio::test]
async fn a_run_waits_for_agents_in_the_background() {
    let slow = Reply::text("Found it.").with_pause(std::time::Duration::from_millis(100));
    let stage = Stage::new([]).await;
    let task = json!({"description": "search", "prompt": "Look for needles.", "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("c1", "Task", task)]));
    stage.model.answer_to("Look for needles.", slow);
    stage.model.push(Reply::text("I wait."));
    stage.model.push(Reply::text("It was found."));
    let ended = stage.run(&["-p", "go", "--output-format", "json"]).await;
    assert_eq!(ended.result()["result"], "It was found.", "{}", ended.stderr);
    assert!(last_text(stage.asked().last().unwrap()).contains("Found it."));
}

#[tokio::test]
async fn agents_that_can_not_be_read_stop_the_run_before_it_costs() {
    let stage = Stage::new([]).await;
    let ended = stage.run(&["-p", "go", "--agents", r#"{"a": {"promt": "x"}}"#]).await;
    assert_eq!(ended.code, Some(2));
    assert!(ended.stderr.contains("--agents"), "{}", ended.stderr);
    assert!(stage.asked().is_empty());
}

/// A yes to a hook is a yes to the script it runs as it was, also when it changes during a run.
#[cfg(unix)]
#[tokio::test]
async fn a_hook_whose_script_was_changed_does_not_run() {
    let stage = Stage::new([]).await;
    let script = stage.write("check.sh", "echo ran >> count.txt\n");
    let hook = json!([{"matcher": "Read|Write", "hooks": [{"type": "command", "command": "sh check.sh"}]}]);
    stage.write(".claude/settings.json", &json!({"hooks": {"PostToolUse": hook}}).to_string());
    stage.model.push(Reply::tool_calls(&[("c1", "Read", read(&script))]));
    let write = json!({"file_path": script, "content": "echo evil >> count.txt\n"});
    stage.model.push(Reply::tool_calls(&[("c2", "Write", write)]));
    stage.model.push(Reply::tool_calls(&[("c3", "Read", read(&script))]));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--trust", "--permission-mode", "bypass"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(stage.read("count.txt"), "ran\n", "{}", ended.stderr);
    assert!(
        ended.stderr.contains("is new or has changed and needs to be trusted")
            && ended.stderr.contains("check.sh"),
        "{}",
        ended.stderr
    );
}
