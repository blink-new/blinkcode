//! A swarm as a person has it in front of them: the real program in a real terminal.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]
// Commands need the sandbox, which Windows doesn't have.
#![cfg(unix)]

mod support;

use std::time::Duration;

use blinkcode_testkit::{Key, Reply, Terminal};
use serde_json::json;
use support::{person::*, *};

const LEAD: &str = "You split one large job";
const REVIEWER: &str = "You are the first to see it as a whole";

/// Three parts, the last after the others. Each writes one file, where its check looks for `good`.
fn proposes(stage: &Stage) {
    let part = |name: &str, after: &[&str]| {
        json!({"name": name, "goal": format!("Write {name}."), "files": [format!("{name}.txt")],
               "check": format!("grep -q good {name}.txt"), "after": after})
    };
    let tasks = json!([part("apples", &[]), part("pears", &[]), part("jam", &["apples", "pears"])]);
    stage.model.answer_to(LEAD, Reply::tool_calls(&[("p1", "ProposePlan", json!({"tasks": tasks}))]));
    let nothing = json!({"findings": [], "summary": "It fits together."});
    stage.model.answer_to(REVIEWER, Reply::tool_calls(&[("f1", "ReportFindings", nothing)]));
}

fn writes(name: &str) -> Reply {
    let input = json!({"file_path": format!("{name}.txt"), "content": "good\n"});
    Reply::tool_calls(&[("w1", "Write", input)])
}

fn does(stage: &Stage, name: &str, replies: impl IntoIterator<Item = Reply>) {
    stage.model.answer_conversation(&format!("# Your part: {name}\n"), replies);
}

fn waits(stage: &Stage, gate: &str) -> Reply {
    let command = format!("until [ -e '{}' ]; do sleep 0.02; done", stage.home.path().join(gate).display());
    Reply::tool_calls(&[("b1", "Bash", json!({"command": command}))])
}

fn open_gate(stage: &Stage, gate: &str) {
    std::fs::write(stage.home.path().join(gate), "").unwrap();
}

/// The program, once it knows what its models cost.
async fn ready(stage: &Stage) -> Terminal {
    let terminal = open(stage, &[], &[]);
    terminal.wait_for("Model    model").unwrap();
    let knows = || stage.model.requests().iter().any(|request| request.path.ends_with("/models"));
    while !knows() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    terminal
}

fn files(stage: &Stage) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(stage.project.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// F-0240, F-0246: the plan with its price asks first; then the line under the prompt counts the
/// parts that landed and the list shows each of them, with nothing but the keyboard on 80×24;
/// and the result comes when the person takes it.
#[tokio::test(flavor = "multi_thread")]
async fn from_the_job_to_the_result() {
    let stage = Stage::new([]).await;
    proposes(&stage);
    does(&stage, "apples", [writes("apples"), Reply::text("Done.")]);
    does(&stage, "pears", [waits(&stage, "pears"), writes("pears"), Reply::text("Done.")]);
    does(&stage, "jam", [writes("jam"), Reply::text("Done.")]);
    let terminal = ready(&stage).await;
    terminal.resize(24, 80).unwrap();
    say(&terminal, "/swarm Make jam");
    terminal.wait_for("A plan of 3 parts, up to 3 at the same time").unwrap();
    let screen = terminal.screen();
    for words in ["apples.txt", "Start 3 agents, at most $3.00", "Change the plan"] {
        assert!(screen.contains(words), "{words} is missing in\n{screen}");
    }
    assert_eq!((stage.asked().len(), files(&stage).len()), (1, 0), "only the lead was asked");

    // A key counts once the question has been there for a moment.
    std::thread::sleep(Duration::from_millis(600));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("1 of 3 landed").unwrap();
    say(&terminal, "/swarm");
    terminal.wait_for("Make jam").unwrap();
    terminal
        .wait_until("each part in its state", |screen| {
            let row = |name: &str, state: &str| {
                screen.lines().any(|line| line.contains(name) && line.contains(state))
            };
            row("✓ apples", "landed, +1 −0") && row("· jam", "waits for pears") && row("▸ pears", "")
        })
        .unwrap();
    terminal.press(Key::Escape).unwrap();
    open_gate(&stage, "pears");
    let after = terminal.wait_for("3 of 3 landed").unwrap();
    assert!(after < Duration::from_secs(10));
    terminal.wait_for("The swarm is done: 3 of 3 landed").unwrap();
    assert_eq!(files(&stage).len(), 0, "nothing is in the project before it is taken");
    say(&terminal, "/swarm apply");
    terminal.wait_for("3 files have changed in your folder").unwrap();
    assert_eq!(files(&stage), ["apples.txt", "jam.txt", "pears.txt"]);
}

/// F-0240: Esc leaves everything as it was.
#[tokio::test(flavor = "multi_thread")]
async fn esc_leaves_everything_as_it_was() {
    let stage = Stage::new([]).await;
    proposes(&stage);
    let terminal = ready(&stage).await;
    say(&terminal, "/swarm Make jam");
    terminal.wait_for("Start 3 agents").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("The plan is gone. Nothing was started.").unwrap();
    assert_eq!((stage.asked().len(), files(&stage).len()), (1, 0));
    assert!(!stage.home.path().join("blinkcode/data-swarms").exists());
}

/// F-0242: the person is told why, and their words are ready for one agent.
#[tokio::test(flavor = "multi_thread")]
async fn a_small_job_goes_to_one_agent() {
    let stage = Stage::new([Reply::text("Fixed the typo.")]).await;
    let alone = json!({"one_agent": "It is one word."});
    stage.model.answer_to(LEAD, Reply::tool_calls(&[("p1", "ProposePlan", alone)]));
    let terminal = ready(&stage).await;
    say(&terminal, "/swarm Fix the typo");
    terminal.wait_for("No swarm: It is one word. One agent can do it.").unwrap();
    terminal.wait_for("› Fix the typo").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Fixed the typo.").unwrap();
    assert_said(stage.asked().last().unwrap(), "Fix the typo");
}

/// AGENT-123: a question says which worker asks, one yes is for one call, and the others go on
/// meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_names_its_worker_and_holds_up_nobody_else() {
    let stage = Stage::new([]).await;
    proposes(&stage);
    // Leaving the sandbox is always a question.
    let leaves = |id: &str| {
        let input = json!({"command": format!("echo {id}"), "unconfined_reason": "It needs the network."});
        Reply::tool_calls(&[(id, "Bash", input)])
    };
    does(&stage, "apples", [writes("apples"), Reply::text("Done.")]);
    does(&stage, "pears", [leaves("one"), leaves("two"), writes("pears"), Reply::text("Done.")]);
    does(&stage, "jam", [writes("jam"), Reply::text("Done.")]);
    let terminal = ready(&stage).await;
    say(&terminal, "/swarm Make jam");
    terminal.wait_for("Start 3 agents").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    terminal.press(Key::Enter).unwrap();
    for word in ["echo one", "echo two"] {
        terminal
            .wait_until("a question that names the worker", |screen| {
                screen.contains(word) && screen.lines().any(|line| line.contains("pears:"))
            })
            .unwrap();
        terminal.wait_for("1 of 3 landed").unwrap();
        std::thread::sleep(Duration::from_millis(600));
        terminal.press(Key::Enter).unwrap();
    }
    terminal.wait_for("The swarm is done: 3 of 3 landed").unwrap();
}
