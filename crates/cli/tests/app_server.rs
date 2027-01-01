//! `blinkcode app-server`, driven by a script as another program would.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use blinkcode_protocol::{HostEvent, OpenFrom, OpenSession, PermissionMode};
use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
};

/// Only catches a hang.
const PATIENCE: Duration = Duration::from_secs(20);

/// Another program.
struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: Lines<BufReader<ChildStdout>>,
}

impl Client {
    fn silent(stage: &Stage) -> Self {
        Self::start(stage.command(&["app-server"]))
    }

    fn start(mut command: Command) -> Self {
        let mut child = command.stdin(Stdio::piped()).spawn().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { input: child.stdin.take(), child, output }
    }

    async fn new(stage: &Stage) -> Self {
        let mut client = Self::silent(stage);
        client.greet().await;
        client
    }

    async fn greet(&mut self) {
        self.say(json!({"type": "hello", "version": 1, "client": "a test"})).await;
        let hello = self.next().await;
        assert_eq!((hello["type"].as_str(), hello["version"].as_u64()), (Some("hello"), Some(1)));
    }

    async fn say(&mut self, message: Value) {
        let line = format!("{message}\n");
        self.input.as_mut().unwrap().write_all(line.as_bytes()).await.unwrap();
    }

    async fn command(&mut self, session: &str, command: Value) {
        self.say(json!({"type": "send", "session": session, "command": command})).await;
    }

    async fn prompt(&mut self, session: &str, text: &str) {
        self.command(session, json!({"type": "prompt", "parts": [{"type": "text", "text": text}]})).await;
    }

    async fn open(&mut self, stage: &Stage, session: &str, from: OpenFrom) -> Value {
        let cwd = stage.project.path().display().to_string();
        // Said, because a session in a folder without surprises may edit without asking.
        let permission_mode = Some(PermissionMode::Default);
        let open =
            OpenSession { session: session.into(), cwd, from, permission_mode, ..OpenSession::default() };
        let mut open = serde_json::to_value(open).unwrap();
        open["type"] = "open".into();
        self.say(open).await;
        self.until("opened").await
    }

    /// The next message, which must be one of those we publish.
    async fn read(&mut self) -> Option<Value> {
        let line = tokio::time::timeout(PATIENCE, self.output.next_line()).await.expect("it says something");
        let message: Value = serde_json::from_str(&line.unwrap()?).unwrap();
        serde_json::from_value::<HostEvent>(message.clone()).unwrap_or_else(|why| panic!("{why}: {message}"));
        Some(message)
    }

    async fn next(&mut self) -> Value {
        self.read().await.expect("it is still there")
    }

    /// Reads until a message, or an event inside one, is of this kind.
    async fn until(&mut self, kind: &str) -> Value {
        loop {
            let message = self.next().await;
            if message["type"] == kind {
                return message;
            }
            assert_ne!(message["type"], "refused", "{message}");
            if message["event"]["type"] == kind {
                return message["event"].clone();
            }
        }
    }

    /// Hangs up and gives what still came, and the exit code.
    async fn leave(mut self) -> (Vec<Value>, Option<i32>) {
        drop(self.input.take());
        let mut rest = Vec::new();
        while let Some(message) = self.read().await {
            rest.push(message);
        }
        let status = tokio::time::timeout(PATIENCE, self.child.wait()).await.expect("it ends").unwrap();
        (rest, status.code())
    }
}

fn write_call(stage: &Stage, id: &str) -> Reply {
    let path = stage.project.path().join("new.txt");
    Reply::tool_calls(&[(id, "Write", json!({"file_path": path, "content": "new"}))])
}

