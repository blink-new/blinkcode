//! Agents that work for the main one, through the real program.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::time::Duration;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const STREAM: [&str; 4] = ["-p", "--output-format", "stream-json", "go"];

fn task(id: &str, more: Value) -> (String, Value) {
    let mut input = json!({"description": "part"});
    input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    (id.to_owned(), input)
}

fn start(tasks: &[(String, Value)]) -> Reply {
    let calls: Vec<(&str, &str, Value)> =
        tasks.iter().map(|(id, input)| (id.as_str(), "Task", input.clone())).collect();
    Reply::tool_calls(&calls)
}

/// An answer that takes about this long.
fn slow(text: &str, time: u64) -> Reply {
    let pieces = text.split_inclusive(' ').count() as u64 + 3;
    Reply::text(text).with_pause(Duration::from_millis(time / pieces))
}

fn place(lines: &[Value], kind: &str, id: &str) -> usize {
    lines
        .iter()
        .position(|line| line["type"] == kind && line["id"] == id)
        .unwrap_or_else(|| panic!("no {kind} {id}"))
}

fn tools(request: &Value) -> Vec<&str> {
    let tools = request["tools"].as_array().map(Vec::as_slice).unwrap_or_default();
    tools.iter().map(|tool| tool["function"]["name"].as_str().unwrap()).collect()
}

/// F-0226, F-0227: two agents work at the same time, and only their results come back.
#[tokio::test]
async fn agents_work_side_by_side_and_bring_back_results() {
    let stage = Stage::new([]).await;
    let file = stage.write("a.txt", "a detail nobody asked about");
    stage.model.push(start(&[
        task("c1", json!({"prompt": "Look for apples."})),
        task("c2", json!({"prompt": "Look for pears."})),
    ]));
    let read = Reply::tool_calls(&[("r1", "Read", json!({"file_path": file}))]);
    stage.model.answer_to("Look for apples.", read);
    stage.model.answer_to("a detail nobody asked about", slow("Three apples.", 400));
    stage.model.answer_to("Look for pears.", slow("Two pears.", 400));
    stage.model.push(Reply::text("Five."));
    let ended = stage.run(&STREAM).await;
    assert_eq!(ended.result()["result"], "Five.", "{}", ended.stderr);
    let lines = ended.lines();
    let last_start = place(&lines, "agent_started", "a1").max(place(&lines, "agent_started", "a2"));
    let first_end = place(&lines, "agent_finished", "a1").min(place(&lines, "agent_finished", "a2"));
    let both_work = |id: &str| lines[last_start..first_end].iter().any(|line| line["agent_id"] == id);
    assert!(last_start < first_end && both_work("a1") && both_work("a2"));
    let sent = stage.asked().last().unwrap().to_string();
    assert!(sent.contains("Three apples.") && sent.contains("Two pears."), "{sent}");
    assert!(!sent.contains("a detail nobody asked about"));
}

