//! Agents that work for the main one, through the real program.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use blinkcode_testkit::{Key, Reply, look::is_idle};
use serde_json::{Value, json};
use support::*;
use tokio::sync::Barrier;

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
    // Neither gets its answer before both have asked.
    let both = Arc::new(Barrier::new(2));
    stage.model.answer_to("a detail nobody asked about", Reply::text("Three apples.").waits_at(&both));
    stage.model.answer_to("Look for pears.", Reply::text("Two pears.").waits_at(&both));
    stage.model.push(Reply::text("Five."));
    let ended = stage.run(&STREAM).await;
    assert_eq!(ended.result()["result"], "Five.", "{}", ended.stderr);
    let lines = ended.lines();
    let last_start = place(&lines, "agent_started", "a1").max(place(&lines, "agent_started", "a2"));
    let first_end = place(&lines, "agent_finished", "a1").min(place(&lines, "agent_finished", "a2"));
    assert!(last_start < first_end);
    let sent = stage.asked().last().unwrap().to_string();
    assert!(sent.contains("Three apples.") && sent.contains("Two pears."), "{sent}");
    assert!(!sent.contains("a detail nobody asked about"));
    // One address for the whole session, so the provider finds what the agents share in its cache.
    let addresses = |stage: &Stage| -> std::collections::BTreeSet<String> {
        stage.asked().iter().map(|request| request["session_id"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(addresses(&stage).len(), 1, "{:?}", addresses(&stage));

    // The benchmark can switch that off to see what it is worth.
    let stage = Stage::new([start(&[task("c1", json!({"prompt": "Look."}))])]).await;
    stage.model.push(Reply::text("Seen."));
    stage.model.push(Reply::text("Done."));
    let mut command = stage.command(&["-p", "go"]);
    command.env("BLINKCODE_MEASURE", "own-addresses");
    assert_eq!(stage.end(command, None).await.code, Some(0));
    assert_eq!(addresses(&stage).len(), 2, "{:?}", addresses(&stage));
}

/// F-0228: an agent in the background holds up neither the person nor its own result.
#[tokio::test]
async fn the_person_goes_on_while_an_agent_works() {
    let stage = Stage::new([]).await;
    stage.model.push(start(&[task("c1", json!({"prompt": "Dig deep.", "run_in_background": true}))]));
    let gate = Arc::new(Barrier::new(2));
    stage.model.answer_to("Dig deep.", Reply::text("Gold.").waits_at(&gate));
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
    // The request of the agent may come before or after this one.
    assert!(stage.asked().iter().any(|request| last_text(request).contains("two and two")));
    gate.wait().await;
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
    // The two others go on when the test says so.
    let told_and_stopped = Arc::new(Barrier::new(3));
    stage.model.answer_to("Only the red ones.", Reply::text("Red ones."));
    stage.model.answer_to("Apples.", Reply::tool_calls(&[("r1", "Read", read)]).waits_at(&told_and_stopped));
    stage.model.answer_to("Pears.", Reply::text("Never said.").with_pause(Duration::from_secs(600)));
    stage.model.answer_to("Plums.", Reply::text("Blue ones.").waits_at(&told_and_stopped));
    stage.model.push(Reply::text("Done."));
    let mut child = stage
        .command(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    let mut ids = BTreeMap::new();
    for _ in 0..3 {
        let event = talk.until("agent_started").await;
        ids.insert(event["task"].as_str().unwrap().to_owned(), event["id"].as_str().unwrap().to_owned());
    }
    // Words that come before its first request would be a part of that one.
    stage.until_asked(4).await;
    talk.say(
        &json!({"type": "agent_message", "agent_id": ids["Apples."], "text": "Only the red ones."})
            .to_string(),
    )
    .await;
    talk.say(&json!({"type": "agent_stop", "agent_id": ids["Pears."]}).to_string()).await;
    let first = talk.until("agent_finished").await;
    assert_eq!((first["id"].as_str(), &first["ok"]), (Some(ids["Pears."].as_str()), &json!(false)));
    // It was told before the other was stopped, so the words are there by now.
    told_and_stopped.wait().await;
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

/// F-0233: agents work on the model that is set for them, and many at once need a yes, which
/// comes with the price and counts from then on.
#[tokio::test]
async fn many_agents_need_a_yes_and_work_on_their_own_model() {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 200_000), ("test/cheap", 200_000)]);
    let settings = json!({"agents": {"model": "test/cheap", "askAbove": 2}}).to_string();
    let parts = |names: &[&str]| {
        let tasks: Vec<_> =
            names.iter().map(|name| task(name, json!({"prompt": format!("Count the {name}.")}))).collect();
        start(&tasks)
    };
    stage.model.answer_to("Count the ", Reply::text("Seven."));
    let cheap = || stage.asked().iter().filter(|request| request["model"] == "test/cheap").count();
    let args = ["-p", "--output-format", "stream-json", "--input-format", "stream-json", "--attended"];
    let args = [&args[..], &["--settings", &settings]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);

    stage.model.push(parts(&["cats", "dogs", "birds"]));
    stage.model.push(Reply::text("Counted."));
    talk.say(&said("count")).await;
    let asked = talk.until("question_asked").await;
    let words = asked["questions"][0]["question"].as_str().unwrap();
    assert!(
        words.contains("Let 3 agents work") && words.contains("test/cheap at $1 per million input tokens"),
        "{words}"
    );
    assert_eq!(cheap(), 0, "nothing started before the yes");
    let answer = |asked: &Value, words: &str| {
        json!({"type": "answer", "request_id": asked["request_id"], "answers": [words]}).to_string()
    };
    talk.say(&answer(&asked, "Start them")).await;
    assert_eq!(talk.until("result").await["result"], "Counted.");
    assert_eq!(cheap(), 3);

    // Three are fine from now on, and four are not.
    stage.model.push(parts(&["cows", "pigs", "hens"]));
    stage.model.push(parts(&["bees", "ants", "bugs", "eels"]));
    stage.model.push(Reply::text("Some."));
    talk.say(&said("count more")).await;
    let asked = talk.until("question_asked").await;
    let words = asked["questions"][0]["question"].as_str().unwrap();
    assert!(words.contains("Let 4 agents work") && words.contains("Agents have averaged $"), "{words}");
    assert_eq!(cheap(), 6);
    talk.say(&answer(&asked, "At most 2")).await;
    assert_eq!(talk.until("result").await["result"], "Some.");
    assert_eq!(cheap(), 8);
    assert!(
        stage.asked().last().unwrap()["messages"].to_string().contains("This session is limited to 2 agents")
    );
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));

    // Without a person a limit is a limit.
    stage.model.push(parts(&["cats", "dogs", "birds"]));
    stage.model.push(Reply::text("Two of three."));
    let ended = stage.run(&["-p", "count", "--settings", &settings]).await;
    assert_eq!((ended.stdout.as_str(), cheap()), ("Two of three.\n", 10), "{}", ended.stderr);
    assert!(stage.asked().last().unwrap()["messages"].to_string().contains("this run can't ask for it"));
}