/// F-0084
#[tokio::test]
async fn a_script_follows_a_turn_and_answers_a_question() {
    let stage = Stage::new([]).await;
    for reply in [write_call(&stage, "c1"), write_call(&stage, "c2"), Reply::text("Done.")] {
        stage.model.push(reply);
    }
    let mut client = Client::new(&stage).await;
    let opened = client.open(&stage, "a", OpenFrom::New).await;
    assert_eq!(
        (opened["model"].as_str(), opened["permission_mode"].as_str()),
        (Some(MODEL), Some("default"))
    );
    assert!(opened["tools"].as_array().unwrap().contains(&json!("AskUserQuestion")), "somebody can answer");
    client.prompt("a", "write it").await;

    let new = stage.project.path().join("new.txt");
    let asked = client.until("permission_requested").await;
    assert_eq!(asked["call"]["name"], "Write");
    let no = json!({"decision": "deny", "feedback": "ask me again"});
    client
        .command("a", json!({"type": "permission", "request_id": asked["request_id"], "decision": no}))
        .await;
    client.until("tool_finished").await;
    assert!(!new.exists());
    let asked = client.until("permission_requested").await;
    let yes = json!({"decision": "allow"});
    client
        .command("a", json!({"type": "permission", "request_id": asked["request_id"], "decision": yes}))
        .await;
    assert_eq!(client.until("turn_finished").await["outcome"], "done");
    assert_eq!(stage.read("new.txt"), "new");
    assert!(last_text(&stage.asked()[1]).contains("ask me again"));

    client.say(json!({"type": "close", "session": "a"})).await;
    client.until("closed").await;

    // Another day: the same session goes on, under the same name.
    stage.model.push(Reply::text("As I said."));
    let again = client.open(&stage, "a", OpenFrom::Session(opened["id"].as_str().unwrap().into())).await;
    assert_eq!(again["id"], opened["id"]);
    client.prompt("a", "what did you do?").await;
    client.until("turn_finished").await;
    let request = stage.asked().pop().unwrap().to_string();
    assert!(request.contains("write it") && request.contains("what did you do?"));
    let (rest, code) = client.leave().await;
    assert_eq!((rest.last().unwrap()["type"].as_str(), code), (Some("closed"), Some(0)));
}

/// A program has no page to look at, so it gets each note about the set-up in its own words.
#[tokio::test]
async fn a_program_gets_every_note_in_words() {
    let stage = Stage::new([]).await;
    let settings = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(settings, r#"{"modle": "a/b"}"#).unwrap();
    let mut client = Client::new(&stage).await;
    let notes = client.open(&stage, "a", OpenFrom::New).await["notes"].to_string();
    assert!(notes.contains("`modle` isn't a setting") && !notes.contains("/doctor"), "{notes}");
}

/// F-0084: Esc of another program, and a second session that notices nothing of it.
#[tokio::test]
async fn a_turn_is_stopped_while_another_session_works() {
    let stage = Stage::new([Reply::text("This takes long.").with_pause(Duration::from_secs(600))]).await;
    let mut client = Client::new(&stage).await;
    client.open(&stage, "a", OpenFrom::New).await;
    client.prompt("a", "think long").await;
    while stage.asked().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    stage.model.push(Reply::text("Quick."));
    client.open(&stage, "b", OpenFrom::New).await;
    client.prompt("b", "answer").await;
    loop {
        let message = client.next().await;
        if message["event"]["type"] == "turn_finished" {
            assert_eq!(
                (message["session"].as_str(), message["event"]["outcome"].as_str()),
                (Some("b"), Some("done"))
            );
            break;
        }
    }
    client.command("a", json!({"type": "interrupt"})).await;
    assert_eq!(client.until("turn_finished").await["outcome"], "interrupted");
    client.leave().await;
}

/// AGENT-450: what the company forbids at the start, no client gets later either.
#[tokio::test]
async fn a_client_gets_nothing_the_company_forbids() {
    let company = tempfile::tempdir().unwrap();
    let policy = json!({"policy": {"deniedModes": ["bypass"], "deniedModels": ["secret/*"]}});
    std::fs::write(company.path().join("managed.json"), policy.to_string()).unwrap();
    let stage = Stage::new([]).await;
    let home = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&home).unwrap();
    let providers = json!({"providers": {"other": {"baseUrl": stage.model.url()}}});
    std::fs::write(home.join("settings.json"), providers.to_string()).unwrap();
    let mut command = stage.command(&["app-server"]);
    command.env("BLINKCODE_POLICY", company.path());
    let mut client = Client::start(command);
    client.greet().await;
    client.open(&stage, "a", OpenFrom::New).await;
    for (wish, stays) in [
        (json!({"type": "set_permission_mode", "mode": "bypass"}), "The permission mode stays as it was"),
        (json!({"type": "set_model", "model": "secret/plan"}), "The model stays as it was"),
        (json!({"type": "set_model", "model": "other:secret/plan"}), "The model stays as it was"),
    ] {
        client.command("a", wish).await;
        let notice = client.until("notice").await["text"].as_str().unwrap().to_owned();
        assert!(notice.contains(stays) && notice.contains("refused by your company"), "{notice}");
    }
    stage.model.push(write_call(&stage, "c1"));
    client.prompt("a", "write it").await;
    client.until("permission_requested").await;
    assert_eq!(stage.asked()[0]["model"], MODEL);
    // One it allows is ready before the next prompt goes out.
    client.command("a", json!({"type": "interrupt"})).await;
    client.until("turn_finished").await;
    // Its list of models is asked for first, at the same server.
    stage.model.route("/v1/models", Reply::json(json!({"data": [{"id": "big"}]})));
    client.command("a", json!({"type": "set_model", "model": "other:big"})).await;
    stage.model.push(Reply::text("Now me."));
    client.prompt("a", "go on").await;
    client.until("turn_finished").await;
    assert_eq!(stage.asked().last().unwrap()["model"], "big");

    let cwd = stage.project.path();
    for (key, value) in [("permission_mode", "bypass"), ("model", "secret/plan")] {
        client.say(json!({"type": "open", "session": "b", "cwd": cwd, key: value})).await;
        let refused = loop {
            let message = client.next().await;
            if message["type"] == "refused" {
                break message;
            }
        };
        assert!(refused["message"].as_str().unwrap().contains("refused by your company"), "{refused}");
    }
    client.leave().await;
}