/// F-0228: an agent in the background holds up neither the person nor its own result.
#[tokio::test]
async fn the_person_goes_on_while_an_agent_works() {
    let stage = Stage::new([]).await;
    stage.model.push(start(&[task("c1", json!({"prompt": "Dig deep.", "run_in_background": true}))]));
    stage.model.answer_to("Dig deep.", slow("Gold.", 900));
    stage.model.push(Reply::text("It digs."));
    stage.model.push(Reply::text("Four."));
    stage.model.push(Reply::text("Gold was found."));
    let mut child = stage
        .command(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("dig")).await;
    talk.until("turn_finished").await;
    talk.say(&said("What is two and two?")).await;
    talk.until("turn_finished").await;
    let asked = stage.asked();
    assert!(last_text(&asked[3]).contains("two and two") && !asked[3].to_string().contains("Gold."));
    talk.until("agent_finished").await;
    talk.until("turn_finished").await;
    assert!(last_text(stage.asked().last().unwrap()).contains("Gold."));
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// F-0229: the kinds that only look can't change a file.
#[tokio::test]
async fn agents_to_search_plan_and_work_are_there_from_the_start() {
    let stage = Stage::new([]).await;
    for kind in ["explore", "plan", "general"] {
        stage
            .model
            .push(start(&[task("c1", json!({"prompt": format!("As {kind}."), "subagent_type": kind}))]));
        stage.model.push(Reply::text("Done."));
        stage.model.push(Reply::text("Good."));
        let ended = stage.run(&["-p", "go"]).await;
        assert_eq!(ended.stdout, "Good.\n", "{}", ended.stderr);
        let asked = stage.asked();
        let agent = &asked[asked.len() - 2];
        assert!(last_text(agent).contains(&format!("As {kind}.")));
        let changes =
            tools(agent).iter().any(|tool| matches!(*tool, "Edit" | "Write" | "NotebookEdit" | "Patch"));
        assert_eq!(changes, kind == "general", "{kind}: {:?}", tools(agent));
    }
}

/// F-0232: one more than the limit waits, and one level deeper is refused.
#[tokio::test]
async fn the_settings_limit_how_many_agents_and_how_deep() {
    let stage = Stage::new([]).await;
    let settings = json!({"agents": {"parallel": 1, "depth": 1}}).to_string();
    stage.model.push(start(&[task("c1", json!({"prompt": "One."})), task("c2", json!({"prompt": "Two."}))]));
    stage.model.answer_to("One.", start(&[task("d1", json!({"prompt": "Deeper."}))]));
    stage.model.answer_to("Do this part yourself", slow("First.", 200));
    stage.model.answer_to("Two.", slow("Second.", 200));
    stage.model.push(Reply::text("Both."));
    let ended = stage.run(&[&STREAM[..], &["--settings", &settings]].concat()).await;
    assert_eq!(ended.result()["result"], "Both.", "{}", ended.stderr);
    let lines = ended.lines();
    let works = |id: &str| -> Vec<usize> {
        let of_agent = lines.iter().enumerate().filter(|(_, line)| line["agent_id"] == id);
        of_agent.map(|(at, _)| at).collect()
    };
    let (one, two) = (works("a1"), works("a2"));
    assert!(one.last() < two.first() || two.last() < one.first(), "they never overlap: {one:?} {two:?}");
    assert!(!lines.iter().any(|line| line["id"] == "a3"));
    let refusal = stage.asked().iter().map(last_text).find(|text| text.contains("Do this part yourself"));
    assert!(refusal.is_some_and(|text| text.contains("only 1 deep")));
}

/// F-0234: an agent that is done can be asked more, and remembers its work.
#[tokio::test]
async fn a_finished_agent_gets_more_work() {
    let stage = Stage::new([]).await;
    stage.model.push(start(&[task("c1", json!({"prompt": "Count the apples."}))]));
    stage.model.push(Reply::text("There are three."));
    stage.model.push(start(&[task("c2", json!({"prompt": "And the pears?", "resume": "a1"}))]));
    stage.model.push(Reply::text("Two."));
    stage.model.push(Reply::text("Five."));
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!(ended.stdout, "Five.\n", "{}", ended.stderr);
    let asked = stage.asked();
    assert!(last_text(&asked[2]).contains("`resume` set to a1"));
    let again = asked[3]["messages"].as_array().unwrap();
    let earlier = asked[1]["messages"].as_array().unwrap();
    assert_eq!(again[..earlier.len()], earlier[..], "the start of its requests stays the same");
    assert!(
        asked[3].to_string().contains("There are three.") && last_text(&asked[3]).contains("And the pears?")
    );
}

/// F-0235: the person speaks to one agent, or stops one, and the others don't notice.
#[tokio::test]
async fn one_agent_is_told_something_and_another_is_stopped() {
    let stage = Stage::new([]).await;
    let file = stage.write("a.txt", "the list of apples");
    let names = ["Apples.", "Pears.", "Plums."];
    let all: Vec<_> =
        names.iter().zip(["c1", "c2", "c3"]).map(|(name, id)| task(id, json!({"prompt": name}))).collect();
    stage.model.push(start(&all));
    let read = json!({"file_path": file});
    stage.model.answer_to("Only the red ones.", Reply::text("Red ones."));
    stage.model.answer_to(
        "Apples.",
        Reply::tool_calls(&[("r1", "Read", read)]).with_pause(Duration::from_millis(150)),
    );
    stage.model.answer_to("Pears.", slow("Never said.", 5_000));
    stage.model.answer_to("Plums.", slow("Blue ones.", 700));
    stage.model.push(Reply::text("Done."));
    let mut child = stage
        .command(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    let mut ids = std::collections::BTreeMap::new();
    for _ in 0..3 {
        let event = talk.until("agent_started").await;
        ids.insert(event["task"].as_str().unwrap().to_owned(), event["id"].as_str().unwrap().to_owned());
    }
    talk.say(
        &json!({"type": "agent_message", "agent_id": ids["Apples."], "text": "Only the red ones."})
            .to_string(),
    )
    .await;
    talk.say(&json!({"type": "agent_stop", "agent_id": ids["Pears."]}).to_string()).await;
    let first = talk.until("agent_finished").await;
    assert_eq!((first["id"].as_str(), &first["ok"]), (Some(ids["Pears."].as_str()), &json!(false)));
    talk.until("turn_finished").await;
    let asked = stage.asked();
    let told: Vec<&Value> =
        asked.iter().filter(|request| request.to_string().contains("Only the red ones.")).collect();
    assert!(!told.is_empty() && told.iter().all(|request| request.to_string().contains("Apples.")));
    let end = last_text(asked.last().unwrap());
    let results = asked.last().unwrap().to_string();
    assert!(results.contains("Red ones.") && results.contains("Blue ones."), "{end}");
    assert!(results.contains("was stopped by the person") && !results.contains("Never said."));
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// F-0056, F-0216, F-0218: one meter and one limit for all.
#[tokio::test]
async fn agents_spend_from_the_same_budget() {
    let stage = Stage::new([]).await;
    let tasks: Vec<_> =
        (0..6).map(|n| task(&format!("c{n}"), json!({"prompt": format!("Part {n}.")}))).collect();
    stage.model.push(start(&tasks));
    // 100 tokens in and 10 out: 0.00015 dollars each.
    for n in 0..6 {
        stage.model.answer_to(&format!("Part {n}."), Reply::text("Ready."));
    }
    stage.model.push(Reply::text("All."));
    let ended = stage.run(&["-p", "go", "--output-format", "json"]).await;
    let result = ended.result();
    assert_eq!((&result["num_turns"], &result["total_cost_usd"]), (&json!(8), &json!(0.0012)), "{result}");
    assert_eq!(result["usage"]["input_tokens"], 800);
    assert_eq!(result["receipt"]["cost"]["usd"], 0.0012);

    // A cent for each, of five. What a call will cost at least is set aside before it is sent.
    let stage = Stage::new([start(&tasks)]).await;
    let usage = json!({"prompt_tokens": 4_000, "completion_tokens": 1_200, "total_tokens": 5_200});
    let words = json!({"choices": [{"index": 0, "delta": {"content": "Ready."}, "finish_reason": "stop"}]});
    for n in 0..6 {
        let dear = Reply::chunks(vec![words.clone(), json!({"choices": [], "usage": usage})]);
        stage.model.answer_to(&format!("Part {n}."), dear);
    }
    let args = ["-p", "go", "--output-format", "json", "--max-budget-usd", "0.05"];
    let ended = stage.run(&args).await;
    let result = ended.result();
    assert_eq!((ended.code, &result["reason"]), (Some(6), &json!("budget_limit")), "{result}");
    let spent = result["total_cost_usd"].as_f64().unwrap();
    assert!(spent <= 0.05 && spent > 0.03, "{spent}");
    assert!(stage.asked().len() < 7, "the last ones were not started");
}

/// F-0236, AGENT-097: a provider reads the copy from its cache, because it is the same byte for byte.
#[tokio::test]
async fn an_agent_goes_on_from_a_copy_of_the_conversation() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "a long finding");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    let task = json!({"description": "sum up", "prompt": "Sum up the finding.", "subagent_type": "fork"});
    stage.model.push(Reply::tool_calls(&[("c2", "Task", task)]));
    stage.model.push(Reply::text("It is long."));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "Study a.txt"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Done.\n"), "{}", ended.stderr);
    let asked = stage.asked();
    let messages = |n: usize| asked[n]["messages"].as_array().unwrap().clone();
    let (parent, copy) = (messages(1), messages(2));
    assert_eq!(copy[..parent.len()], parent[..], "it begins with what was sent before");
    assert_eq!((copy.len(), &asked[2]["tools"]), (parent.len() + 1, &asked[1]["tools"]));
    let last = last_text(&asked[2]);
    assert!(last.contains("Sum up the finding.") && last.contains("started for one piece of side work"));
    assert!(last_text(&asked[3]).contains("It is long."));
}
