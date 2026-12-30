//! A person, the real screen, the real engine and a real model client, with a scripted model
//! at the other end. Only what isn't built yet is faked: files, commands and permissions.
//!
//! The program under test is this test binary itself, started again inside a terminal.

use std::{fs, path::Path, time::Duration};

use blinkcode_api::{
    CommandError, CommandRequest, CommandRunner, Confinement, FileChange, FileJournal, RunningCommand, Tool,
    ToolContext, ToolError, ToolOutput,
};
use blinkcode_engine::{
    Compaction, Limits, ModelCatalog, ModelInfo, Parts, PermissionCheck, Permissions, Price, RetryPolicy,
    SessionOptions, Unrecorded, Verdict,
};
use blinkcode_models::{Client, ClientOptions, Endpoint};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{Access, Masker, PermissionMode, RuleScope, Secret, ToolSpec};
use blinkcode_testkit::{Answers, FakeModel, Key, Reply, Terminal, TerminalOptions};
use serde_json::{Value, json};

use super::*;

const MODEL_URL: &str = "BLINKCODE_TEST_MODEL_URL";

struct Nothing;

#[async_trait::async_trait]
impl CommandRunner for Nothing {
    async fn start(&self, _: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        Err(CommandError::Start("no commands in this test".into()))
    }

    fn can_confine(&self) -> bool {
        true
    }
}

impl FileJournal for Nothing {
    fn read(&self, _: &Path) -> Result<Vec<u8>, ToolError> {
        Err(ToolError::Failed("no files in this test".into()))
    }

    fn apply(&self, _: &str, _: Vec<FileChange>) -> Result<(), ToolError> {
        Err(ToolError::Failed("no files in this test".into()))
    }
}

impl ModelCatalog for Nothing {
    fn info(&self, _: &str) -> ModelInfo {
        let price = Price { input: 0.25, cached_input: 0.005, output: 1.0 };
        ModelInfo { context_window: 200_000, price: Some(price), ..ModelInfo::default() }
    }
}

/// Asks about everything, once.
impl Permissions for Nothing {
    fn check(&self, _: &PermissionCheck<'_>) -> Verdict {
        Verdict::Ask {
            reason: "No rule allows it.".into(),
            suggested_rule: None,
            destructive: false,
            confinement: Confinement::None,
        }
    }

    fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
        Ok(())
    }
}

/// Says that its command went well.
struct Bash(ToolSpec);

impl Bash {
    fn new() -> Self {
        Self(ToolSpec {
            name: "Bash".into(),
            description: "Runs a command".into(),
            input_schema: json!({"type": "object", "properties": {"command": {"type": "string"}}}),
        })
    }
}

#[async_trait::async_trait]
impl Tool for Bash {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let command = input["command"].as_str().unwrap_or("").to_owned();
        Ok(Access::Execute { command, cwd: context.cwd.clone(), unconfined_reason: None })
    }

    fn title(&self, input: &Value) -> String {
        input["command"].as_str().unwrap_or("").to_owned()
    }

    async fn run(&self, _: Value, _: ToolContext) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::text("12 passed"))
    }
}

/// Not a test: what runs inside the terminal, when a test below starts this binary again.
#[test]
#[ignore = "the program that the other tests start"]
fn the_program() {
    let Ok(url) = std::env::var(MODEL_URL) else { return };
    let start = async move {
        let mut endpoint = Endpoint::preset("openai").ok_or("no such endpoint")?.with_key(Secret::new("k"));
        endpoint.base_url = format!("{url}/v1");
        endpoint.urls.clear();
        endpoint.models_url = None;
        let client = Client::new(endpoint, Net::new(Settings::default()), ClientOptions::default());
        let parts = Parts {
            model: Arc::new(client),
            catalog: Arc::new(Nothing),
            tools: vec![Arc::new(Bash::new())],
            commands: Arc::new(Nothing),
            files: Arc::new(Nothing),
            permissions: Arc::new(Nothing),
            log: Arc::new(Unrecorded::default()),
        };
        let options = SessionOptions {
            session_id: "s".into(),
            conversation: None,
            cwd: std::env::temp_dir(),
            model: "a-model".into(),
            effort: None,
            permission_mode: PermissionMode::Default,
            system_prompt: "Be good.".into(),
            opening: None,
            limits: Limits::default(),
            compaction: Compaction::default(),
            attended: true,
            retry: RetryPolicy::default(),
            masker: Masker::default(),
            version: "1".into(),
            resume: None,
        };
        Ok(Session::start(parts, options))
    };
    let exit = show(Front::here(), start);
    // The harness would print its own lines into the terminal.
    std::process::exit(exit as i32);
}

