//! `blinkcode acp`, with a scripted editor at the other end.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{process::Stdio, time::Duration};

use agent_client_protocol_schema::v1::{RequestPermissionRequest, SessionNotification};
use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
};

/// Only catches a hang.
const PATIENCE: Duration = Duration::from_secs(20);

struct Editor {
    child: Child,
    input: Option<ChildStdin>,
    output: Lines<BufReader<ChildStdout>>,
    last: i64,
    /// Every update so far.
    updates: Vec<Value>,
}

impl Editor {
    fn start(mut command: Command) -> Self {
        let mut child = command.stdin(Stdio::piped()).spawn().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { input: child.stdin.take(), child, output, last: 0, updates: Vec::new() }
    }

    /// One that has introduced itself.
    async fn new(stage: &Stage) -> Self {
        // Said, because a session in a folder without surprises may edit without asking.
        let settings = json!({"permissions": {"defaultMode": "default"}}).to_string();
        let folder = stage.home.path().join("blinkcode");
        std::fs::create_dir_all(&folder).unwrap();
        if !folder.join("settings.json").exists() {
            std::fs::write(folder.join("settings.json"), settings).unwrap();
        }
        let mut editor = Self::start(stage.command(&["acp"]));
        let hello = editor.call("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}})).await;
        assert_eq!(hello["result"]["protocolVersion"], 1);
        assert_eq!(hello["result"]["agentCapabilities"]["promptCapabilities"]["image"], true);
        editor
    }

    async fn say(&mut self, message: Value) {
        let line = format!("{message}\n");
        self.input.as_mut().unwrap().write_all(line.as_bytes()).await.unwrap();
    }

    async fn ask(&mut self, method: &str, params: Value) -> i64 {
        self.last += 1;
        self.say(json!({"jsonrpc": "2.0", "id": self.last, "method": method, "params": params})).await;
        self.last
    }

    async fn read(&mut self) -> Option<Value> {
        let line = tokio::time::timeout(PATIENCE, self.output.next_line()).await.expect("it says something");
        let message: Value = serde_json::from_str(&line.unwrap()?).unwrap();
        assert_eq!(message["jsonrpc"], "2.0", "{message}");
        let params = message["params"].clone();
        // What we send must be what the protocol's own types can read.
        match message["method"].as_str() {
            Some("session/update") => {
                serde_json::from_value::<SessionNotification>(params.clone()).unwrap();
                self.updates.push(params["update"].clone());
            }
            Some("session/request_permission") => {
                serde_json::from_value::<RequestPermissionRequest>(params).unwrap();
            }
            _ => {}
        }
        Some(message)
    }

    /// Reads until this request of ours has its answer.
    async fn answer(&mut self, id: i64) -> Value {
        loop {
            let message = self.read().await.expect("it is still there");
            if message["id"] == id && message.get("method").is_none() {
                return message;
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.ask(method, params).await;
        self.answer(id).await
    }

    /// Reads until it asks the person something.
    async fn question(&mut self) -> Value {
        loop {
            let message = self.read().await.expect("it is still there");
            if message["method"] == "session/request_permission" {
                return message;
            }
        }
    }

    async fn pick(&mut self, question: &Value, option: &str) {
        let options = question["params"]["options"].as_array().unwrap();
        assert!(options.iter().any(|known| known["optionId"] == option), "{options:?}");
        let outcome = json!({"outcome": {"outcome": "selected", "optionId": option}});
        self.say(json!({"jsonrpc": "2.0", "id": question["id"], "result": outcome})).await;
    }

    async fn open(&mut self, stage: &Stage) -> String {
        let opened = self.call("session/new", json!({"cwd": stage.project.path(), "mcpServers": []})).await;
        opened["result"]["sessionId"].as_str().unwrap_or_else(|| panic!("{opened}")).to_owned()
    }

    async fn prompt(&mut self, session: &str, text: &str) -> i64 {
        let prompt = json!([{"type": "text", "text": text}]);
        self.ask("session/prompt", json!({"sessionId": session, "prompt": prompt})).await
    }

    /// The texts of one kind of update, joined.
    fn heard(&self, kind: &str) -> String {
        let updates = self.updates.iter().filter(|update| update["sessionUpdate"] == kind);
        updates.filter_map(|update| update["content"]["text"].as_str()).collect()
    }

    fn last_update(&self, kind: &str) -> &Value {
        self.updates.iter().rfind(|update| update["sessionUpdate"] == kind).unwrap()
    }

    /// The window is closed.
    async fn leave(mut self) -> Option<i32> {
        drop(self.input.take());
        while self.read().await.is_some() {}
        tokio::time::timeout(PATIENCE, self.child.wait()).await.expect("it ends").unwrap().code()
    }
}

fn edit(stage: &Stage) -> Reply {
    let path = stage.project.path().join("greeting.txt");
    let input = json!({"file_path": path, "old_string": "wrold", "new_string": "world"});
    Reply::tool_calls(&[("c2", "Edit", input)])
}

/// F-0087: a picture goes in, an edit is shown as a difference and asked about, and the session is
/// forked.
#[tokio::test]
async fn an_editor_works_with_a_session() {
    let stage = Stage::new([]).await;
    let path = stage.write("greeting.txt", "hello wrold\nand more\n");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(edit(&stage));
    stage.model.push(Reply::text("Fixed."));
    let mut editor = Editor::new(&stage).await;
    let session = editor.open(&stage).await;
    let prompt = json!([{"type": "text", "text": "Fix what you see"},
        {"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo="}]);
    let turn = editor.ask("session/prompt", json!({"sessionId": session, "prompt": prompt})).await;

    let question = editor.question().await;
    let call = &question["params"]["toolCall"];
    assert_eq!((call["kind"].as_str(), call["locations"][0]["path"].as_str()), (Some("edit"), path.to_str()));
    let diff = call["content"].as_array().unwrap().iter().find(|part| part["type"] == "diff").unwrap();
    assert_eq!(diff["oldText"], "hello wrold\nand more\n");
    assert_eq!(diff["newText"], "hello world\nand more\n");
    assert_eq!(stage.read("greeting.txt"), "hello wrold\nand more\n", "nothing before the answer");
    editor.pick(&question, "allow").await;

    assert_eq!(editor.answer(turn).await["result"]["stopReason"], "end_turn");
    assert_eq!(stage.read("greeting.txt"), "hello world\nand more\n");
    assert_eq!(editor.heard("agent_message_chunk"), "Fixed.");
    let states: Vec<&str> = editor
        .updates
        .iter()
        .filter(|u| u["toolCallId"] == "c2")
        .map(|u| u["status"].as_str().unwrap_or("pending"))
        .collect();
    assert_eq!(states, ["pending", "in_progress", "completed"]);
    assert_eq!(editor.last_update("usage_update")["size"], 200_000);
    assert!(stage.asked()[0]["messages"].to_string().contains("iVBORw0KGgo="));

    // A copy goes its own way, and the first one doesn't notice.
    let cwd = stage.project.path();
    let forked =
        editor.call("session/fork", json!({"sessionId": session, "cwd": cwd, "mcpServers": []})).await;
    let copy = forked["result"]["sessionId"].as_str().unwrap().to_owned();
    assert_ne!(copy, session);
    for (id, text) in [(&copy, "in the copy"), (&session, "in the first")] {
        stage.model.push(Reply::text("Yes."));
        let turn = editor.prompt(id, text).await;
        assert_eq!(editor.answer(turn).await["result"]["stopReason"], "end_turn");
    }
    let asked = stage.asked();
    let [copy, first] = &asked[asked.len() - 2..] else { unreachable!() };
    assert!(copy["messages"].to_string().contains("Fix what you see"));
    assert!(!first["messages"].to_string().contains("in the copy"));
    assert_eq!(editor.leave().await, Some(0));
}

/// 4S2: an editor names no mode when it opens a session. One that asked when it was left still asks, also when the
/// settings begin with full access, and the editor shows that.
#[tokio::test]
async fn a_session_that_asked_still_asks_in_an_editor() {
    let stage = Stage::new([Reply::text("One.")]).await;
    stage.write("greeting.txt", "hello wrold\n");
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    let free = json!({"permissions": {"defaultMode": "bypass"}}).to_string();
    std::fs::write(folder.join("settings.json"), free).unwrap();
    let mut editor = Editor::new(&stage).await;
    let session = editor.open(&stage).await;
    let mode = json!({"sessionId": session, "modeId": "default"});
    assert!(editor.call("session/set_mode", mode).await["result"].is_object());
    let turn = editor.prompt(&session, "hello").await;
    editor.answer(turn).await;
    assert_eq!(editor.leave().await, Some(0));

    let params = json!({"sessionId": session, "cwd": stage.project.path(), "mcpServers": []});
    for way in ["session/load", "session/resume"] {
        stage.model.push(edit(&stage));
        let mut editor = Editor::new(&stage).await;
        let opened = editor.call(way, params.clone()).await;
        assert_eq!(opened["result"]["modes"]["currentModeId"], "default", "{way}: {opened}");
        editor.prompt(&session, "fix the typo").await;
        editor.question().await;
        let text = std::fs::read_to_string(stage.project.path().join("greeting.txt")).unwrap();
        assert_eq!(text, "hello wrold\n", "{way}: it was changed without a yes");
        editor.leave().await;
    }
}

/// A session is there again after the editor was closed.
#[tokio::test]
async fn a_session_is_loaded_with_what_was_said() {
    let stage = Stage::new([]).await;
    stage.write("greeting.txt", "hello wrold\n");
    stage.model.push(edit(&stage));
    stage.model.push(Reply::text("Fixed."));
    let mut editor = Editor::new(&stage).await;
    let session = editor.open(&stage).await;
    let mode = json!({"sessionId": session, "modeId": "accept-edits"});
    assert!(editor.call("session/set_mode", mode).await["result"].is_object());
    let turn = editor.prompt(&session, "fix the typo").await;
    editor.answer(turn).await;
    assert_eq!(editor.last_update("current_mode_update")["currentModeId"], "accept-edits");
    let diff = editor.updates.iter().find(|update| update["content"][0]["type"] == "diff").unwrap();
    assert_eq!(diff["content"][0]["newText"], "hello world\n", "shown also when nobody was asked");
    let params = json!({"sessionId": session, "cwd": stage.project.path(), "mcpServers": []});
    assert!(editor.call("session/load", params.clone()).await["error"].is_object(), "it is open already");
    assert_eq!(editor.leave().await, Some(0));

    let mut editor = Editor::new(&stage).await;
    let loaded = editor.call("session/load", params.clone()).await;
    assert_eq!(loaded["result"]["modes"]["currentModeId"], "default", "a mode doesn't come back by itself");
    assert_eq!(editor.heard("user_message_chunk"), "fix the typo", "and nothing the program put beside it");
    assert_eq!(editor.heard("agent_message_chunk"), "Fixed.");
    assert_eq!(editor.last_update("tool_call_update")["status"], "completed");
    editor.leave().await;

    let mut editor = Editor::new(&stage).await;
    assert!(editor.call("session/resume", params).await["result"].is_object());
    assert_eq!(editor.heard("user_message_chunk"), "", "resuming shows nothing again");
    stage.model.push(Reply::text("The typo."));
    let turn = editor.prompt(&session, "what was it?").await;
    editor.answer(turn).await;
    assert!(stage.asked().last().unwrap()["messages"].to_string().contains("fix the typo"));
    // Making room is no turn, and has an answer all the same.
    stage.model.push(Reply::text("They fixed a typo."));
    let turn = editor.prompt(&session, "/compact keep the typo").await;
    assert_eq!(editor.answer(turn).await["result"]["stopReason"], "end_turn");
    assert!(stage.asked().last().unwrap()["messages"].to_string().contains("keep the typo"));
    assert!(editor.call("session/close", json!({"sessionId": session})).await["result"].is_object());
    assert_eq!(editor.leave().await, Some(0));
}

/// Stopped by the person, and by closing the window: an open question was a no.
#[tokio::test]
async fn a_turn_is_stopped() {
    let long = || Reply::text("This takes long.").with_pause(Duration::from_secs(600));
    let stage = Stage::new([long(), long()]).await;
    let mut editor = Editor::new(&stage).await;
    let session = editor.open(&stage).await;
    for (asked, way) in [(1, "session/cancel"), (2, "$/cancel_request")] {
        let turn = editor.prompt(&session, "think").await;
        while stage.asked().len() < asked {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let params = json!({"sessionId": session, "requestId": turn});
        editor.say(json!({"jsonrpc": "2.0", "method": way, "params": params})).await;
        assert_eq!(editor.answer(turn).await["result"]["stopReason"], "cancelled", "{way}");
    }
    assert_eq!(editor.leave().await, Some(0));

    let stage = Stage::new([]).await;
    stage.write("greeting.txt", "hello wrold\n");
    stage.model.push(edit(&stage));
    let mut editor = Editor::new(&stage).await;
    let session = editor.open(&stage).await;
    editor.prompt(&session, "fix it").await;
    editor.question().await;
    assert_eq!(editor.leave().await, Some(0));
    assert_eq!(stage.read("greeting.txt"), "hello wrold\n");
}

/// A plan is read and approved in the editor.
#[tokio::test]
async fn a_plan_is_approved() {
    let stage = Stage::new([]).await;
    stage.write("greeting.txt", "hello wrold\n");
    stage.model.push(Reply::tool_calls(&[("p", "ExitPlanMode", json!({"plan": "1. Fix the typo."}))]));
    stage.model.push(edit(&stage));
    stage.model.push(Reply::text("Done."));
    let mut editor = Editor::new(&stage).await;
    let session = editor.open(&stage).await;
    editor.call("session/set_mode", json!({"sessionId": session, "modeId": "plan"})).await;
    let turn = editor.prompt(&session, "plan it").await;
    let question = editor.question().await;
    assert_eq!(question["params"]["toolCall"]["content"][0]["content"]["text"], "1. Fix the typo.");
    editor.pick(&question, "allow-always").await;
    assert_eq!(editor.answer(turn).await["result"]["stopReason"], "end_turn");
    assert_eq!(stage.read("greeting.txt"), "hello world\n");
    assert_eq!(editor.last_update("current_mode_update")["currentModeId"], "accept-edits");
    editor.leave().await;
}

/// The editor offers no mode that the company forbids, and gets none.
#[tokio::test]
async fn a_forbidden_mode_is_not_offered() {
    let company = tempfile::tempdir().unwrap();
    let policy = json!({"policy": {"deniedModes": ["accept-edits"]}});
    std::fs::write(company.path().join("managed.json"), policy.to_string()).unwrap();
    let stage = Stage::new([]).await;
    let mut command = stage.command(&["acp"]);
    command.env("BLINKCODE_POLICY", company.path());
    let mut editor = Editor::start(command);
    editor.call("initialize", json!({"protocolVersion": 1})).await;
    let opened = editor.call("session/new", json!({"cwd": stage.project.path(), "mcpServers": []})).await;
    let modes = opened["result"]["modes"]["availableModes"].as_array().unwrap();
    let modes: Vec<&str> = modes.iter().filter_map(|mode| mode["id"].as_str()).collect();
    assert_eq!(modes, ["default", "plan", "auto", "dont-ask"]);
    let wish = json!({"sessionId": opened["result"]["sessionId"], "modeId": "accept-edits"});
    assert_eq!(editor.call("session/set_mode", wish).await["error"]["code"], -32602);
    editor.leave().await;
}

/// An editor has no field that hides what is typed, so its agent can't ask for a key.
#[tokio::test]
async fn an_editor_is_asked_for_no_secret() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let mut editor = Editor::new(&stage).await;
    let session = editor.open(&stage).await;
    let prompt = editor.prompt(&session, "hello").await;
    editor.answer(prompt).await;
    let asked = stage.asked();
    let tools = asked[0]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().filter_map(|tool| tool["function"]["name"].as_str()).collect();
    assert!(names.contains(&"Bash") && !names.contains(&"RequestSecret"), "{names:?}");
    editor.leave().await;
}

/// Everything that goes wrong is answered, and no request is left waiting.
#[tokio::test]
async fn what_goes_wrong_is_said() {
    let stage = Stage::new([]).await;
    let cwd = stage.project.path();
    let new = json!({"cwd": cwd, "mcpServers": []});
    let mut editor = Editor::start(stage.command(&["acp"]));
    assert_eq!(editor.call("session/new", new.clone()).await["error"]["code"], -32600, "first things first");
    editor.leave().await;

    // Nobody is signed in: the code says so, and the way to sign in is one the editor can go.
    for (terminal, kind) in [(true, Some("terminal")), (false, None)] {
        let mut command = stage.command(&["acp"]);
        command.env_remove("BLINK_API_KEY");
        let mut editor = Editor::start(command);
        let can = json!({"auth": {"terminal": terminal}});
        let hello = editor.call("initialize", json!({"protocolVersion": 7, "clientCapabilities": can})).await;
        assert_eq!(hello["result"]["protocolVersion"], 1, "the one we speak");
        assert_eq!(hello["result"]["authMethods"][0]["type"].as_str(), kind);
        let refused = editor.call("session/new", new.clone()).await;
        assert_eq!(refused["error"]["code"], -32000, "{refused}");
        assert!(refused["error"]["message"].as_str().unwrap().contains("blinkcode login"), "{refused}");
        editor.leave().await;
    }

    let mut editor = Editor::new(&stage).await;
    let session = editor.open(&stage).await;
    let text = json!([{"type": "text", "text": "hi"}]);
    for (method, params, code) in [
        ("session/fly", json!({}), -32601),
        ("session/new", json!({"cwd": "here", "mcpServers": []}), -32602),
        ("session/new", json!({"cwd": 7}), -32602),
        ("session/prompt", json!({"sessionId": "nope", "prompt": text}), -32002),
        ("session/prompt", json!({"sessionId": session, "prompt": []}), -32602),
        ("session/set_mode", json!({"sessionId": session, "modeId": "bypass"}), -32602),
        ("session/set_mode", json!({"sessionId": session, "modeId": "fly"}), -32602),
    ] {
        let answer = editor.call(method, params.clone()).await;
        assert_eq!(answer["error"]["code"], code, "{method} {params}: {answer}");
    }
    editor.say(json!("no request")).await;
    let missing = json!({"sessionId": "0198f0a0-0000-7000-8000-000000000001", "cwd": cwd, "mcpServers": []});
    assert!(editor.call("session/load", missing).await["error"]["message"].is_string());
    assert!(editor.call("session/close", json!({"sessionId": "nope"})).await["result"].is_object());

    let broke = json!({"error": {"code": "insufficient_quota", "message": "No money"}});
    stage.model.push(Reply::error(402, broke));
    let turn = editor.prompt(&session, "go").await;
    assert!(editor.answer(turn).await["error"]["message"].as_str().unwrap().contains("No money"));
    stage.model.push(Reply::text("Fine."));
    let turn = editor.prompt(&session, "again").await;
    assert_eq!(editor.answer(turn).await["result"]["stopReason"], "end_turn");
    editor.leave().await;
}

/// A prompt that a hook of the person holds back has an answer too.
#[cfg(unix)]
#[tokio::test]
async fn a_prompt_that_is_held_back_is_answered() {
    let stage = Stage::new([]).await;
    let home = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&home).unwrap();
    let hook = json!([{"hooks": [{"type": "command", "command": "echo 'not today' >&2; exit 2"}]}]);
    std::fs::write(home.join("settings.json"), json!({"hooks": {"UserPromptSubmit": hook}}).to_string())
        .unwrap();
    let mut editor = Editor::new(&stage).await;
    let session = editor.open(&stage).await;
    let turn = editor.prompt(&session, "go").await;
    assert_eq!(editor.answer(turn).await["result"]["stopReason"], "refusal");
    while !editor.heard("agent_message_chunk").contains("not today") {
        editor.read().await.unwrap();
    }
    assert!(stage.asked().is_empty());
    editor.leave().await;
}
