//! Commands the person runs themselves, and what a person can do with one that runs. Real
//! programs, started by the tools and the runner of the program.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{path::Path, sync::Arc};

use blinkcode_engine::PersonShell;
use blinkcode_protocol::{Command, Event, EventBody, OwnCommand, OwnEnd, Role, TurnOutcome};
use blinkcode_sandbox::SandboxRunner;
use blinkcode_tools::ToolOptions;
use serde_json::json;
use support::*;
use tempfile::TempDir;

/// A session in a folder of its own, whose model has the same `Bash` as the person.
fn stage(scripts: impl IntoIterator<Item = Script>) -> (Stage, TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let tools = blinkcode_tools::builtin(ToolOptions::new(folder.path().join("outputs")));
    let find = |name: &str| Arc::clone(tools.iter().find(|tool| tool.spec().name == name).unwrap());
    let mut stage = with_agents(scripts);
    stage.cwd = folder.path().canonicalize().unwrap();
    stage.commands = Arc::new(SandboxRunner::new());
    stage.person = Some(PersonShell {
        run: find("Bash"),
        kill: find("KillShell"),
        commands: Arc::new(SandboxRunner::new()),
    });
    stage.more_tools.push(find("Bash"));
    (stage, folder)
}

fn typed(id: &str, line: &str) -> Command {
    Command::RunOwn(OwnCommand::typed_by_the_person(id, line))
}

fn bash(command: &str) -> Script {
    call(&[("call", "Bash", &json!({ "command": command }).to_string())])
}

fn is_done(body: &EventBody) -> bool {
    matches!(body, EventBody::OwnFinished { .. })
}

/// How it ended, its exit code, and what the model gets.
fn end_of(event: Event) -> (OwnEnd, Option<i32>, String) {
    match event.body {
        EventBody::OwnFinished { how, exit_code, output, .. } => (how, exit_code, output),
        other => panic!("{other:?}"),
    }
}

