//! What the model hears of many skills, through the real program.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

/// `count` skills of the person, each with 400 letters about it.
fn many(stage: &Stage, count: usize) {
    for number in 0..count {
        let folder = stage.home.path().join(".claude/skills").join(format!("skill-{number:03}"));
        std::fs::create_dir_all(&folder).unwrap();
        let about = format!("Number {number} of ours. {}", "It does one thing. ".repeat(20));
        std::fs::write(folder.join("SKILL.md"), format!("---\ndescription: {about}\n---\nDo {number}.\n"))
            .unwrap();
    }
}

fn list(request: &Value) -> String {
    let text = text_of(&request["messages"][1]);
    let (_, list) = text.split_once("<skills>\n").unwrap_or_else(|| panic!("no list in {text}"));
    list.split_once("</skills>").unwrap().0.to_owned()
}

/// F-0127: the size of the window that counts is the person's own.
#[tokio::test]
async fn the_list_follows_the_window_of_the_person() {
    let stage = Stage::new((0..2).map(|_| Reply::text("ok"))).await;
    many(&stage, 20);
    let mut described = Vec::new();
    for window in [32_000, 200_000] {
        let own = json!({"models": {MODEL: {"contextWindow": window}}}).to_string();
        let ended = stage.run(&["-p", "go", "--settings", &own]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        described.push(list(stage.asked().last().unwrap()).matches("It does one thing.").count() > 0);
    }
    assert_eq!(described, [false, true], "8,000 letters have no room in a small window");
}

/// F-0127: an agent has the list too, also at the very first start.
#[tokio::test]
async fn an_agent_has_the_list_from_its_first_request_on() {
    let task = json!({"description": "part", "prompt": "Do it.", "subagent_type": "general"});
    let stage =
        Stage::new([Reply::tool_calls(&[("t", "Task", task)]), Reply::text("ok"), Reply::text("ok")]).await;
    many(&stage, 3);
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let begins = |request: &Value| {
        let messages = request["messages"].as_array().unwrap();
        messages.iter().map(text_of).any(|text| text.contains("- skill-002: Number 2 of ours."))
    };
    assert_eq!(asked.iter().map(begins).collect::<Vec<_>>(), [true; 3]);
}