/// F-0231: what a rule or a hook refuses to the session is refused to every agent, also when the
/// rule comes while they work, and a question says which agent asks.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_has_no_more_rights_than_the_session() {
    let write = |id: &str, name: &str| {
        Reply::tool_calls(&[(id, "Write", json!({"file_path": name, "content": "x"}))])
    };
    let settings = |rules: Value| {
        let guard = "case \"$(cat)\" in *guarded*) echo 'Not this file.' >&2; exit 2;; esac";
        let hook = json!([{"matcher": "Write", "hooks": [{"type": "command", "command": guard}]}]);
        json!({"permissions": rules, "hooks": {"PreToolUse": hook}}).to_string()
    };
    let stage = Stage::new([]).await;
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, settings(json!({}))).unwrap();
    stage.model.push(start(&[task("c1", json!({"prompt": "Write three files."}))]));
    stage.model.answer_to("Write three files.", write("w1", "guarded.txt"));
    stage.model.answer_to("Not this file.", write("w2", "asked.txt"));
    let gate = Arc::new(Barrier::new(2));
    stage.model.answer_to("Created asked.txt", write("w3", "late.txt").waits_at(&gate));
    stage.model.answer_to("Your rule `Edit(late.txt)` refuses ", Reply::text("Two were refused."));
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--attended"];
    let args = [&args[..], &["--permission-mode", "default"]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;

    let question = talk.either(&["permission_requested"]).await;
    assert_eq!(
        (question["agent_id"].as_str(), &question["call"]["id"]),
        (Some("a1"), &json!("w2")),
        "{question}"
    );
    let yes = json!({"type": "permission", "request_id": question["request_id"], "decision": {"decision": "allow"}});
    talk.say(&yes.to_string()).await;
    stage.until_asked(4).await;
    std::fs::write(&file, settings(json!({"deny": ["Edit(late.txt)"]}))).unwrap();
    gate.wait().await;
    talk.until("result").await;
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
    let there = |name: &str| stage.project.path().join(name).exists();
    assert_eq!((there("guarded.txt"), there("asked.txt"), there("late.txt")), (false, true, false));
}

/// AGENT-039: an agent can say what it likes. What it changed, and what it could not, is told by us.
#[tokio::test]
async fn what_an_agent_changed_is_told_by_us() {
    // In `/tmp` an agent may write.
    let stage = Stage::apart().await;
    let write = |name: &str| json!({"file_path": name, "content": "x\n"});
    let outside = stage.home.path().join("outside.ts");
    stage.model.push(start(&[task("c1", json!({"prompt": "Make both files."}))]));
    let calls = [("w1", "Write", write("src/a.ts")), ("w2", "Write", write(outside.to_str().unwrap()))];
    stage.model.push(Reply::tool_calls(&calls));
    stage.model.push(Reply::text("I made src/a.ts and outside.ts."));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--permission-mode", "acceptEdits"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(stage.project.path().join("src/a.ts").exists() && !outside.exists());
    let report = last_text(&stage.asked().pop().unwrap());
    let a = std::path::Path::new("src").join("a.ts");
    let facts = format!("It changed 1 file: {}. It tried to change 1 file and could not: ", a.display());
    assert!(report.contains(&facts) && report.contains("outside.ts.\n\n<agent-report"), "{report}");
}

