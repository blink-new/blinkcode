//! `/context` before anything was said: what the person's own setup costs, counted by us, and nothing is sent for it.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{path::Path, sync::Arc, time::Duration};

use blinkcode_models::{estimate_tokens, estimate_tool};
use blinkcode_protocol::ToolSpec;
use blinkcode_testkit::{Key, Reply};
use serde_json::{Value, json};
use support::{person::*, *};
use tokio::sync::Barrier;

/// Instructions, a skill, a hook that adds to the conversation, a server with 300 tools, and one that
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
    assert!(screen.contains("about ") && screen.contains("AGENTS.md"), "{screen}");
    // What is in the servers stands below their cells.
    (0..3).for_each(|_| terminal.press(Key::Down).unwrap());
    let screen = terminal.wait_for("mute   starting").unwrap();
    assert!(screen.contains("big   300 tools"), "{screen}");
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

/// F-0225: a click on the corner opens the map in the middle of a step, and the numbers are there at once. It fills
/// while the agent works, a file that was read twice says so, and nothing of the drawing goes to the model or into the
/// file of the session.
#[tokio::test(flavor = "multi_thread")]
async fn the_map_follows_the_work() {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 60_000)]);
    stage.write("long.txt", &"one more line of the log that nobody reads twice\n".repeat(900));
    let read = |id: &str| {
        let path = stage.project.path().join("long.txt");
        Reply::tool_calls(&[(id, "Read", json!({"file_path": path}))])
    };
    let gates = [(); 2].map(|()| Arc::new(Barrier::new(2)));
    stage.model.push(read("c1").with_usage(4_000, 0, 40));
    stage.model.push(read("c2").with_usage(16_000, 0, 40).waits_at(&gates[0]));
    stage.model.push(Reply::text("It is a log.").with_usage(28_000, 0, 10).waits_at(&gates[1]));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "Read the log twice");
    terminal.wait_until("the second request", |_| stage.asked().len() == 2).unwrap();
    click(&terminal, "% of context used");
    // The model hasn't answered, and the step isn't over.
    let screen = terminal.wait_for("Read long.txt").unwrap();
    assert!(!screen.contains("2 times") && screen.contains("Kept for the summary"), "{screen}");
    gates[0].wait().await;
    let screen = terminal.wait_for("long.txt   2 times").unwrap();
    assert!(!screen.contains("It is a log."), "{screen}");
    gates[1].wait().await;
    terminal.wait_for("28k of 60k used").unwrap();
    close_the_page(&terminal);
    terminal.wait_for("It is a log.").unwrap();
    drop(terminal);

    let sent = stage.asked().iter().map(Value::to_string).collect::<String>();
    assert!(!["█", "▄", "Kept for the summary", "Largest"].iter().any(|words| sent.contains(words)));
    let kept = session_files(&stage);
    assert!(kept.contains("It is a log.") && !kept.contains(r#""type":"context""#), "a look leaves nothing");
}

/// F-0225: `c` on the page summarizes the conversation, and the page shows what is left of it. It takes two of them, and
/// Esc twice goes back to all that was there before.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_on_the_map_makes_room() {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 60_000)]);
    stage.write("long.txt", &"one more line of the log that nobody reads twice\n".repeat(900));
    let path = stage.project.path().join("long.txt");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text("It is a log."));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "Read the log");
    terminal.wait_for("It is a log.").unwrap();
    turn_ends(&terminal);
    stage.model.push(Reply::text("Forty lines a page."));
    say(&terminal, "How long is it?");
    terminal.wait_for("Forty lines a page.").unwrap();
    turn_ends(&terminal);
    say(&terminal, "/context");
    terminal.wait_for("summarizes now and makes about").unwrap();
    // The first one counts once the page could be read.
    terminal
        .wait_until("the first press to count", |screen| {
            let is_asked = screen.contains("c again summarizes");
            if !is_asked {
                terminal.type_text("c").unwrap();
                std::thread::sleep(Duration::from_millis(300));
            }
            is_asked
        })
        .unwrap();
    assert_eq!(stage.asked().len(), 3, "one letter does nothing");
    stage.model.push(Reply::text("The log was read. It says the same thing over and over."));
    terminal.type_text("c").unwrap();
    let screen = terminal.wait_for("Summary of earlier work").unwrap();
    assert!(screen.contains("esc back") && !screen.contains("Read long.txt"), "the page stays: {screen}");
    close_the_page(&terminal);

    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("esc again").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for_marked("How long is it?").unwrap();
    terminal.press(Key::Enter).unwrap();
    // The keys stand there once they count.
    terminal.wait_for("enter choose").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("the way back to be done", |screen| !screen.contains("Forty lines a page.")).unwrap();
    stage.model.push(Reply::text("Nine hundred lines."));
    terminal.press(Key::Ctrl('u')).unwrap();
    say(&terminal, "How many lines?");
    terminal.wait_for("Nine hundred lines.").unwrap();
    let last = stage.asked().last().unwrap().to_string();
    assert!(
        last.contains("one more line of the log") && !last.contains("over and over"),
        "all of it is back"
    );
}

fn session_files(stage: &Stage) -> String {
    fn all(folder: &Path, out: &mut String) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                all(&path, out);
            } else if path.extension().is_some_and(|end| end == "jsonl") {
                out.push_str(&std::fs::read_to_string(path).unwrap_or_default());
            }
        }
    }
    let mut out = String::new();
    all(stage.home.path(), &mut out);
    out
}
