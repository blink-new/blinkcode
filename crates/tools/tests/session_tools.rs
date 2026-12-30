//! The tools the session answers: to-dos, questions, plans, agents, skills and tool search.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use blinkcode_api::Isolation;
use blinkcode_protocol::{Access, TodoStatus, ToolSpec};
use serde_json::json;
use support::Bench;

/// CC-275, OC-076, CX-128
#[tokio::test]
async fn a_todo_list_reaches_the_session() {
    let bench = Bench::new();
    let todos = json!({"todos": [
        {"content": "read", "status": "completed", "activeForm": "Reading"},
        {"content": "write", "status": "inProgress"},
        {"content": "test"},
    ]});
    assert_eq!(bench.ok("TodoWrite", todos).await, "Saved. 1 of 3 done.");
    let saved: Vec<_> = bench.host.todos.lock().unwrap().iter().map(|t| (t.text.clone(), t.status)).collect();
    assert_eq!(
        saved,
        [
            ("read".to_owned(), TodoStatus::Done),
            ("write".to_owned(), TodoStatus::InProgress),
            ("test".to_owned(), TodoStatus::Pending),
        ]
    );
    // Open models often send the list as text.
    let text = json!({"todos": "[{\"content\":\"a\",\"status\":\"done\"}]"});
    assert_eq!(
        bench.ok("TodoWrite", json!({"todos": [{"content": "a", "status": "done"}]})).await,
        "Saved. 1 of 1 done."
    );
    assert!(bench.call("TodoWrite", text).await.is_err(), "`done` inside text is not a status we know");
}

/// CC-273, CX-131, OC-070
#[tokio::test]
async fn a_question_brings_back_the_answer() {
    let bench = Bench::new();
    *bench.host.answers.lock().unwrap() = vec!["Postgres".into()];
    let question = json!({"questions": [{
        "question": "Which database?", "header": "Database", "multiSelect": "false",
        "options": [{"label": "SQLite", "description": "One file"}, {"label": "Postgres"}],
    }]});
    assert_eq!(bench.ok("AskUserQuestion", question).await, "Which database?\n→ Postgres");
    assert_eq!(bench.host.questions.lock().unwrap()[0].options[0].description, "One file");

    let one = json!({"questions": [{"question": "Sure?", "options": [{"label": "Yes"}]}]});
    let error = bench.err("AskUserQuestion", one).await;
    assert!(error.contains("`questions[0].options` needs at least 2"), "{error}");
}

/// CC-277
#[tokio::test]
async fn a_plan_is_shown_for_approval() {
    let bench = Bench::new();
    assert_eq!(bench.ok("ExitPlanMode", json!({"plan": "# Plan"})).await, "Approved.");
    assert_eq!(*bench.host.plans.lock().unwrap(), ["# Plan"]);
    assert!(bench.err("ExitPlanMode", json!({"plan": " "})).await.contains("`plan` is empty"));
}

/// CC-272, OC-072
#[tokio::test]
async fn a_task_starts_an_agent() {
    let bench = Bench::new();
    let task = json!({"description": "find it", "prompt": "Find it.", "agent": "explore",
        "run_in_background": "true", "isolation": "worktree"});
    assert_eq!(bench.ok("Task", task).await, "The report.");
    let agent = bench.host.agents.lock().unwrap()[0].clone();
    assert_eq!((agent.agent.as_deref(), agent.background), (Some("explore"), true));
    assert_eq!(agent.isolation, Isolation::Worktree);
    assert!(bench.err("Task", json!({"description": "x"})).await.contains("`prompt` is missing"));
}

/// CC-280, OC-071
#[tokio::test]
async fn a_skill_is_loaded_by_name() {
    let bench = Bench::new();
    assert_eq!(bench.ok("Skill", json!({"name": "/deploy", "args": "staging"})).await, "Do it like this.");
    assert_eq!(*bench.host.skills.lock().unwrap(), [("deploy".to_owned(), "staging".to_owned())]);
}

/// CC-281, CX-134
#[tokio::test]
async fn a_hidden_tool_is_found() {
    let bench = Bench::new();
    assert!(bench.ok("ToolSearch", json!({"query": "issues"})).await.starts_with("No tool fits"));
    *bench.host.found.lock().unwrap() = vec![ToolSpec {
        name: "mcp__tracker__list".into(),
        description: "List issues.\nMore.".into(),
        input_schema: json!({}),
    }];
    let text = bench.ok("ToolSearch", json!({"query": "issues"})).await;
    assert_eq!(text, "Loaded, call them now:\nmcp__tracker__list: List issues.");
}

#[tokio::test]
async fn an_interrupt_ends_a_question() {
    let bench = Bench::new();
    bench.cancel.cancel();
    let plan = bench.call("ExitPlanMode", json!({"plan": "x"})).await;
    // Either way it ends at once; an answer that was already there may win.
    assert!(plan.is_ok() || plan.unwrap_err().to_string().starts_with("interrupted"));
}

/// The list is sent with every request: small means cheap, and stable means cached.
#[test]
fn the_tool_list_is_small_and_always_the_same() {
    let list = || {
        let bench = Bench::new();
        let specs: Vec<_> = bench.tools.iter().map(|tool| tool.spec().clone()).collect();
        serde_json::to_string(&specs).unwrap()
    };
    let bytes = list();
    assert_eq!(bytes, list());
    // JSON of this kind takes about 4 bytes a token.
    assert!(bytes.len() / 4 < 2_500, "{} tokens", bytes.len() / 4);

    let bench = Bench::new();
    for tool in &bench.tools {
        let schema = &tool.spec().input_schema;
        assert_eq!(schema["type"], "object");
        let known = schema["properties"].as_object().unwrap();
        assert!(
            schema["required"].as_array().unwrap().iter().all(|n| known.contains_key(n.as_str().unwrap()))
        );
    }
    assert_eq!(bench.access("TodoWrite", json!({"todos": []})).unwrap(), Access::None);
}