/// AGENT-098, AGENT-100: twenty agents work when the program is killed. The next one shows none of them as
/// running, the model hears which were cut off, and one call goes on with an agent that has the same
/// rights as before and remembers its work.
#[tokio::test]
async fn agents_of_a_killed_program_can_be_gone_on_with() {
    let stage = Stage::new([]).await;
    let file = stage.write("plums.txt", "seven plums");
    // More than will ever wait there, so it never opens.
    let never = Arc::new(Barrier::new(100));
    let tasks: Vec<_> = (0..20)
        .map(|n| {
            let kind = if n == 1 { "explore" } else { "general" };
            let more = json!({"prompt": format!("Count basket {n}."), "description": format!("basket {n}"), "subagent_type": kind});
            task(&format!("c{n}"), more)
        })
        .collect();
    stage.model.push(start(&tasks));
    stage.model.answer_to("Count basket 0.", Reply::text("Three."));
    let read = Reply::tool_calls(&[("r1", "Read", json!({"file_path": file}))]);
    stage.model.answer_to("Count basket 1.", read);
    stage.model.answer_to("seven plums", Reply::text("never").waits_at(&never));
    for n in 2..20 {
        stage.model.answer_to(&format!("Count basket {n}."), Reply::text("never").waits_at(&never));
    }
    // All have a place, because nobody can say who comes first.
    let args = [&STREAM[..], &["--settings", r#"{"agents": {"parallel": 20}}"#]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    let id = talk.until("session_started").await["session_id"].as_str().unwrap().to_owned();
    // They get their names in the order in which they happen to begin, and the first can be done before the last
    // one starts.
    let (mut names, mut done) = (BTreeMap::new(), Vec::new());
    while names.len() < 20 || done.is_empty() {
        let event = talk.either(&["agent_started", "agent_finished"]).await;
        let id = event["id"].as_str().unwrap().to_owned();
        if event["type"] == "agent_started" {
            names.insert(event["name"].as_str().unwrap().to_owned(), id);
        } else {
            done.push(id);
        }
    }
    assert_eq!(done, [names["basket 0"].clone()]);
    let done = done.remove(0);
    // The main one, twenty agents, and basket 1 after it has read.
    stage.until_asked(1 + 20 + 1).await;
    child.kill().await.unwrap();
    child.wait().await.unwrap();

    let before = stage.asked().len();
    let more = json!({"description": "plums", "prompt": "How many was it?", "resume": names["basket 1"]});
    stage.model.push(Reply::tool_calls(&[("again", "Task", more)]));
    stage.model.answer_to("How many was it?", Reply::text("Seven plums."));
    stage.model.push(Reply::text("Seven."));
    let ended = stage.run(&["-p", "go on", "--output-format", "stream-json", "--resume", &id]).await;
    let lines = ended.lines();
    let cut_off = lines.iter().filter(|line| {
        line["type"] == "agent_finished" && line["summary"] == "It was cut off when the program ended."
    });
    let cut_off: BTreeSet<&str> = cut_off.map(|line| line["id"].as_str().unwrap()).collect();
    let others: BTreeSet<&str> = names.values().map(String::as_str).filter(|id| *id != done).collect();
    assert_eq!(cut_off, others, "{}", ended.stderr);
    assert_eq!(ended.result()["result"], "Seven.");

    let asked = &stage.asked()[before..];
    let told = last_text(&asked[0]);
    let named = |basket: usize| {
        let title = format!("basket {basket}");
        told.contains(&format!("{} ({title})", names[&title]))
    };
    assert!(!named(0) && (1..20).all(named) && told.contains("were cut off."), "{told}");
    let again = &asked[1];
    let remembers = again["messages"].to_string();
    assert!(remembers.contains("Count basket 1.") && remembers.contains("seven plums"), "{remembers}");
    assert!(remembers.contains("How many was it?"), "{remembers}");
    assert!(tools(again).contains(&"Read") && !tools(again).contains(&"Write"), "{:?}", tools(again));
}

/// AGENT-081: agents end with the session, and the person reads it on the way out. After a resume
/// the model knows which, and can go on with them.
#[tokio::test(flavor = "multi_thread")]
async fn agents_at_work_end_with_the_session_and_the_person_hears_it() {
    let stage = Stage::new([]).await;
    let never = Arc::new(Barrier::new(100));
    let tasks: Vec<_> = (0..3)
        .map(|n| {
            let prompt = format!("Count basket {n}.");
            stage.model.answer_to(&prompt, Reply::text("never").waits_at(&never));
            let more =
                json!({"prompt": prompt, "description": format!("basket {n}"), "run_in_background": true});
            task(&format!("c{n}"), more)
        })
        .collect();
    stage.model.push(start(&tasks));
    stage.model.push(Reply::text("They count."));
    let mut terminal = person::open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    person::say(&terminal, "count them");
    terminal.wait_for("They count.").unwrap();
    stage.until_asked(5).await;
    // While a turn runs, the same keys stop it.
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("ctrl+c again leaves").unwrap();
    terminal.press(Key::Ctrl('c')).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    let screen = terminal.screen();
    assert!(screen.contains("3 agents were still at work and have been stopped."), "{screen}");
    let id = screen.split("--resume ").nth(1).unwrap().split_whitespace().next().unwrap().to_owned();

    stage.model.push(Reply::text("Yes."));
    let ended = stage.run(&["-p", "and now?", "--resume", &id]).await;
    assert_eq!(ended.stdout, "Yes.\n", "{}", ended.stderr);
    let told = last_text(&stage.asked().pop().unwrap());
    assert!(
        (0..3).all(|n| told.contains(&format!("(basket {n})"))) && told.contains("were cut off"),
        "{told}"
    );
    stage.model.push(Reply::text("Yes."));
    stage.run(&["-p", "and now?", "--resume", &id]).await;
    let told = last_text(&stage.asked().pop().unwrap());
    assert!(!told.contains("were cut off"), "said once: {told}");
}

/// One that goes on after a kill gets the rights that hold now: the tools its kind has today, the
/// mode and the rules of this run. When its kind is gone, nobody knows what it may do, and it stays
/// where it is.
#[tokio::test]
async fn an_agent_that_goes_on_has_the_rights_of_today() {
    let stage = Stage::new([]).await;
    let file = stage.write("plums.txt", "seven plums");
    let kind = |tools: &[&str]| {
        json!({"maker": {"description": "Makes files.", "prompt": "You make files.", "tools": tools}})
            .to_string()
    };
    let never = Arc::new(Barrier::new(100));
    let more = json!({"prompt": "Write down the plums.", "subagent_type": "maker"});
    stage.model.push(start(&[task("c1", more)]));
    let read = Reply::tool_calls(&[("r1", "Read", json!({"file_path": file}))]);
    stage.model.answer_to("Write down the plums.", read);
    stage.model.answer_to("seven plums", Reply::text("never").waits_at(&never));
    let all = kind(&["Read", "Write", "Bash"]);
    let args = [&STREAM[..], &["--permission-mode", "bypass", "--agents", &all]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    let id = talk.until("session_started").await["session_id"].as_str().unwrap().to_owned();
    stage.until_asked(3).await;
    assert!(tools(&stage.asked()[2]).contains(&"Bash"), "it had it before");
    child.kill().await.unwrap();
    child.wait().await.unwrap();

    let again = || {
        Reply::tool_calls(&[(
            "again",
            "Task",
            json!({"description": "x", "prompt": "Go on.", "resume": "a1"}),
        )])
    };
    let write = json!({"file_path": "notes.txt", "content": "seven"});
    stage.model.push(again());
    stage.model.answer_to("Go on.", Reply::tool_calls(&[("w", "Write", write)]));
    stage.model.answer_to("Not allowed", Reply::text("I may not."));
    stage.model.push(Reply::text("Done."));
    let less = kind(&["Read", "Write"]);
    let before = stage.asked().len();
    let resume = ["-p", "go on", "--resume", &id, "--permission-mode", "default"];
    let ended = stage.run(&[&resume[..], &["--agents", &less]].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(!stage.project.path().join("notes.txt").exists());
    let asked = &stage.asked()[before..];
    let now = asked.iter().find(|request| last_text(request).contains("Go on.")).unwrap();
    assert!(now["messages"].to_string().contains("seven plums"), "{now}");
    assert!(tools(now).contains(&"Write") && !tools(now).contains(&"Bash"), "{:?}", tools(now));

    stage.model.push(again());
    stage.model.push(Reply::text("Done."));
    stage.run(&resume).await;
    let refused = last_text(&stage.asked().pop().unwrap());
    assert!(refused.contains("Agent a1 was of the kind maker, which is gone."), "{refused}");
}

/// Two agents take their time. What the person writes meanwhile reaches the model before either is done, and
/// both reports come later.
#[tokio::test]
async fn the_person_is_heard_while_agents_work() {
    let stage = Stage::new([]).await;
    let gate = Arc::new(Barrier::new(3));
    stage.model.push(start(&[
        task("c1", json!({"prompt": "Look for apples."})),
        task("c2", json!({"prompt": "Look for pears."})),
    ]));
    stage.model.answer_to("Look for apples.", Reply::text("Red ones.").waits_at(&gate));
    stage.model.answer_to("Look for pears.", Reply::text("Green ones.").waits_at(&gate));
    stage.model.answer_to("What time is it?", Reply::text("Noon."));
    let mut child = stage
        .command(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    stage.until_asked(3).await;
    let words = json!({"type": "prompt", "parts": [{"type": "text", "text": "What time is it?"}]});
    talk.say(&words.to_string()).await;
    // Both agents still wait for their model here.
    stage.until_asked(4).await;
    assert_eq!(last_text(&stage.asked()[3]), "What time is it?");
    stage.model.answer_to("Red ones.", Reply::text("Apples are red."));
    stage.model.answer_to("Green ones.", Reply::text("And pears are green."));
    gate.wait().await;
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
    let all: String = stage.asked().iter().map(last_text).collect();
    assert!(all.contains("Red ones.") && all.contains("Green ones."), "{all}");
}

/// F-0238, CC-054: more instructions reach every agent, also one with a copy of the conversation, and
/// not the main one.
#[tokio::test]
async fn every_agent_gets_more_instructions_and_the_main_one_does_not() {
    let stage = Stage::new([]).await;
    let file = stage.write("more.md", "Spell colour with a u.\n");
    let fork = task("c2", json!({"prompt": "Sum it up.", "subagent_type": "fork"}));
    stage.model.push(start(&[task("c1", json!({"prompt": "Look for paint."})), fork]));
    stage.model.answer_to("Look for paint.", Reply::text("Red."));
    stage.model.answer_to("Sum it up.", Reply::text("All of it."));
    stage.model.push(Reply::text("Done."));
    let more = ["--append-agent-prompt-file", file.to_str().unwrap(), "--append-agent-prompt", "Be brief."];
    let ended = stage.run(&[&["-p", "go"][..], &more].concat()).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let asked = stage.asked();
    let has_both = |request: &Value| {
        let text = request["messages"].to_string();
        text.contains("Spell colour with a u.") && text.contains("Be brief.")
    };
    let of_agents: Vec<bool> = asked
        .iter()
        .filter(|request| matches!(last_text(request), text if text.contains("Look for paint.") || text.contains("Sum it up.")))
        .map(has_both)
        .collect();
    assert_eq!(of_agents, [true, true]);
    assert!(!has_both(&asked[0]) && !has_both(asked.last().unwrap()));
}

/// AGENT-130: one agent wants to throw away what isn't committed, while another has changed files in the
/// same folder. The question says whose work it is.
#[tokio::test]
async fn a_question_that_can_cost_the_work_of_others_says_so() {
    let stage = Stage::new([]).await;
    let both = [task("1", json!({"prompt": "Dig."})), task("2", json!({"prompt": "Tidy up."}))];
    stage.model.push(start(&both));
    let write = json!({"file_path": "dug.txt", "content": "deep"});
    stage.model.answer_to("Dig.", Reply::tool_calls(&[("0", "Write", write)]));
    let wrote = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    let discard = json!({"command": "git checkout -- ."});
    stage.model.answer_to("Tidy up.", Reply::tool_calls(&[("0", "Bash", discard)]).waits_at(&wrote));
    // Both are still at work when it asks.
    let long = Reply::text("Never whole.").with_pause(std::time::Duration::from_secs(600));
    stage.model.answer_to("Created", long);
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--attended"];
    let args = [&args[..], &["--permission-mode", "acceptEdits"]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    let mut ids = std::collections::BTreeMap::new();
    for _ in 0..2 {
        let event = talk.until("agent_started").await;
        ids.insert(event["task"].as_str().unwrap().to_owned(), event["id"].as_str().unwrap().to_owned());
    }
    talk.until_anybody("tool_finished").await;
    wrote.wait().await;
    let question = talk.until_anybody("permission_requested").await;
    let reason = question["reason"].as_str().unwrap();
    assert!(question["call"]["arguments"].as_str().unwrap().contains("git checkout -- ."), "{question}");
    assert!(reason.contains(&format!("{} (1 file)", ids["Dig."])), "{reason}");
    talk.say(r#"{"type":"interrupt"}"#).await;
    talk.until("result").await;
    talk.finish().await;
    ended(child).await;
}

/// AGENT-017: the folder of the session is gone, so no agent begins in another one instead.
#[cfg(unix)]
#[tokio::test]
async fn no_agent_starts_where_no_folder_is() {
    let mut stage = Stage::new([]).await;
    stage.project = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let gate = Arc::new(Barrier::new(2));
    stage.model.push(start(&[task("c1", json!({"prompt": "Look around."}))]).waits_at(&gate));
    stage.model.push(Reply::text("The folder is gone."));
    let child = stage.command(&["-p", "go", "--permission-mode", "bypass"]).spawn().unwrap();
    stage.until_asked(1).await;
    std::fs::remove_dir_all(stage.project.path()).unwrap();
    gate.wait().await;
    let ended = ended(child).await;
    assert_eq!(ended.stdout, "The folder is gone.\n", "{}", ended.stderr);
    let asked = stage.asked();
    assert_eq!(asked.len(), 2, "no agent asked a model");
    let told = last_text(&asked[1]);
    assert!(told.contains("no longer exists"), "{told}");
}

/// AGENT-134: the folder in which an agent works is deleted by another one. Its next command doesn't
/// run somewhere else.
#[cfg(unix)]
#[tokio::test]
async fn a_command_whose_folder_is_gone_runs_nowhere_else() {
    let stage = Stage::new([]).await;
    std::fs::create_dir(stage.project.path().join("sub")).unwrap();
    let bash = |id: &str, command: &str| Reply::tool_calls(&[(id, "Bash", json!({"command": command}))]);
    stage.model.push(start(&[task("c1", json!({"prompt": "Work below."}))]));
    stage.model.push(bash("b1", "cd sub"));
    // Here another one deletes it.
    let deletes = json!({"description": "x", "prompt": "Delete it.", "run_in_background": false});
    stage.model.push(Reply::tool_calls(&[("c2", "Task", deletes)]));
    stage.model.push(bash("b2", "rmdir sub"));
    stage.model.push(Reply::text("Deleted."));
    stage.model.push(bash("b3", "touch here"));
    stage.model.push(Reply::text("It is gone."));
    stage.model.push(Reply::text("Done."));
    let settings = r#"{"agents": {"depth": 2}}"#;
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass", "--settings", settings]).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let got = last_text(&stage.asked()[6]);
    assert!(got.contains("is gone") && got.contains("Nothing was run."), "{got}");
    assert!(!stage.project.path().join("here").exists());
}

/// AGENT-037: one result that is larger than all the agent can read. It gets a part, hears how much
/// is missing and where it is, and the next request fits.
#[cfg(unix)]
#[tokio::test]
async fn a_result_larger_than_the_window_of_an_agent_is_cut() {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 32_000)]);
    let log: String = (0..200_000).map(|n| format!("{n:06} one more line of it\n")).collect();
    stage.write("big.log", &log);
    stage.model.push(start(&[task("c1", json!({"prompt": "Read the log."}))]));
    let cat = json!({"command": "cat big.log"});
    stage.model.push(Reply::tool_calls(&[("b1", "Bash", cat)]));
    stage.model.push(Reply::text("Long."));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let next = stage.asked()[2].clone();
    let got = last_text(&next);
    assert!(blinkcode_models::estimate_tokens(&next.to_string()) < 32_000 - 8_000, "{} bytes", got.len());
    assert!(got.contains("MB left out."), "it says how much is missing");
    let place = got.split("The whole output is in ").nth(1).unwrap().split_whitespace().next().unwrap();
    assert_eq!(std::fs::metadata(place).unwrap().len(), log.len() as u64, "the whole is there: {place}");
}

/// Some models count the ids of their calls from the start in every conversation. Three agents that
/// read and write at the same time with the same ids get what each of them asked for.
#[tokio::test]
async fn agents_whose_calls_have_the_same_ids_keep_apart() {
    let stage = Stage::new([]).await;
    let together = Arc::new(Barrier::new(3));
    let tasks: Vec<_> = (0..3)
        .map(|n| {
            let from = stage.write(&format!("in{n}.txt"), &format!("plum{n}"));
            let read = Reply::tool_calls(&[("r", "Read", json!({"file_path": from}))]);
            let write = json!({"file_path": format!("out{n}.txt"), "content": format!("made {n}")});
            stage.model.answer_to(&format!("Fill basket {n}."), read.waits_at(&together));
            let write = Reply::tool_calls(&[("w", "Write", write)]).waits_at(&together);
            stage.model.answer_to(&format!("plum{n}"), write);
            task(&format!("c{n}"), json!({"prompt": format!("Fill basket {n}.")}))
        })
        .collect();
    stage.model.push(start(&tasks));
    stage.model.answer_to("Created out", Reply::text("It is full."));
    stage.model.answer_to("is done", Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--permission-mode", "acceptEdits"]).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    for n in 0..3 {
        assert_eq!(stage.read(&format!("out{n}.txt")), format!("made {n}"));
    }
    assert_eq!(stage.asked().len(), 1 + 3 * 3 + 1, "nobody had to ask twice");
}

/// AGENT-157: where a shell is belongs to one agent.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_that_changes_its_folder_moves_nobody_else() {
    let stage = Stage::new([]).await;
    std::fs::create_dir(stage.project.path().join("sub")).unwrap();
    let bash = |id: &str, command: &str| Reply::tool_calls(&[(id, "Bash", json!({"command": command}))]);
    let here = stage.project.path().canonicalize().unwrap().display().to_string();
    stage.model.push(start(&[task("c1", json!({"prompt": "Go below."}))]));
    stage.model.push(bash("b1", "cd sub"));
    stage.model.push(bash("b2", "pwd"));
    stage.model.push(Reply::text("I am below."));
    stage.model.push(bash("b3", "pwd"));
    stage.model.push(start(&[task("c2", json!({"prompt": "Where are you?"}))]));
    stage.model.push(bash("b4", "pwd"));
    stage.model.push(Reply::text("At the top."));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let at = |request: usize| last_text(&asked[request]).trim().to_owned();
    assert_eq!((at(3), at(5), at(7)), (format!("{here}/sub"), here.clone(), here));
}

/// The conversation was summarised. The model still knows which agent is done and can be asked, and what runs
/// in the background, so it asks that one and starts no new one.
#[cfg(unix)]
#[tokio::test]
async fn after_a_summary_the_model_knows_whom_it_can_ask() {
    let stage = Stage::new([]).await;
    stage.model.push(start(&[task("c1", json!({"prompt": "Look for apples.", "subagent_type": "explore"}))]));
    stage.model.push(Reply::text("Red ones."));
    let server = json!({"command": "exec sleep 600", "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("c2", "Bash", server)]));
    stage.model.push(Reply::text("Both are there."));
    let mut child = stage
        .command(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"])
        .args(["--permission-mode", "bypass"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("Find apples and start the server")).await;
    let first = talk.until("agent_started").await["id"].as_str().unwrap().to_owned();
    talk.until("result").await;
    stage.model.push(Reply::text("The apples are red."));
    talk.say(r#"{"type":"compact"}"#).await;
    talk.until("compacted").await;
    stage.model.push(start(&[task("c3", json!({"prompt": "What do they cost?", "resume": first}))]));
    stage.model.push(Reply::text("Two dollars."));
    stage.model.push(Reply::text("Two dollars each."));
    talk.say(&said("And their price?")).await;
    let again = talk.until("agent_started").await;
    assert_eq!(again["id"].as_str(), Some(first.as_str()), "the same one");
    assert_eq!(talk.until("result").await["result"], "Two dollars each.");
    // A run would wait for the server.
    child.kill().await.unwrap();

    let asked = stage.asked();
    let record = asked.iter().find(|request| last_text(request).contains("And their price?")).unwrap();
    let record = record["messages"].to_string();
    assert!(record.contains(&format!("- {first} (explore): Look for apples.")), "{record}");
    assert!(record.contains("Still running in the background:") && record.contains("shell_1"), "{record}");
    let of_agent = asked.iter().find(|request| last_text(request).contains("What do they cost?")).unwrap();
    assert!(of_agent["messages"].to_string().contains("Red ones."), "it remembers its work");
}

/// F-0151, CC-691, AGENT-117: what an agent's file takes away is not in its request, in whatever case
/// and by whoever's name it was written. A name with a wrong letter is said at the start.
#[tokio::test]
async fn an_agent_gets_the_tools_its_file_names() {
    let kinds =
        ["loose", "strict", "typo"].map(|kind| task(kind, json!({"prompt": kind, "subagent_type": kind})));
    let replies = kinds.iter().flat_map(|kind| [start(std::slice::from_ref(kind)), Reply::text("ok")]);
    let stage = Stage::new(replies.chain([Reply::text("Done.")])).await;
    let agent = |name: &str, head: &str| {
        let folder = stage.home.path().join(".claude/agents");
        std::fs::create_dir_all(&folder).unwrap();
        let text = format!("---\nname: {name}\ndescription: x\n{head}\n---\nYou look.");
        std::fs::write(folder.join(format!("{name}.md")), text).unwrap();
    };
    agent("loose", "disallowed_tools: bash, MultiEdit, Web*");
    agent("strict", "tools: read, GREP");
    agent("typo", "tools: Read, Gerp");
    let ended = stage.run(&STREAM).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let line = "No tool is called `Gerp`. Did you mean `Grep`? It doesn't get Grep.";
    assert_eq!(ended.stderr.matches(line).count(), 1, "{}", ended.stderr);
    let asked = stage.asked();
    let loose = tools(&asked[1]);
    assert!(loose.contains(&"Read") && loose.contains(&"Write"), "{loose:?}");
    assert!(!loose.iter().any(|tool| ["Bash", "Edit", "WebFetch", "WebSearch"].contains(tool)), "{loose:?}");
    let mut strict = tools(&asked[3]);
    strict.sort_unstable();
    assert_eq!((strict, tools(&asked[5])), (vec!["Grep", "Read"], vec!["Read"]));
    // The names we look for in such files are the ones there are.
    let all = ended.lines()[0]["tools"].as_array().unwrap().clone();
    let unknown = all.iter().filter(|name| !blinkcode_config::TOOLS.contains(&name.as_str().unwrap()));
    assert_eq!(unknown.count(), 0, "{all:?}");
}

/// F-0150, F-0160: an agent whose file is made while the session runs is heard of and can be started in it. When the
/// file is changed the next one works by the new words, and when it is deleted there is none.
#[tokio::test]
async fn a_file_made_in_a_session_is_an_agent_in_it() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let mut child = stage
        .command(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("Hi.")).await;
    talk.until("result").await;
    let file = stage.home.path().join(".claude/agents/critic.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let text = |prompt: &str| format!("---\nname: critic\ndescription: Finds faults.\n---\n{prompt}");
    for prompt in ["You find faults.", "You find them twice."] {
        std::fs::write(&file, text(prompt)).unwrap();
        stage.model.push(start(&[task("c", json!({"prompt": "Look.", "subagent_type": "critic"}))]));
        stage.model.push(Reply::text("None."));
        stage.model.push(Reply::text("All is well."));
        talk.say(&said("Is it good?")).await;
        assert_eq!(talk.until("result").await["result"], "All is well.");
        let asked = stage.asked();
        let of_agent = asked.iter().rev().find(|request| request["messages"].to_string().contains(prompt));
        assert!(of_agent.is_some(), "nobody was told: {prompt}");
    }
    std::fs::remove_file(&file).unwrap();
    stage.model.push(Reply::text("There is none."));
    talk.say(&said("And now?")).await;
    talk.until("result").await;
    child.kill().await.unwrap();

    let asked = stage.asked();
    let last = asked.last().unwrap()["messages"].to_string();
    let lists: Vec<&str> = last.split("The agents have changed").skip(1).collect();
    // The second change was to what it is told, which the one who starts it doesn't read.
    assert!(lists.first().unwrap().contains("critic: Finds faults."), "{last}");
    assert!(!lists.last().unwrap().contains("critic: Finds faults."), "{last}");
}

/// F-0152, CC-692: the requests of an agent have the model and the effort of its file, and those of the
/// session stay as they are.
#[tokio::test]
async fn an_agent_has_its_own_model_and_effort() {
    let replies =
        [start(&[task("t", json!({"prompt": "Look.", "subagent_type": "deep"}))]), Reply::text("ok")];
    let stage = Stage::new(replies.into_iter().chain([Reply::text("Done.")])).await;
    let row = |id: &str| {
        json!({"id": id, "type": "language", "context_window": 200_000, "max_tokens": 8_000,
            "modalities": {"input": ["text"]}, "supported_parameters": ["tools", "reasoning"],
            "reasoning_options": [{"type": "effort", "values": ["low", "high"]}],
            "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 1.0},
                       {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]})
    };
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": [row(MODEL), row("test/other")]})));
    let folder = stage.home.path().join(".claude/agents");
    std::fs::create_dir_all(&folder).unwrap();
    let text = "---\nname: deep\ndescription: x\nmodel: test/other\neffort: high\n---\nThink.";
    std::fs::write(folder.join("deep.md"), text).unwrap();
    let ended = stage.run(&["-p", "go", "--effort", "low"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let of = |request: &Value| {
        let text = request.to_string();
        let effort = ["\"low\"", "\"high\""].map(|word| text.contains(word));
        (request["model"].as_str().unwrap().to_owned(), effort)
    };
    let (ours, theirs) = ((MODEL.to_owned(), [true, false]), ("test/other".to_owned(), [false, true]));
    assert_eq!([of(&asked[0]), of(&asked[1]), of(&asked[2])], [ours.clone(), theirs, ours]);
}

/// F-0151: a model that was trained on patches has one tool in the place of `Edit` and `Write`. An agent's
/// file doesn't know of it, and what it says about those two holds for that one.
#[tokio::test]
async fn limits_on_edits_hold_for_patches_too() {
    let [reader, editor] =
        ["reader", "editor"].map(|kind| task(kind, json!({"prompt": kind, "subagent_type": kind})));
    let patch = |id: &str, more: &str| {
        let change = "*** Update File: a.txt\n@@\n-one\n+two\n";
        let patch = format!("*** Begin Patch\n{change}{more}*** End Patch");
        Reply::tool_calls(&[(id, "apply_patch", json!({"patch": patch}))])
    };
    let stage = Stage::new([
        start(&[reader]),
        Reply::text("ok"),
        start(&[editor]),
        patch("p1", "*** Add File: new.txt\n+x\n"),
        patch("p2", "*** Delete File: b.txt\n"),
        patch("p3", "*** Update File: b.txt\n*** Move to: c.txt\n@@\n-b\n+c\n"),
        patch("p4", ""),
        Reply::text("ok"),
        Reply::text("Done."),
    ])
    .await;
    stage.write("a.txt", "one\n");
    stage.write("b.txt", "b\n");
    let folder = stage.home.path().join(".claude/agents");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, head) in [("reader", "disallowedTools: Write"), ("editor", "tools: Read, Edit")] {
        let text = format!("---\nname: {name}\ndescription: x\n{head}\n---\nYou look.");
        std::fs::write(folder.join(format!("{name}.md")), text).unwrap();
    }
    stage.model.route("/mine/models", Reply::json(json!({"data": []})));
    let place = json!({"baseUrl": format!("{}/mine", stage.model.url()), "protocol": "chat"});
    let settings = json!({"providers": {"mine": place}}).to_string();
    let args =
        ["-p", "go", "--settings", &settings, "--model", "mine:gpt-5.5", "--permission-mode", "bypass"];
    let ended = stage.run(&args).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    assert!(tools(&asked[0]).contains(&"apply_patch"), "{:?}", tools(&asked[0]));
    let reader = tools(&asked[1]);
    assert!(!reader.contains(&"apply_patch"), "{reader:?} {}", last_text(&asked[1]));
    let mut editor = tools(&asked[3]);
    editor.sort_unstable();
    assert_eq!(editor, ["Read", "apply_patch"]);
    // It has no `Write`, so it makes, moves and deletes nothing, and such a patch does none of its parts.
    for refused in asked[4..7].iter().map(last_text) {
        assert!(
            refused.contains("has `Edit` and no `Write`") && refused.contains("Nothing was changed"),
            "{refused}"
        );
    }
    assert_eq!((stage.read("a.txt"), stage.read("b.txt")), ("two\n".to_owned(), "b\n".to_owned()));
    assert!(!stage.project.path().join("new.txt").exists() && !stage.project.path().join("c.txt").exists());
    assert!(
        !last_text(&asked[7]).contains("no `Write`"),
        "the last one only edits: {}",
        last_text(&asked[7])
    );
}
