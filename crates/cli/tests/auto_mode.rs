//! The mode `auto`, with the real program.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use serde_json::Value;
use support::*;

/// CC-025: anybody can read the rules by which the judge decides, without signing in.
#[tokio::test]
async fn the_rules_of_the_judge_can_be_read() {
    let stage = Stage::new([]).await;
    let run = async |args: &[&str]| {
        let mut command = stage.command(args);
        command.env_remove("BLINK_API_KEY");
        stage.end(command, None).await
    };
    let ended = run(&["auto-mode", "defaults"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    for words in
        ["Stops, unless you named exactly this:", "  destroys: ", "  install: ", "counts as your yes"]
    {
        assert!(ended.stdout.contains(words), "{words} in {}", ended.stdout);
    }
    let ended = run(&["auto-mode", "defaults", "--json"]).await;
    let rules: Value = serde_json::from_str(&ended.stdout).unwrap();
    assert!(rules["stops"]["sends"].is_string() && rules["runs"]["named"].is_string());
    assert!(rules["yes"].as_str().unwrap().contains("names this action and this target"));
}