fn start(url: &str, folder: &Path) -> Terminal {
    let mut env: Vec<(String, String)> = ["PATH", "SystemRoot", "SYSTEMROOT", "TEMP", "TMP", "ComSpec"]
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), std::env::var(name).ok()?)))
        .collect();
    env.push((MODEL_URL.into(), url.into()));
    env.push(("HOME".into(), folder.parent().unwrap().display().to_string()));
    env.push(("USERPROFILE".into(), folder.parent().unwrap().display().to_string()));
    let options = TerminalOptions {
        program: std::env::current_exe().unwrap(),
        args: ["interactive::tests::the_program", "--exact", "--ignored", "--nocapture", "--quiet"]
            .map(str::to_owned)
            .to_vec(),
        cwd: folder.into(),
        env,
        rows: 40,
        cols: 100,
    };
    Terminal::start_with(options, Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")).unwrap()
}

/// A home with a project in it, on a branch.
fn project() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    // As the program sees it: on macOS the temporary folder is a link.
    let folder = home.path().canonicalize().unwrap().join("orders");
    fs::create_dir_all(folder.join(".git")).unwrap();
    fs::create_dir_all(folder.join("src")).unwrap();
    fs::write(folder.join(".git/HEAD"), "ref: refs/heads/fix/retry\n").unwrap();
    fs::write(folder.join(".gitignore"), "secret.txt\n").unwrap();
    fs::write(folder.join("secret.txt"), "x").unwrap();
    fs::write(folder.join("src/retry.rs"), "x").unwrap();
    (home, folder)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_asks_and_sees_the_answer() {
    let model = FakeModel::start([
        Reply::tool_calls(&[("c1", "Bash", json!({"command": "cargo test retry"}))]),
        Reply::text("All **12** tests pass."),
    ])
    .await
    .unwrap();
    let (_home, folder) = project();
    let mut terminal = start(model.url(), &folder);
    terminal.wait_for("Ask for anything").unwrap();
    terminal.wait_for("fix/retry").unwrap();
    terminal.type_text("run the tests").unwrap();
    terminal.press(Key::Enter).unwrap();

    terminal.wait_for("Run this command?").unwrap();
    terminal.wait_for("cargo test retry").unwrap();
    assert_eq!(model.requests().len(), 1, "nothing goes on before the answer");
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Enter).unwrap();

    terminal.wait_for("All 12 tests pass.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    assert!(terminal.screen().contains("› run the tests"), "{}", terminal.screen());
    let second = model.requests()[1].body.to_string();
    assert!(second.contains("12 passed") && second.contains("run the tests"), "{second}");

    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("ctrl+c again leaves").unwrap();
    terminal.press(Key::Ctrl('c')).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
}

/// TUI-136, TUI-239: `@` offers what the project has, and not what it hides.
#[tokio::test(flavor = "multi_thread")]
async fn files_of_the_project_are_offered() {
    let model = FakeModel::start([Reply::text("ok")]).await.unwrap();
    let (_home, folder) = project();
    let terminal = start(model.url(), &folder);
    terminal.wait_for("Ask for anything").unwrap();
    terminal.type_text("@s").unwrap();
    terminal.wait_for("src/retry.rs").unwrap();
    assert!(!terminal.screen().contains("secret.txt") && !terminal.screen().contains("HEAD"));
}

/// TUI-273, TUI-314: the model never ends its answer, and leaving is still quick.
#[tokio::test(flavor = "multi_thread")]
async fn a_stuck_answer_is_stopped_and_left_at_once() {
    let slow = Reply::text(&"word ".repeat(500)).with_pause(Duration::from_millis(200));
    let model = FakeModel::start([slow]).await.unwrap();
    let (_home, folder) = project();
    let mut terminal = start(model.url(), &folder);
    terminal.wait_for("Ask for anything").unwrap();
    terminal.type_text("go on for ever").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("word word").unwrap();
    let begun = std::time::Instant::now();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Stopped after").unwrap();
    for _ in 0..2 {
        terminal.press(Key::Ctrl('c')).unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    assert!(begun.elapsed() < Duration::from_secs(3), "{:?}", begun.elapsed());
}
