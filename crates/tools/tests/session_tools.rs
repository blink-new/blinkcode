//! The tools the session answers: to-dos, questions, plans, agents, skills and tool search.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::sync::Arc;

use blinkcode_api::Isolation;
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{Access, TodoStatus, ToolSpec};
use blinkcode_tools::BlinkSearch;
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

    // The form says four. A few more are no reason to refuse four good questions, and nobody reads twenty.
    let many = |count: usize| {
        let options: Vec<_> = (0..count).map(|number| json!({"label": number.to_string()})).collect();
        json!({"questions": [{"question": "Which?", "options": options}]})
    };
    for count in [5, 8] {
        bench.ok("AskUserQuestion", many(count)).await;
        assert_eq!(bench.host.questions.lock().unwrap()[0].options.len(), count);
    }
    let error = bench.err("AskUserQuestion", many(9)).await;
    assert!(error.contains("`questions[0].options` takes at most 4"), "{error}");
    let named = "{question, header, options, multiSelect}";
    assert!(error.contains(named), "{error}");
}

/// A model learns from the form that there are questions with several answers.
#[test]
fn the_whole_form_of_a_question_is_sent() {
    let bench = Bench::new();
    let schema = bench.tool("AskUserQuestion").spec().input_schema.clone();
    let questions = &schema["properties"]["questions"];
    assert_eq!((&questions["minItems"], &questions["maxItems"]), (&json!(1), &json!(4)));
    let (fields, required) = (&questions["items"]["properties"], &questions["items"]["required"]);
    assert_eq!(fields["multiSelect"]["type"], "boolean");
    assert!(fields["header"]["description"].is_string() && fields["multiSelect"]["description"].is_string());
    assert_eq!((&fields["options"]["minItems"], &fields["options"]["maxItems"]), (&json!(2), &json!(4)));
    assert_eq!(*required, json!(["question", "options"]));
    assert_eq!(fields["options"]["items"]["required"], json!(["label"]));
    for ours in ["taken", "quiet", "additionalProperties"] {
        assert!(!schema.to_string().contains(ours), "{ours}: {schema}");
    }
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
    // One that takes longer than a call waits isn't one that doesn't exist.
    bench.host.is_starting.store(true, std::sync::atomic::Ordering::Relaxed);
    let text = bench.ok("ToolSearch", json!({"query": "issues"})).await;
    assert!(text.contains("still starting") && text.contains("ToolSearch again"), "{text}");
    *bench.host.found.lock().unwrap() = vec![ToolSpec {
        name: "mcp__tracker__list".into(),
        description: "List issues.\nMore.".into(),
        input_schema: json!({}),
    }];
    let text = bench.ok("ToolSearch", json!({"query": "issues"})).await;
    let line = r#"{"name":"mcp__tracker__list","description":"List issues.\nMore.","arguments":{}}"#;
    assert_eq!(text, format!("Run these with CallTool:\n{line}"));
    // A model that searches for what stands in its list must not hear that nothing fits.
    let more = ToolSpec { name: "mcp__tracker__add".into(), ..bench.host.found.lock().unwrap()[0].clone() };
    bench.host.found.lock().unwrap().push(more);
    bench.host.listed.lock().unwrap().push("mcp__tracker__add".into());
    let text = bench.ok("ToolSearch", json!({"query": "issues"})).await;
    let listed = "In your list of tools already, so call them directly:\nmcp__tracker__add";
    assert_eq!(text, format!("{listed}\n\nRun these with CallTool:\n{line}"));
}

/// The engine opens such a call before it comes here. One that can't be read gets help.
#[tokio::test]
async fn a_call_without_a_name_is_told_how() {
    let error = Bench::new().call("CallTool", json!({"tool": "x"})).await.unwrap_err().to_string();
    assert!(error.contains(r#"{"name": "mcp__server__tool", "arguments": {…}}"#), "{error}");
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
fn the_tool_list_is_always_the_same() {
    let list = || {
        let bench = Bench::new();
        let specs: Vec<_> = bench.tools.iter().map(|tool| tool.spec().clone()).collect();
        serde_json::to_string(&specs).unwrap()
    };
    assert_eq!(list(), list());
    let bench = Bench::new();
    for tool in &bench.tools {
        let schema = &tool.spec().input_schema;
        assert_eq!(schema["type"], "object");
        let known = schema["properties"].as_object().unwrap();
        assert!(
            schema["required"].as_array().unwrap().iter().all(|n| known.contains_key(n.as_str().unwrap()))
        );
        assert!(!schema.to_string().contains("quiet"), "{schema}");
    }
    assert_eq!(bench.access("TodoWrite", json!({"todos": []})).unwrap(), Access::None);
}

/// All built-in tools are sent from the start, because a list that grew later would cost the whole
/// conversation again. The two for tools of servers come with the first server.
#[test]
fn the_tools_sent_from_the_start_keep_to_their_budget() {
    let often =
        ["Read", "Edit", "Write", "Grep", "Glob", "Bash", "TodoWrite", "AskUserQuestion", "Task", "Skill"];
    let seldom = ["NotebookEdit", "BashOutput", "KillShell", "WebFetch", "WebSearch", "ExitPlanMode"];
    let for_servers = ["ToolSearch", "CallTool"];
    // Without a service that searches there is no `WebSearch`.
    let search = BlinkSearch::new(Net::new(Settings::default()), "http://127.0.0.1:9", async |_| {
        Err("not signed in".into())
    });
    let bench = Bench::with(|options| options.search = vec![Arc::new(search)]);
    for (names, most) in [(&often[..], 1_840), (&seldom, 910), (&for_servers, 250)] {
        let size = |name: &&str| {
            let spec = serde_json::to_string(bench.tool(name).spec()).unwrap();
            (name.to_string(), blinkcode_models::estimate_tokens(&spec))
        };
        let sizes: Vec<(String, u64)> = names.iter().map(size).collect();
        let sum: u64 = sizes.iter().map(|(_, size)| size).sum();
        println!("{sum} tokens: {sizes:?}");
        assert!(sum <= most, "{sum} tokens: {sizes:?}");
    }
}

/// An argument that isn't sent still works, and no error names it.
#[tokio::test]
async fn arguments_that_are_not_advertised_are_understood() {
    let bench = Bench::new();
    bench.write("a.txt", "one\ntwo\nthree\n");
    let grep = bench.tool("Grep").spec().input_schema.to_string();
    assert!(!grep.contains("\"-A\"") && grep.contains("\"-C\""), "{grep}");
    let after = json!({"pattern": "one", "output_mode": "content", "path": "a.txt", "-A": 1});
    assert_eq!(bench.ok("Grep", after).await, "1:one\n2-two");
    let error = bench.err("Grep", json!({"output_mode": "content"})).await;
    assert!(error.contains("-C (whole number)") && error.contains("`pattern` is missing"), "{error}");
    assert!(!error.contains("-A"), "{error}");
}
