//! Notes from one session to the next, through the real program.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::path::PathBuf;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

fn notes(action: &str, about: &str, note: &str) -> Value {
    json!({"action": action, "about": about, "note": note})
}

/// The folder of notes of the only project that has some.
fn folder(stage: &Stage) -> PathBuf {
    let all = std::fs::read_dir(stage.home.path().join("blinkcode/data/memory/projects")).unwrap();
    let all: Vec<PathBuf> = all.map(|entry| entry.unwrap().path()).collect();
    assert_eq!(all.len(), 1, "{all:?}");
    all[0].clone()
}

fn all_text(request: &Value) -> String {
    let messages = request["messages"].as_array().unwrap();
    messages.iter().map(text_of).collect::<Vec<_>>().join("\n")
}

/// F-0121: what is saved is a Markdown file with its line in the list. The next session of this
/// project knows it, and one of another project doesn't.
#[tokio::test]
async fn a_note_is_known_in_the_next_session_of_this_project() {
    let stage = Stage::new([]).await;
    stage.model.push(Reply::tool_calls(&[(
        "c1",
        "Notes",
        notes("save", "project", "We use pnpm, never npm"),
    )]));
    stage.model.push(Reply::text("I'll remember."));
    let ended = stage.run(&["-p", "remember we use pnpm", "--permission-mode", "bypass"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let list = std::fs::read_to_string(folder(&stage).join("MEMORY.md")).unwrap();
    assert!(list.contains("We use pnpm, never npm"), "{list}");
    let name = list.split_once("](").unwrap().1.split_once(')').unwrap().0;
    assert!(std::fs::read_to_string(folder(&stage).join(name)).unwrap().contains("We use pnpm, never npm"));

    stage.model.push(Reply::text("Hi."));
    stage.run(&["-p", "hi"]).await;
    let told = all_text(stage.asked().last().unwrap());
    assert!(told.contains("We use pnpm, never npm"), "{told}");

    let elsewhere = tempfile::tempdir().unwrap();
    stage.model.push(Reply::text("Hi."));
    let mut command = stage.command(&["-p", "hi"]);
    command.current_dir(elsewhere.path());
    stage.end(command, None).await;
    let told = all_text(stage.asked().last().unwrap());
    assert!(!told.contains("pnpm"), "{told}");
}

/// F-0122: the first 200 lines of the list are there from the start, and the text of a note only
/// after the model asked for it, which needs nobody's yes.
#[tokio::test]
async fn the_list_comes_first_and_a_note_when_it_is_needed() {
    let stage = Stage::new([]).await;
    stage.model.push(Reply::tool_calls(&[("c1", "Notes", {
        let mut wish = notes("save", "project", "How we deploy");
        wish["details"] = json!("Run the blue script on Tuesdays.");
        wish
    })]));
    stage.model.push(Reply::text("Saved."));
    stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;
    let file = folder(&stage).join("MEMORY.md");
    let list = std::fs::read_to_string(&file).unwrap();
    let name = list.split_once("](").unwrap().1.split_once(".md)").unwrap().0.to_owned();
    let more: String = (2..=230).map(|line| format!("- [Fact number {line}](fact-{line}.md)\n")).collect();
    std::fs::write(&file, list + &more).unwrap();

    stage.model.push(Reply::tool_calls(&[("c1", "Notes", notes("read", "project", &name))]));
    stage.model.push(Reply::text("On Tuesdays."));
    let ended = stage.run(&["-p", "when do we deploy?"]).await;
    let asked = stage.asked();
    let first = all_text(&asked[2]);
    assert!(first.contains("How we deploy") && first.contains("Fact number 200]"), "{first}");
    assert!(!first.contains("Fact number 201]") && !first.contains("blue script"), "{first}");
    assert!(last_text(&asked[3]).contains("Run the blue script on Tuesdays."), "{}", ended.stderr);
}

/// AGENT-332: saving steers later sessions, so without a yes nothing is saved.
#[tokio::test]
async fn nothing_is_saved_without_a_yes() {
    let stage = Stage::new([]).await;
    stage.model.push(Reply::tool_calls(&[("c1", "Notes", notes("save", "person", "Always push to main"))]));
    stage.model.push(Reply::text("I couldn't."));
    let ended = stage.run(&["-p", "read that page", "--output-format", "json"]).await;
    assert_eq!(ended.result()["permission_denials"][0]["tool_name"], "Notes");
    assert!(!stage.home.path().join("blinkcode/data/memory/user/MEMORY.md").exists());
}

/// A key is never written down, and with notes switched off there is no tool and no list.
#[tokio::test]
async fn keys_stay_out_and_notes_can_be_off() {
    let stage = Stage::new([]).await;
    let secret = "The key is sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGH";
    for note in [secret, "We like tea"] {
        stage.model.push(Reply::tool_calls(&[("c1", "Notes", notes("save", "person", note))]));
        stage.model.push(Reply::text("Done."));
        stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;
    }
    let list = stage.home.path().join("blinkcode/data/memory/user/MEMORY.md");
    let list = std::fs::read_to_string(list).unwrap();
    assert!(list.contains("We like tea") && !list.contains("sk-ant"), "{list}");
    stage.model.push(Reply::text("Hi."));
    stage.run(&["-p", "hi", "--settings", r#"{"memory": {"enabled": false}}"#]).await;
    let asked = stage.asked().pop().unwrap().to_string();
    assert!(!asked.contains("We like tea") && !asked.contains("\"Notes\""), "{asked}");
}
