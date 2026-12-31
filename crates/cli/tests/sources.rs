//! `--setting-sources`, with files on disk, a hook that really runs, and what arrives at the model.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

/// F-0027
#[tokio::test]
async fn mine_or_the_projects_can_be_left_out_and_refusals_stay() {
    let stage = Stage::new((0..3).map(|_| Reply::text("ok"))).await;
    stage.has_models(&[("mine/model", 200_000), ("project/model", 200_000)]);
    let mine = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
    std::fs::write(mine, r#"{"model": "mine/model", "permissions": {"deny": ["Write"]}}"#).unwrap();
    let mark = stage.project.path().join("mark");
    let hook = json!({"type": "command", "command": "echo ran > mark"});
    let settings = json!({"model": "project/model", "permissions": {"deny": ["Edit"]},
        "hooks": {"UserPromptSubmit": [{"hooks": [hook]}]}});
    stage.write(".blinkcode/settings.json", &settings.to_string());
    stage.write("AGENTS.md", "Words of the project.");
    let run = async |more: &[&str]| {
        std::fs::remove_file(&mark).ok();
        let mut command = stage.command(&[&["-p", "go", "--trust"], more].concat());
        command.env_remove("BLINKCODE_MODEL");
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let request = stage.asked().pop().unwrap();
        let tools = request["tools"].as_array().unwrap();
        for refused in ["Write", "Edit"] {
            assert!(!tools.iter().any(|tool| tool["function"]["name"] == refused), "{more:?}: {refused}");
        }
        let has_words = request["messages"].to_string().contains("Words of the project.");
        (request["model"].as_str().unwrap().to_owned(), has_words, mark.exists())
    };
    assert_eq!(run(&[]).await, ("project/model".into(), true, true));
    assert_eq!(run(&["--setting-sources", "user"]).await, ("mine/model".into(), false, false));
    // The project alone has no model of mine, so without its own it would be the usual one.
    stage.write(".blinkcode/settings.json", r#"{"permissions": {"deny": ["Edit"]}}"#);
    let (model, has_words, _) = run(&["--setting-sources", "project"]).await;
    assert!(model != "mine/model" && has_words, "{model}");

    let ended = stage.run(&["-p", "go", "--setting-sources", "everyone"]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(2), 3));
    assert!(ended.stderr.contains("user, project, local"), "{}", ended.stderr);
}
