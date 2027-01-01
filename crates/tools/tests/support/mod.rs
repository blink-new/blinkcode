//! A real folder, real files and a real shell for the tools, and a session that takes notes.
#![allow(dead_code, clippy::unwrap_used, reason = "each test file uses a part of it; a test may panic")]

use std::{
    collections::HashMap,
    io::{Read, Seek},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use blinkcode_api::{
    AgentRequest, CommandRunner, Confinement, FileChange, FileJournal, SessionHost, Tool, ToolContext,
    ToolError, ToolOutput,
};
use blinkcode_protocol::{Access, Masker, Question, Todo, ToolContent, ToolSpec};
use blinkcode_sandbox::SandboxRunner;
use blinkcode_tools::{ToolOptions, builtin};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct Bench {
    folder: tempfile::TempDir,
    outputs: tempfile::TempDir,
    pub tools: Vec<Arc<dyn Tool>>,
    pub host: Arc<Host>,
    pub files: Arc<Files>,
    pub cancel: CancellationToken,
    pub notes_steps: bool,
    pub confinement: Confinement,
    /// The runner of the program itself.
    pub commands: Arc<dyn CommandRunner>,
    pub agent: Option<String>,
}

impl Bench {
    pub fn new() -> Self {
        Self::with(|_| {})
    }

    pub fn with(change: impl FnOnce(&mut ToolOptions)) -> Self {
        let outputs = tempfile::tempdir().unwrap();
        let mut options = ToolOptions::new(outputs.path());
        // However full this machine is.
        options.room = Arc::new(|_| Ok(u64::MAX));
        change(&mut options);
        let mut bench = Self {
            folder: tempfile::tempdir().unwrap(),
            outputs,
            tools: builtin(options),
            host: Arc::default(),
            files: Arc::default(),
            cancel: CancellationToken::new(),
            notes_steps: false,
            confinement: Confinement::None,
            commands: Arc::new(SandboxRunner::new()),
            agent: None,
        };
        // The same tests once more, with every command held to the project.
        if std::env::var_os("BLINKCODE_TEST_CONFINED").is_some() {
            bench.confinement = bench.confined();
        }
        bench
    }

    pub fn confined(&self) -> Confinement {
        Confinement::Sandbox {
            writable: vec![self.root(), self.outputs.path().into()],
            unreadable: vec![],
            read_only: vec![],
            readable: vec![],
            without_variables: Vec::new(),
            unix_sockets: vec![],
            network: false,
            only_hosts: None,
            alone: false,
            local_ports: vec![],
        }
    }

    /// The project folder, by its real name.
    pub fn root(&self) -> PathBuf {
        dunce(self.folder.path().canonicalize().unwrap())
    }

    pub fn outputs(&self) -> &Path {
        self.outputs.path()
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.root().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    pub fn read(&self, name: &str) -> String {
        String::from_utf8(self.bytes(name)).unwrap()
    }

    pub fn bytes(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.root().join(name)).unwrap()
    }

    pub fn tool(&self, name: &str) -> &Arc<dyn Tool> {
        self.tools.iter().find(|tool| tool.spec().name == name).unwrap()
    }

    pub fn context(&self) -> ToolContext {
        ToolContext {
            call_id: "call_1".into(),
            agent_id: self.agent.clone(),
            cwd: self.root(),
            cancel: self.cancel.clone(),
            live: mpsc::unbounded_channel().0,
            commands: self.commands.clone(),
            confinement: self.confinement.clone(),
            files: self.files.clone(),
            session: self.host.clone(),
            secrets: blinkcode_api::CallSecrets::default(),
            notes_steps: self.notes_steps,
        }
    }

    pub fn access(&self, name: &str, input: Value) -> Result<Access, ToolError> {
        let tool = self.tool(name);
        tool.access(&tool.prepare(input)?, &self.context())
    }

    /// Call a tool the way the engine does.
    pub async fn call(&self, name: &str, input: Value) -> Result<ToolOutput, ToolError> {
        let (tool, context) = (self.tool(name), self.context());
        let input = tool.prepare(input)?;
        tool.access(&input, &context)?;
        tool.run(input, context).await
    }

    pub async fn ok(&self, name: &str, input: Value) -> String {
        match self.call(name, input).await {
            Ok(output) => {
                assert!(!output.is_error, "{name} failed: {}", text(&output));
                text(&output)
            }
            Err(error) => panic!("{name} failed: {error}"),
        }
    }

    /// The words of a refusal, or of a result that is marked as an error.
    pub async fn err(&self, name: &str, input: Value) -> String {
        match self.call(name, input).await {
            Ok(output) if output.is_error => text(&output),
            Ok(output) => panic!("{name} should have failed, but said: {}", text(&output)),
            Err(error) => error.to_string(),
        }
    }
}

pub fn text(output: &ToolOutput) -> String {
    output
        .content
        .iter()
        .filter_map(|part| match part {
            ToolContent::Text { text } => Some(text.as_str()),
            ToolContent::Image { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Windows writes real names as `\\?\C:\…`, which no tool prints.
fn dunce(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(plain) => PathBuf::from(plain),
        None => path,
    }
}

#[derive(Default)]
pub struct Host {
    pub answers: Mutex<Vec<String>>,
    pub questions: Mutex<Vec<Question>>,
    pub todos: Mutex<Vec<Todo>>,
    pub plans: Mutex<Vec<String>>,
    pub agents: Mutex<Vec<AgentRequest>>,
    pub skills: Mutex<Vec<(String, String)>>,
    pub found: Mutex<Vec<ToolSpec>>,
    pub listed: Mutex<Vec<String>>,
    pub is_starting: std::sync::atomic::AtomicBool,
    pub started: Mutex<Vec<(String, String)>>,
    pub events: Mutex<Vec<(String, String, bool)>>,
    pub changed: tokio::sync::Notify,
    pub masker: Masker,
}

impl Host {
    /// Wait until the model would have been woken by a note that fits.
    pub async fn event(&self, fits: impl Fn(&str, bool) -> bool) -> String {
        let wait = async {
            loop {
                let changed = self.changed.notified();
                let events = self.events.lock().unwrap().clone();
                if let Some((_, note, _)) = events.iter().find(|(_, note, ended)| fits(note, *ended)) {
                    return note.clone();
                }
                changed.await;
            }
        };
        tokio::time::timeout(blinkcode_testkit::HANGS, wait).await.expect("no such event")
    }
}

#[async_trait::async_trait]
impl SessionHost for Host {
    fn masker(&self) -> Masker {
        self.masker.clone()
    }
    async fn ask(&self, questions: Vec<Question>) -> Result<Vec<String>, ToolError> {
        *self.questions.lock().unwrap() = questions;
        Ok(self.answers.lock().unwrap().clone())
    }

    fn set_todos(&self, todos: Vec<Todo>) {
        *self.todos.lock().unwrap() = todos;
    }

    async fn propose_plan(&self, plan: String) -> Result<ToolOutput, ToolError> {
        self.plans.lock().unwrap().push(plan);
        Ok(ToolOutput::text("Approved."))
    }

    async fn run_agent(&self, request: AgentRequest) -> Result<ToolOutput, ToolError> {
        self.agents.lock().unwrap().push(request);
        Ok(ToolOutput::text("The report."))
    }

    async fn load_skill(&self, name: &str, args: &str) -> Result<ToolOutput, ToolError> {
        self.skills.lock().unwrap().push((name.into(), args.into()));
        Ok(ToolOutput::text("Do it like this."))
    }

    async fn wait_for_tools(&self) -> bool {
        self.is_starting.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn find_tools(&self, _query: &str) -> Vec<ToolSpec> {
        self.found.lock().unwrap().clone()
    }

    fn is_listed(&self, name: &str) -> bool {
        self.listed.lock().unwrap().iter().any(|listed| listed == name)
    }

    fn background_started(&self, id: &str, title: &str) {
        self.started.lock().unwrap().push((id.into(), title.into()));
    }

    fn background_event(&self, id: &str, note: String, ended: bool) {
        self.events.lock().unwrap().push((id.into(), note, ended));
        self.changed.notify_waiters();
    }
}

/// The promise of [`FileJournal`] in its smallest form.
#[derive(Default)]
pub struct Files {
    known: Mutex<HashMap<PathBuf, Vec<u8>>>,
}

impl FileJournal for Files {
    fn read(&self, path: &Path, mut file: &std::fs::File) -> Result<Vec<u8>, ToolError> {
        let mut content = Vec::new();
        let read = file.rewind().and_then(|()| file.read_to_end(&mut content));
        read.map_err(|e| ToolError::Failed(e.to_string()))?;
        self.known.lock().unwrap().insert(path.to_owned(), content.clone());
        Ok(content)
    }

    fn apply(&self, _call_id: &str, changes: Vec<FileChange>) -> Result<(), ToolError> {
        let mut known = self.known.lock().unwrap();
        for change in &changes {
            if std::fs::read(&change.path).ok().as_ref() != known.get(&change.path) {
                let path = change.path.display();
                return Err(ToolError::Failed(format!("{path} is not what you last read. Read it again.")));
            }
        }
        for change in changes {
            match change.content {
                Some(content) => {
                    std::fs::create_dir_all(change.path.parent().unwrap()).unwrap();
                    std::fs::write(&change.path, &content)
                        .map_err(|e| ToolError::Failed(format!("{}: {e}", change.path.display())))?;
                    known.insert(change.path, content);
                }
                None => {
                    std::fs::remove_file(&change.path).unwrap();
                    known.remove(&change.path);
                }
            }
        }
        Ok(())
    }
}

/// The session ends: its tools go, its folders stay a little longer.
pub fn without_tools(mut bench: Bench) -> Bench {
    bench.tools.clear();
    bench
}