/// A client that goes away without a word: a question it never answered was a no, and everything ends.
#[tokio::test]
async fn a_client_that_goes_away_ends_everything() {
    let stage = Stage::new([]).await;
    stage.model.push(write_call(&stage, "c1"));
    let mut client = Client::new(&stage).await;
    let id = client.open(&stage, "a", OpenFrom::New).await["id"].as_str().unwrap().to_owned();
    client.prompt("a", "write it").await;
    client.until("permission_requested").await;
    let (rest, code) = client.leave().await;
    let answer = rest.iter().find(|message| message["event"]["type"] == "permission_resolved").unwrap();
    assert_eq!((answer["event"]["allowed"].as_bool(), code), (Some(false), Some(0)));
    assert!(!stage.project.path().join("new.txt").exists());

    // The session is whole, and says what became of the call.
    stage.model.push(Reply::text("Nothing was written."));
    let ended = stage.run(&["-p", "--resume", &id, "and?"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Nothing was written.\n"), "{}", ended.stderr);
}

fn contents(folder: &Path) -> String {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let read = |path: PathBuf| {
        if path.is_dir() { contents(&path) } else { std::fs::read_to_string(path).unwrap_or_default() }
    };
    entries.map(read).collect()
}

/// A client that hangs without reading must not leave a program behind.
#[tokio::test]
async fn a_client_that_reads_nothing_holds_nothing_up() {
    // More than any pipe takes.
    let numbers: Vec<String> = (0..150_000).map(|number| number.to_string()).collect();
    let stage = Stage::new([Reply::text(&numbers.join(" "))]).await;
    let mut client = Client::new(&stage).await;
    client.open(&stage, "a", OpenFrom::New).await;
    client.prompt("a", "talk").await;
    // The session works on, and what it says is stuck in the pipe.
    let sessions = stage.home.path().join("blinkcode/data/sessions");
    let over = async {
        while !contents(&sessions).contains("turn_finished") {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(PATIENCE, over).await.expect("the turn ends without a reader");
    drop(client.input.take());
    let status = tokio::time::timeout(PATIENCE * 3, client.child.wait()).await.expect("it ends").unwrap();
    assert_eq!(status.code(), Some(141), "as for every reader that went away");
}

/// Mistakes are said, and the rest goes on.
#[tokio::test]
async fn a_wrong_message_is_refused_and_nothing_else_happens() {
    let stage = Stage::new([Reply::text("Fine.")]).await;
    for first in
        [json!({"type": "open", "session": "a", "cwd": "/"}), json!({"type": "hello", "version": 99})]
    {
        let mut client = Client::silent(&stage);
        client.say(first).await;
        let refused = client.next().await;
        assert_eq!((refused["type"].as_str(), refused["reason"].as_str()), (Some("refused"), Some("usage")));
        assert_eq!(client.leave().await, (Vec::new(), Some(2)));
    }
    let cwd = stage.project.path();
    let mut client = Client::new(&stage).await;
    client.open(&stage, "a", OpenFrom::New).await;
    for (message, why) in [
        (json!("hello"), "can't be read"),
        (json!({"type": "hello", "version": 1}), "comes once"),
        (json!({"type": "open", "session": "a", "cwd": cwd}), "already"),
        (json!({"type": "open", "session": "b", "cwd": "here"}), "whole path"),
        (json!({"type": "open", "session": "b", "cwd": cwd, "permision_mode": "plan"}), "permision_mode"),
        (json!({"type": "open", "session": "b", "cwd": cwd, "max_budget_usd": 0}), "above 0"),
        (json!({"type": "open", "session": "b", "cwd": cwd, "from": {"session": "nope"}}), ""),
        (json!({"type": "send", "session": "c", "command": {"type": "interrupt"}}), "no open session"),
        (json!({"type": "send", "session": "a", "command": {"type": "fly"}}), "fly"),
        (json!({"type": "close", "session": "c"}), "no open session"),
    ] {
        client.say(message.clone()).await;
        let refused = loop {
            let answer = client.next().await;
            if answer["type"] != "event" {
                break answer;
            }
        };
        assert_eq!(refused["type"], "refused", "{message}: {refused}");
        assert!(refused["message"].as_str().unwrap().contains(why), "{message}: {refused}");
    }
    client.prompt("a", "still there?").await;
    assert_eq!(client.until("turn_finished").await["outcome"], "done");
    client.leave().await;
}

/// 4S2: a program doesn't have to name a mode. Then an earlier session isn't freer than it was left, whatever the
/// settings say by now, and its first call asks. A mode that is named counts, and it can still go to the one of the start.
#[tokio::test]
async fn an_earlier_session_is_not_freer_than_it_was_left() {
    let stage = Stage::new([Reply::text("One.")]).await;
    let mut client = Client::new(&stage).await;
    client.open(&stage, "a", OpenFrom::New).await;
    client.prompt("a", "first").await;
    client.until("turn_finished").await;
    client.leave().await;

    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    let free = json!({"permissions": {"defaultMode": "bypass"}}).to_string();
    std::fs::write(folder.join("settings.json"), free).unwrap();
    let open = json!({"type": "open", "session": "a", "cwd": stage.project.path(), "from": "last"});
    let mut client = Client::new(&stage).await;
    client.say(open.clone()).await;
    let opened = client.until("opened").await;
    assert_eq!(opened["permission_mode"], "default", "{opened}");
    assert!(opened["modes"].as_array().unwrap().contains(&json!("bypass")), "{opened}");
    stage.model.push(write_call(&stage, "c1"));
    client.prompt("a", "write it").await;
    client.until("permission_requested").await;
    assert!(!stage.project.path().join("new.txt").exists(), "it was written without a yes");
    client.leave().await;

    // What is named counts for that time, and the session stays as it was left.
    let mut named = open.clone();
    named["permission_mode"] = "bypass".into();
    for (open, mode) in [(named, "bypass"), (open, "default")] {
        let mut client = Client::new(&stage).await;
        client.say(open).await;
        assert_eq!(client.until("opened").await["permission_mode"], mode);
        client.leave().await;
    }
}

/// What a person types at a screen runs outside the sandbox and asks nobody. No client gets that.
#[tokio::test]
async fn no_client_runs_a_command_of_the_person() {
    let stage = Stage::new([Reply::text("Fine.")]).await;
    let mut client = Client::new(&stage).await;
    let cwd = stage.project.path();
    client.say(json!({"type": "open", "session": "a", "cwd": cwd, "permission_mode": "bypass"})).await;
    client.until("opened").await;
    let own = [
        json!({"type": "run_own", "id": "1", "line": "touch made"}),
        json!({"type": "RunOwn", "id": "1", "line": "touch made"}),
        json!({"type": "run_own", "id": "1", "command": "touch made"}),
    ];
    for command in own {
        for message in [json!({"type": "send", "session": "a", "command": command}), command.clone()] {
            client.say(message.clone()).await;
            let refused = loop {
                let answer = client.next().await;
                if answer["type"] != "event" {
                    break answer;
                }
            };
            assert_eq!(refused["type"], "refused", "{message}: {refused}");
            assert!(refused["message"].as_str().unwrap().contains("unknown variant"), "{message}: {refused}");
        }
    }
    client.prompt("a", "still there?").await;
    // Had one of them been taken, it would have run before this turn is over.
    loop {
        let message = client.next().await;
        assert_ne!(message["event"]["type"], "own_started", "{message}");
        if message["event"]["type"] == "turn_finished" {
            break;
        }
    }
    client.leave().await;
    assert!(!cwd.join("made").exists());
}