/// Waits until a command has made this file, which says that it runs.
async fn until_there(path: &Path) {
    let look = async {
        while !path.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(HANGS, look).await.unwrap_or_else(|_| panic!("{} never came", path.display()));
}

/// Says that it runs, and goes on until the file `go` is there.
const WAITS: &str = "touch runs; until [ -e go ]; do sleep 0.05; done; echo over";

#[tokio::test]
async fn it_runs_without_a_question_and_the_next_request_has_it() {
    let (stage, folder) = stage([say("Hello."), say("I see it.")]);
    let stage = stage.asks_about("Bash");
    let elsewhere = tempfile::tempdir().unwrap();
    let session = stage.start();
    session.send(prompt_of("hi")).await;
    until_turn_ends(&session).await;
    let line = format!("echo made > {0}/a; cat {0}/a; echo oops >&2; exit 3", elsewhere.path().display());
    session.send(typed("own-1", &line)).await;
    let end = wait_for(&session, "its end", |body| {
        // `wait_for` shows every event on the way.
        assert!(!matches!(body, EventBody::PermissionRequested { .. } | EventBody::TurnStarted { .. }));
        is_done(body)
    })
    .await;
    let (how, code, output) = end_of(end);
    assert_eq!((how, code), (OwnEnd::Ended, Some(3)));
    assert!(output.contains("made\noops\n") && output.contains("[exit code 3]"), "{output}");
    assert!(elsewhere.path().join("a").exists(), "no walls around what the person types");
    session.idle().await;
    assert_eq!(stage.requests().len(), 1, "it starts no turn");
    // It is in the session file already, so a resume has it too.
    let saved = messages(&stage.disk.events.lock().unwrap());
    let last = saved.last().unwrap();
    assert!(last.role == Role::User && last.plain_text().starts_with("<own-command>\n"), "{last:?}");
    assert_eq!(last.words_of_person().count(), 0, "it is not what the person said");

    session.send(prompt_of("and now?")).await;
    until_turn_ends(&session).await;
    let asked = stage.requests()[1].clone();
    let sent = asked.messages.iter().map(|message| message.plain_text()).collect::<Vec<_>>().join("\n");
    assert!(sent.contains(&format!("$ {line}\n")) && sent.contains("made\noops"), "{sent}");
    assert!(sent.find("oops").unwrap() < sent.find("and now?").unwrap());
    drop(folder);
}

/// Before the first prompt it waits, so that the conversation still begins with the facts.
#[tokio::test]
async fn before_the_first_prompt_it_goes_along_with_it() {
    let (mut stage, _folder) = stage([say("I see it.")]);
    stage.opening = Some("<environment>\nDate: x\n</environment>".into());
    let session = stage.start();
    session.send(typed("1", "echo first")).await;
    wait_for(&session, "its end", is_done).await;
    session.send(prompt_of("look")).await;
    until_turn_ends(&session).await;
    let first = stage.requests()[0].messages[0].plain_text();
    let place = |text: &str| first.find(text).unwrap_or_else(|| panic!("{text} is missing in {first}"));
    assert!(place("Date: x") < place("$ echo first") && place("$ echo first") < place("look"));
}

/// It works beside a turn, and the model reads it at its next step.
#[tokio::test]
async fn a_turn_goes_on_beside_it() {
    let (stage, folder) = stage([bash(WAITS), say("Seen.")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    until_there(&folder.path().join("runs")).await;
    session.send(typed("mine", "echo beside; touch go")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    // Either of the two can end first.
    if !events.iter().any(|event| is_done(&event.body)) {
        wait_for(&session, "its end", is_done).await;
    }
    session.idle().await;
    let all = format!("{:?}", stage.requests().last().unwrap().messages);
    let saved = format!("{:?}", messages(&stage.disk.events.lock().unwrap()));
    assert!(saved.contains("$ echo beside"), "{saved}");
    assert!(all.contains("over"), "{all}");
}

/// Stopped with everything it started.
#[tokio::test]
async fn one_that_runs_is_stopped_alone() {
    let (stage, folder) = stage([bash("touch model; sleep 600"), say("It was stopped.")]);
    let session = stage.start();
    session.send(typed("mine", "sleep 601 & echo $! > child; echo begun; wait")).await;
    let has_begun =
        |body: &EventBody| matches!(body, EventBody::ToolOutputDelta { text, .. } if text.contains("begun"));
    wait_for(&session, "its output", has_begun).await;
    session.send(Command::Stop { id: "mine".into(), agent_id: None }).await;
    let (how, code, output) = end_of(wait_for(&session, "its end", is_done).await);
    assert_eq!((how, code), (OwnEnd::Stopped, None));
    assert!(output.contains("begun"), "{output}");
    let child = std::fs::read_to_string(folder.path().join("child")).unwrap();
    let lives = || {
        let state =
            std::process::Command::new("ps").args(["-o", "stat=", "-p", child.trim()]).output().unwrap();
        // One that has ended can still be in the list, until the first process takes note.
        !matches!(state.stdout.trim_ascii_start().first(), None | Some(b'Z'))
    };
    let gone = async {
        while lives() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(HANGS, gone).await.expect("what it started is gone too");

    // The same for a call of the model: the turn goes on without it.
    session.send(prompt_of("go")).await;
    until_there(&folder.path().join("model")).await;
    session.send(Command::Stop { id: "call".into(), agent_id: None }).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    let result = results(&stage.requests()[1])[0].clone();
    assert!(result.is_error && text_of(&result).contains("Interrupted by the user"), "{result:?}");

    session.send(Command::Stop { id: "nobody".into(), agent_id: None }).await;
    let told = |body: &EventBody| matches!(body, EventBody::Notice { text } if text.contains("id nobody"));
    wait_for(&session, "a word", told).await;
}

/// Models that count their calls give agents side by side the same ids. A stop ends the call of the
/// agent it names, and the other one goes on.
#[tokio::test]
async fn a_stop_ends_only_the_call_of_the_agent_it_names() {
    let dig = json!({"prompt": "dig"}).to_string();
    let plant = json!({"prompt": "plant"}).to_string();
    let (stage, folder) =
        stage([call(&[("t1", "Task", &dig), ("t2", "Task", &plant)]), say("Both are back.")]);
    for (word, end) in [("dig", "gold"), ("plant", "tree")] {
        let waits = format!("touch {word}; until [ -e go ]; do sleep 0.05; done; echo {word} is over");
        when(&stage, word, [bash(&waits), say(end)]);
    }
    let session = stage.start();
    session.send(prompt_of("go")).await;
    until_there(&folder.path().join("dig")).await;
    until_there(&folder.path().join("plant")).await;
    let who = |event: &Event| match &event.body {
        EventBody::ToolStarted { call, .. } if call.arguments.contains("touch plant") => {
            assert_eq!(call.id, "call", "the same id as the other one");
            event.agent_id.clone()
        }
        _ => None,
    };
    let agent_id = stage.disk.events.lock().unwrap().iter().find_map(who);
    assert!(agent_id.is_some());

    // The main agent has no such call, and none is guessed.
    session.send(Command::Stop { id: "call".into(), agent_id: None }).await;
    let told = |body: &EventBody| matches!(body, EventBody::Notice { text } if text.contains("id call"));
    wait_for(&session, "a word", told).await;
    session.send(Command::Stop { id: "call".into(), agent_id }).await;
    let is_back = |body: &EventBody| matches!(body, EventBody::AgentFinished { .. });
    wait_for(&session, "the end of the one that was stopped", is_back).await;
    assert_eq!(requests_with(&stage, "dig").len(), 1, "the other one still waits for its command");
    std::fs::write(folder.path().join("go"), "").unwrap();
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    let result = |word: &str| results(&requests_with(&stage, word)[1])[0].clone();
    let (dug, planted) = (result("dig"), result("plant"));
    assert!(!dug.is_error && text_of(&dug).contains("dig is over"), "{dug:?}");
    assert!(planted.is_error && text_of(&planted).contains("Interrupted by the user"), "{planted:?}");
}

/// One that doesn't react is killed in the end. What it had printed by then is told all the same,
/// to the person and to the model.
#[tokio::test]
async fn a_deaf_command_is_stopped_and_what_it_printed_is_kept() {
    let deaf = |word: &str| format!("trap '' TERM; echo {word}; touch {word}; while :; do sleep 0.05; done");
    let (stage, folder) = stage([bash(&deaf("plums")), say("It was stopped.")]);
    let session = stage.start();
    session.send(typed("mine", &deaf("pears"))).await;
    until_there(&folder.path().join("pears")).await;
    session.send(Command::Stop { id: "mine".into(), agent_id: None }).await;
    let (how, _, output) = end_of(wait_for(&session, "its end", is_done).await);
    assert!(how == OwnEnd::Stopped && output.contains("It had printed:\npears"), "{output}");

    session.send(prompt_of("go")).await;
    until_there(&folder.path().join("plums")).await;
    session.send(Command::Interrupt).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Interrupted);
    session.send(prompt_of("and?")).await;
    until_turn_ends(&session).await;
    let read = format!("{:?}", stage.requests()[1].messages);
    assert!(read.contains(r"It had printed:\nplums"), "{read}");
}

/// In the background it goes on, and its end wakes nobody.
#[tokio::test]
async fn one_goes_to_the_background_and_its_end_starts_no_turn() {
    let (stage, folder) = stage([say("Hello."), say("I see.")]);
    let session = stage.start();
    session.send(prompt_of("hi")).await;
    until_turn_ends(&session).await;
    session.send(typed("mine", WAITS)).await;
    until_there(&folder.path().join("runs")).await;
    session.send(Command::ToBackground { id: "mine".into(), agent_id: None }).await;
    let (how, code, output) = end_of(wait_for(&session, "it to be left alone", is_done).await);
    assert_eq!((how, code), (OwnEnd::InBackground, None));
    assert!(output.contains("The person sent it to the background"), "{output}");
    std::fs::write(folder.path().join("go"), "").unwrap();
    wait_for(&session, "its end", |body| matches!(body, EventBody::BackgroundFinished { .. })).await;
    session.idle().await;
    assert_eq!(stage.requests().len(), 1);
    session.send(prompt_of("well?")).await;
    until_turn_ends(&session).await;
    let sent = format!("{:?}", stage.requests()[1].messages);
    assert!(sent.contains("Background command") && sent.contains("over"), "{sent}");
}

/// F-0630 in the engine: a command and an agent the model waits for are let go, and the turn
/// goes on. Both report later.
#[tokio::test]
async fn what_the_model_waits_for_goes_to_the_background() {
    for id in ["call", "a1"] {
        let is_agent = id == "a1";
        let first = if is_agent { task(json!({"prompt": "dig"})) } else { bash(WAITS) };
        let (stage, folder) = stage([first, say("I go on."), say("It is done.")]);
        when(&stage, "dig", [bash(WAITS), say("gold")]);
        let session = stage.start();
        session.send(prompt_of("go")).await;
        until_there(&folder.path().join("runs")).await;
        session.send(Command::ToBackground { id: id.into(), agent_id: None }).await;
        let events = until_turn_ends(&session).await;
        assert_eq!(outcome(&events), TurnOutcome::Done);
        let main = requests_with(&stage, "go");
        let result = text_of(&results(&main[1])[0]);
        assert!(result.contains("The person sent it to the background"), "{result}");
        std::fs::write(folder.path().join("go"), "").unwrap();
        until_turn_ends(&session).await;
        let last = requests_with(&stage, "go").last().unwrap().messages.last().unwrap().plain_text();
        assert!(last.contains(if is_agent { "gold" } else { "over" }), "{last}");
    }
}

/// A key of ours never gets into it, and one that is printed gets no further than the screen's
/// own terminal would show it.
#[tokio::test]
async fn it_knows_no_key_of_ours() {
    let (stage, _folder) = stage([]);
    let session = stage.start();
    session.send(typed("1", "echo blnk_ak_SECRETSECRET; env")).await;
    let (_, _, output) = end_of(wait_for(&session, "its end", is_done).await);
    assert!(!output.contains("blnk_ak_SECRETSECRET") && !output.contains("BLINK_API_KEY"), "{output}");
    assert!(output.contains("PATH="), "{output}");
}

/// The tests the person ran prove what the model says about them.
#[tokio::test]
async fn a_check_of_the_person_is_a_proof() {
    let (stage, folder) = stage([say("Hello."), say("All tests pass.")]);
    std::fs::write(folder.path().join("run_tests.sh"), "echo 3 passed\n").unwrap();
    let session = stage.start();
    session.send(prompt_of("hi")).await;
    until_turn_ends(&session).await;
    session.send(typed("1", "sh ./run_tests.sh")).await;
    wait_for(&session, "its end", is_done).await;
    session.send(prompt_of("do they pass?")).await;
    until_turn_ends(&session).await;
    assert_eq!(stage.requests().len(), 2, "nobody asks the model for a proof");
}
