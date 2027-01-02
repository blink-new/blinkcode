//! Runs the real program with a home of its own against a scripted model.

#![allow(dead_code, reason = "each test file uses its own part")]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

pub mod calls;
pub mod person;
pub mod window;

use std::{path::PathBuf, process::Stdio, time::Duration};

use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};

pub const KEY: &str = "blnk_ak_TESTTESTTESTTESTTESTTESTTESTTESTTESTTESTTESTTEST";
pub const MODEL: &str = "test/model";

pub use blinkcode_testkit::HANGS;

/// No test may reach the keychain of the computer it runs on, so the program has to be told what it has
/// instead: nothing, or `locked`, or a folder that is the keychain.
pub const NO_KEYCHAIN: (&str, &str) = (KEYCHAIN, "none");
pub const KEYCHAIN: &str = "BLINKCODE_TEST_KEYCHAIN";

pub struct Stage {
    pub model: FakeModel,
    pub home: TempDir,
    pub project: TempDir,
}

/// There nobody opens a browser, and the container is a wall of its own, so a test leaves something out.
/// That must never happen in CI without anybody noticing.
pub fn is_in_a_container() -> bool {
    let is = std::path::Path::new("/.dockerenv").exists();
    assert!(!is || std::env::var_os("CI").is_none(), "CI runs in a container, and this test needs a machine");
    is
}

/// A program that is an MCP server. The word after it says how it behaves.
pub fn test_server() -> String {
    let test = std::env::current_exe().unwrap();
    let name = format!("examples/mcp_test_server{}", std::env::consts::EXE_SUFFIX);
    let found = test.ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file());
    let found = found.expect("build it with `cargo build -p blinkcode-mcp --example mcp_test_server`");
    found.to_str().unwrap().to_owned()
}

pub struct Ended {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Stage {
    pub async fn new(replies: impl IntoIterator<Item = Reply>) -> Self {
        let model = FakeModel::start(replies).await.unwrap();
        let stage = Self { model, home: tempfile::tempdir().unwrap(), project: tempfile::tempdir().unwrap() };
        stage.has_models(&[(MODEL, 200_000)]);
        // The account behind the key. The program looks at it by itself, and that must not take an
        // answer of the model.
        let route = |path: &str, body: Value| stage.model.route(path, Reply::json(body));
        route("/api/v1/ai/key", json!({"data": {"plan": "pro", "is_free_tier": false}}));
        route("/api/v1/ai/credits", json!({"data": {"remaining": 20.0, "plan_credits": 0}}));
        route("/api/v1/plan", json!({"plan": {"id": "pro", "name": "Pro"}}));
        route("/api/usage/summary", json!({"balance": {"workspace": {"id": "wsp_1", "name": "Acme"}}}));
        stage
    }

    /// The models of the account, with their windows.
    pub fn has_models(&self, models: &[(&str, u64)]) {
        let row = |(id, window): &(&str, u64)| {
            json!({"id": id, "type": "language", "context_window": window, "max_tokens": 8_000,
                "modalities": {"input": ["text", "image"]}, "supported_parameters": ["tools"],
                "reasoning_options": [{"type": "effort", "values": ["low", "high"]}],
                "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 1.0},
                           {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]})
        };
        let rows: Vec<Value> = models.iter().map(row).collect();
        self.model.route("/api/v1/ai/models", Reply::json(json!({"data": rows})));
    }

    /// Nobody in a test asks the real OpenAI whether a key works.
    pub fn has_openai_nowhere(&self) {
        let folder = self.home.path().join("blinkcode");
        std::fs::create_dir_all(&folder).unwrap();
        let nowhere = json!({"providers": {"openai": {"baseUrl": "http://127.0.0.1:9/v1"}}});
        std::fs::write(folder.join("settings.json"), nowhere.to_string()).unwrap();
    }

