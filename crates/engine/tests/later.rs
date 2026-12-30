//! Tools that are only named at first, and come in when they are wanted.

mod support;

use std::sync::Arc;

use blinkcode_api::ToolOutput;
use support::*;

fn stage(scripts: impl IntoIterator<Item = Script>) -> Stage {
    let search = FakeTool::new("ToolSearch", |input, context| {
        let found = context.session.find_tools(input["query"].as_str().unwrap_or_default());
        Ok(ToolOutput::text(format!("{} loaded", found.len())))
    });
    let mut stage = Stage::new(scripts).with(search);
    stage.opening = Some("<environment>\nx\n</environment>".into());
    stage.later_tools = vec![Arc::new(FakeTool::echo("WebFetch")), Arc::new(FakeTool::echo("NotebookEdit"))];
    stage
}

fn sent(stage: &Stage) -> Vec<Vec<String>> {
    stage
        .requests()
        .iter()
        .map(|request| request.tools.iter().map(|tool| tool.name.clone()).collect())
        .collect()
}

#[tokio::test]
async fn a_tool_is_named_first_and_sent_once_it_was_found() {
    let stage = stage([
        call(&[("s", "ToolSearch", r#"{"query":"select:WebFetch"}"#)]),
        call(&[("w", "WebFetch", r#"{"url":"x"}"#)]),
        say("done"),
    ]);
    stage.play("go").await;
    let opening = stage.requests()[0].messages[0].plain_text();
    assert!(opening.contains("loaded by ToolSearch or by calling them: WebFetch, NotebookEdit"), "{opening}");
    let search = vec!["ToolSearch".to_owned()];
    let both = vec!["ToolSearch".to_owned(), "WebFetch".to_owned()];
    assert_eq!(sent(&stage), [search, both.clone(), both]);
    assert!(!results(&stage.requests()[2])[0].is_error);
}

#[tokio::test]
async fn a_call_to_a_tool_that_was_only_named_runs_at_once() {
    let stage = stage([call(&[("n", "NotebookEdit", r#"{"cell":1}"#)]), say("done")]);
    stage.play("go").await;
    let result = &results(&stage.requests()[1])[0];
    assert!(!result.is_error && text_of(result).contains("cell"));
    assert_eq!(sent(&stage)[1], ["ToolSearch", "NotebookEdit"]);
}
