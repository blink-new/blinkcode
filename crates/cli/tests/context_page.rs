//! `/context` before anything was said: what the person's own setup costs, counted by us, and nothing is sent for it.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_models::{estimate_tokens, estimate_tool};
use blinkcode_protocol::ToolSpec;
use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{person::*, *};

/// Instructions, a skill, a hook that adds to the conversation, a server with a hundred tools, and one that
/// never answers.
async fn with_a_setup() -> (Stage, String) {
    let stage = Stage::new([]).await;
    stage.write("AGENTS.md", &"Name every function after what it gives back. ".repeat(400));
    let skill = stage.home.path().join(".claude/skills/release/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(skill, "---\nname: release\ndescription: Publishes a version.\n---\nDo it.\n").unwrap();
    let hook = json!({"hooks": {"SessionStart": [{"hooks": [
            {"type": "command", "command": "yes 'It is a quiet day.' | head -200"}]}]}});
    let settings = stage.home.path().join(".claude/settings.json");
    std::fs::write(settings, hook.to_string()).unwrap();
    let server = |manner: &str| json!({"command": test_server(), "args": [manner]});
    let servers = json!({"mcpServers": {"big": server("many"), "mute": server("silent")}});
    (stage, servers.to_string())
}

fn tokens_of(report: &Value, kind: &str) -> u64 {
    let parts = report["parts"].as_array().unwrap().iter().filter(|part| part["kind"] == kind);
    parts.map(|part| part["tokens"].as_u64().unwrap()).sum()
}

/// F-0225: what stands there is what the first request then holds.
#[tokio::test]
async fn before_the_first_word_the_context_is_what_would_be_sent() {
    let (stage, servers) = with_a_setup().await;
    let args = ["-p", "/context", "--mcp-config", &servers, "--output-format", "stream-json"];
    let ended = stage.run(&args).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(0), 0), "{}", ended.stderr);
    let shown = ended.lines().into_iter().find(|line| line["type"] == "context").unwrap();
    let report = &shown["report"];
    let parts = report["parts"].as_array().unwrap();
    let sum: u64 = parts.iter().map(|part| part["tokens"].as_u64().unwrap()).sum();
    assert_eq!(Some(sum), report["used"].as_u64(), "the parts add up: {report}");
    assert_eq!(report["is_estimate"], true, "{report}");
    for (kind, least) in
        [("instructions", 3_000), ("server", 300), ("skills", 10), ("tool", 500), ("program", 100)]
    {
        assert!(tokens_of(report, kind) >= least, "{kind}: {report}");
    }
    assert_eq!(report["starting"], json!(["mute"]), "{report}");

    stage.model.push(Reply::text("Hello."));
    let ended = stage.run(&["-p", "hi", "--mcp-config", &servers]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let request = &stage.asked()[0];
    let texts: u64 = request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| estimate_tokens(&text_of(message)))
        .sum();
    let size = |tool: &Value| {
        let tool = &tool["function"];
        let text = |key: &str| tool[key].as_str().unwrap().to_owned();
        let (name, description) = (text("name"), text("description"));
        estimate_tool(&ToolSpec { name, description, input_schema: tool["parameters"].clone() })
    };
    let tools: u64 = request["tools"].as_array().unwrap().iter().map(size).sum();
    let sent = texts + tools;
    assert!(sum.abs_diff(sent) < sent / 10, "{sum} on the page, {sent} in the request: {report}");

    let text = stage.run(&["-p", "/context", "--mcp-config", &servers]).await.stdout;
    assert!(text.starts_with("About ") && text.contains("The MCP server mute is still starting"), "{text}");
}

/// The same at the screen. Looking changes nothing: the first request is the one that somebody sends who hasn't
/// looked, and a server that has started meanwhile comes onto the page by itself.
#[tokio::test(flavor = "multi_thread")]
async fn the_page_has_numbers_before_the_first_word() {
    let (stage, servers) = with_a_setup().await;
    let args = [ASKS, &["--mcp-config", &servers]].concat();
    let terminal = open(&stage, &args, &[]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "/context");
    let screen = terminal.wait_for("mute is starting").unwrap();
    assert!(!screen.contains("0% full") && !screen.contains("0% context"), "{screen}");
    let screen = terminal.wait_for("big").unwrap();
    assert!(screen.contains("about ") && screen.contains("AGENTS.md"), "{screen}");
    assert!(stage.asked().is_empty(), "nothing is sent for it");
    close_the_page(&terminal);
    stage.model.push(Reply::text("Good morning."));
    say(&terminal, "hello");
    terminal.wait_for("Good morning.").unwrap();
    drop(terminal);

    stage.model.push(Reply::text("Good morning."));
    let terminal = open(&stage, &args, &[]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "hello");
    terminal.wait_for("Good morning.").unwrap();
    let asked = stage.asked();
    let of = |request: &Value| (request["tools"].clone(), request["messages"].clone());
    assert_eq!(of(&asked[0]), of(&asked[1]));
}