    pub fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.project.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.project.path().join(name)).unwrap()
    }

    /// Its home and its project don't lie below `/tmp`, where everybody may read and write.
    pub async fn apart() -> Self {
        let mut stage = Self::new([]).await;
        (stage.home, stage.project) = (folder_apart(), folder_apart());
        // Else the project would be this repository, which is around it.
        let mut git = std::process::Command::new("git");
        git.args(["init", "-q"]).current_dir(stage.project.path()).env("GIT_CONFIG_GLOBAL", "/dev/null");
        assert!(git.status().unwrap().success());
        stage
    }

    /// The program with this home and project, and nothing of whoever runs the tests.
    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkcode"));
        command
            .args(args)
            .current_dir(self.project.path())
            .env_clear()
            .env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path())
            .env("BLINKCODE_HOME", self.home.path().join("blinkcode"))
            .env("BLINK_APIS_URL", self.model.url())
            .env("BLINK_APP_URL", self.model.url())
            .env("BLINK_API_KEY", KEY)
            .env("BLINKCODE_MODEL", MODEL)
            .envs([NO_KEYCHAIN])
            .env("BLINKCODE_TEST_ANY_DISK", "yes")
            .env("BLINKCODE_TEST_WAITS_FOR_GIT", "yes")
            .env("BLINKCODE_TEST_WAITS_FOR_UNDO", "yes")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // Without `PATHEXT` PowerShell takes a program for a document, and opens it in a window of its own.
        for name in ["PATH", "PATHEXT", "SYSTEMROOT", "SystemRoot", "TEMP", "TMP", "TMPDIR"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command
    }

    pub async fn run(&self, args: &[&str]) -> Ended {
        self.end(self.command(args), None).await
    }

    pub async fn run_with_stdin(&self, args: &[&str], stdin: &str) -> Ended {
        self.end(self.command(args), Some(stdin)).await
    }

    pub async fn end(&self, mut command: Command, stdin: Option<&str>) -> Ended {
        if stdin.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command.spawn().unwrap();
        if let Some(text) = stdin {
            let mut pipe = child.stdin.take().unwrap();
            pipe.write_all(text.as_bytes()).await.unwrap();
        }
        ended(child).await
    }

    /// Returns when the model was asked so often.
    pub async fn until_asked(&self, times: usize) {
        let look = async {
            while self.asked().len() < times {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(HANGS, look).await.unwrap_or_else(|_| panic!("it was not asked {times} times"));
    }

    /// The requests for an answer, without the model list.
    pub fn asked(&self) -> Vec<Value> {
        self.model
            .requests()
            .into_iter()
            .filter(|request| request.path.ends_with("/chat/completions"))
            .map(|request| request.body)
            .collect()
    }
}

async fn read_all(from: &mut Option<impl AsyncRead + Unpin>, into: &mut Vec<u8>) {
    if let Some(from) = from {
        from.read_to_end(into).await.unwrap();
    }
}

pub async fn ended(mut child: tokio::process::Child) -> Ended {
    drop(child.stdin.take());
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let end = async {
        tokio::join!(read_all(&mut out, &mut stdout), read_all(&mut err, &mut stderr));
        child.wait().await.unwrap()
    };
    let Ok(status) = tokio::time::timeout(HANGS, end).await else {
        let (out, err) = (String::from_utf8_lossy(&stdout), String::from_utf8_lossy(&stderr));
        panic!("the program did not end in {HANGS:?}. It said:\n{out}\n{err}");
    };
    Ended {
        code: status.code(),
        stdout: String::from_utf8(stdout).expect("stdout is UTF-8"),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }
}

impl Ended {
    /// Every line of stdout as JSON. One that isn't fails the test.
    pub fn lines(&self) -> Vec<Value> {
        self.stdout
            .lines()
            .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{error} in {line:?}")))
            .collect()
    }

    pub fn result(&self) -> Value {
        let results: Vec<Value> = self.lines().into_iter().filter(|line| line["type"] == "result").collect();
        assert_eq!(results.len(), 1, "exactly one result: {}\n{}", self.stdout, self.stderr);
        assert_eq!(self.lines().last().unwrap()["type"], "result", "the result is the last line");
        results.into_iter().next().unwrap()
    }
}

/// The text of the last message of a request.
pub fn last_text(request: &Value) -> String {
    text_of(request["messages"].as_array().unwrap().last().unwrap())
}

pub fn text_of(message: &Value) -> String {
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => {
            parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    }
}

pub fn folder_apart() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// A program that is spoken to line by line.
pub struct Talk {
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
}

impl Talk {
    pub fn with(child: &mut tokio::process::Child) -> Self {
        let out = child.stdout.take().unwrap();
        let lines = tokio::io::AsyncBufReadExt::lines(tokio::io::BufReader::new(out));
        Self { stdin: child.stdin.take().unwrap(), lines }
    }

    pub async fn say(&mut self, line: &str) {
        self.stdin.write_all(format!("{line}\n").as_bytes()).await.unwrap();
    }

    /// Nothing more is said. Reads what still comes.
    pub async fn finish(mut self) {
        drop(self.stdin);
        while self.lines.next_line().await.unwrap().is_some() {}
    }

    /// Reads until one of these events comes, whatever else is said.
    pub async fn either(&mut self, kinds: &[&str]) -> Value {
        let read = async {
            while let Some(line) = self.lines.next_line().await.unwrap() {
                let event: Value = serde_json::from_str(&line).unwrap();
                if kinds.iter().any(|kind| event["type"] == *kind) {
                    return event;
                }
            }
            panic!("the program ended before {kinds:?}");
        };
        tokio::time::timeout(HANGS, read).await.unwrap_or_else(|_| panic!("none of {kinds:?} came"))
    }

    /// Reads until the main agent has an event of this kind.
    pub async fn until(&mut self, kind: &str) -> Value {
        // The turns of an agent are its own business.
        self.until_one(kind, |event| event["agent_id"].is_null() || kind.starts_with("agent_")).await
    }

    /// The same for an event of anybody.
    pub async fn until_anybody(&mut self, kind: &str) -> Value {
        self.until_one(kind, |_| true).await
    }

    async fn until_one(&mut self, kind: &str, fits: impl Fn(&Value) -> bool) -> Value {
        let mut last = String::new();
        let read = async {
            while let Some(line) = self.lines.next_line().await.unwrap() {
                let event: Value = serde_json::from_str(&line).unwrap();
                last = line;
                if event["type"] == kind && fits(&event) {
                    return event;
                }
                assert_ne!(event["type"], "notice", "{event}");
            }
            panic!("the program ended before {kind}");
        };
        let came = tokio::time::timeout(HANGS, read).await;
        came.unwrap_or_else(|_| panic!("no {kind} came, and this was the last: {last}"))
    }

    /// The same, however long it takes and whatever is said meanwhile.
    pub async fn until_any(&mut self, kind: &str) -> Value {
        while let Some(line) = self.lines.next_line().await.unwrap() {
            let event: Value = serde_json::from_str(&line).unwrap();
            if event["type"] == kind {
                return event;
            }
        }
        panic!("the program ended before {kind}");
    }
}

/// A line for `--input-format stream-json`, as scripts for Claude Code write it.
pub fn said(text: &str) -> String {
    json!({"type": "user", "message": {"content": text}}).to_string()
}

/// The file of a session.
pub fn file_of(stage: &Stage, id: &str) -> PathBuf {
    let sessions = stage.home.path().join("blinkcode/data/sessions");
    let folders = std::fs::read_dir(sessions).unwrap().flatten().map(|entry| entry.path());
    folders.map(|folder| folder.join(format!("{id}.jsonl"))).find(|path| path.exists()).unwrap()
}
