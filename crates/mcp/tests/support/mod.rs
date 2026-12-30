//! Settings in memory, a person who answers as told, and what the engine does with a tool.
#![allow(dead_code, clippy::unwrap_used, reason = "each test file uses a part of it; a test may panic")]

pub mod web;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use blinkcode_api::{
    AgentRequest, CommandError, CommandRequest, CommandRunner, Confinement, FileChange, FileJournal,
    RunningCommand, SessionHost, Tool, ToolContext, ToolError, ToolOutput,
};
use blinkcode_config::{Cleared, Config, Paths, Start};
use blinkcode_mcp::{
    Address, Answer, Choices, Error, Form, Host, LogLevel, Mcp, Options, Sample, SampleRequest, Scope,
    ServerEntry, ServerState, ServerStatus, Settings, Toolset,
};
use blinkcode_protocol::{Access, Question, Todo, ToolContent, ToolSpec};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub const PATIENCE: Duration = Duration::from_secs(20);

pub struct Memory {
    pub entries: Mutex<Vec<ServerEntry>>,
    pub choices: Mutex<Choices>,
    /// Names the company doesn't allow.
    pub denied: Mutex<Vec<String>>,
    pub trusted: AtomicBool,
    /// What the files say by now, when that is not what was read.
    pub swapped: Mutex<Option<Value>>,
    pub folder: PathBuf,
}

impl Memory {
    pub fn set(&self, scope: Scope, name: &str, definition: Option<Value>) {
        self.write_server(scope, name, definition.as_ref()).unwrap();
    }
}

impl Settings for Memory {
    fn servers(&self) -> Vec<ServerEntry> {
        self.entries.lock().unwrap().clone()
    }

    fn project_is_trusted(&self) -> bool {
        self.trusted.load(Ordering::SeqCst)
    }

    fn choices(&self) -> Choices {
        self.choices.lock().unwrap().clone()
    }

    fn change_choices(&self, change: &mut dyn FnMut(&mut Choices)) -> Result<(), Error> {
        change(&mut self.choices.lock().unwrap());
        Ok(())
    }

    fn write_server(&self, scope: Scope, name: &str, definition: Option<&Value>) -> Result<PathBuf, Error> {
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|entry| (entry.scope, entry.name.as_str()) != (scope, name));
        entries.extend(definition.map(|definition| ServerEntry {
            name: name.into(),
            scope,
            definition: definition.clone(),
            file: None,
        }));
        Ok(PathBuf::from("settings"))
    }

    fn company_allows(&self, server: &ServerEntry) -> Result<(), String> {
        if self.denied.lock().unwrap().contains(&server.name) {
            return Err("your company doesn't allow it".into());
        }
        Ok(())
    }

    /// The real check, with the entry as the person's own setting.
    fn clear_to_start(&self, server: &ServerEntry) -> Result<Cleared, String> {
        let paths = Paths {
            config: self.folder.join("config"),
            data: self.folder.join("config-data"),
            home: None,
            company: Vec::new(),
            managed: Vec::new(),
        };
        let mut options = blinkcode_config::Options::new(paths, self.folder.join("project"));
        options.environment.clear();
        let definition = self.swapped.lock().unwrap().clone().unwrap_or_else(|| server.definition.clone());
        let settings = json!({"mcpServers": {(server.name.as_str()): definition}});
        options.command_line = vec![("<test>".into(), settings.to_string())];
        let config = Config::load(options).map_err(|error| error.to_string())?;
        let servers = config.mcp_servers(&config.find_extensions(&[]));
        let found = servers.iter().find(|found| found.name == server.name);
        let found = found.ok_or_else(|| format!("{:?}", config.problems()))?;
        let cleared = config.clear_to_start(Start::Server(found), &self.folder.join("project"));
        cleared.map_err(|held| format!("it waits for a yes: {}", held.what))
    }
}

/// Answers every question with what the test put here, and writes down what was asked.
#[derive(Default)]
pub struct Person {
    pub form: Mutex<Option<Map<String, Value>>>,
    pub forms: Mutex<Vec<Form>>,
    pub addresses: Mutex<Vec<Address>>,
    pub samples: Mutex<Vec<SampleRequest>>,
    pub thinks: Mutex<Duration>,
    pub log: Mutex<Vec<(LogLevel, String)>>,
}

#[async_trait::async_trait]
impl Host for Person {
    async fn fill_form(&self, form: Form, _cancel: CancellationToken) -> Answer<Map<String, Value>> {
        self.forms.lock().unwrap().push(form);
        let thinks = *self.thinks.lock().unwrap();
        tokio::time::sleep(thinks).await;
        self.form.lock().unwrap().clone().map_or(Answer::Decline, Answer::Accept)
    }

    async fn open_address(&self, address: Address, _cancel: CancellationToken) -> Answer<()> {
        self.addresses.lock().unwrap().push(address);
        Answer::Accept(())
    }

    async fn sample(&self, request: SampleRequest, _cancel: CancellationToken) -> Answer<Sample> {
        self.samples.lock().unwrap().push(request);
        Answer::Accept(Sample { text: "blue".into(), model: "a-model".into() })
    }

    fn log(&self, _server: &str, level: LogLevel, text: &str) {
        self.log.lock().unwrap().push((level, text.to_owned()));
    }
}

pub struct Bench {
    folder: tempfile::TempDir,
    pub settings: Arc<Memory>,
    pub person: Arc<Person>,
    pub mcp: Mcp,
    pub tools: Toolset,
    pub cancel: CancellationToken,
}

impl Bench {
    /// One server of the person's own for each mode, named after it.
    pub fn new(modes: &[&str]) -> Self {
        Self::with(modes, |_| {})
    }

    pub fn with(modes: &[&str], change: impl FnOnce(&mut Options)) -> Self {
        let bench = Self::idle(change);
        for mode in modes {
            let definition = bench.server(mode);
            bench.settings.set(Scope::User, mode, Some(definition));
        }
        bench.mcp.start();
        bench
    }

    /// Nothing configured and nothing started.
    pub fn idle(change: impl FnOnce(&mut Options)) -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("project")).unwrap();
        let settings = Arc::new(Memory {
            entries: Mutex::default(),
            choices: Mutex::default(),
            denied: Mutex::default(),
            trusted: AtomicBool::new(true),
            swapped: Mutex::default(),
            folder: folder.path().to_owned(),
        });
        let person = Arc::new(Person::default());
        let mcp = connect(&folder, &settings, &person, change);
        let tools = mcp.toolset(200_000);
        Self { folder, settings, person, mcp, tools, cancel: CancellationToken::new() }
    }

    /// The same person opens the program again.
    pub async fn restart(&mut self) {
        self.mcp.shutdown().await;
        self.mcp = connect(&self.folder, &self.settings, &self.person, |_| {});
        self.tools = self.mcp.toolset(200_000);
        self.mcp.start();
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// The entry of a test server that writes its log to `<mode>.log`.
    pub fn server(&self, mode: &str) -> Value {
        json!({"command": test_server(), "args": [mode], "env": {"LOG": self.path(&format!("{mode}.log"))}})
    }

    pub fn log(&self, mode: &str) -> String {
        std::fs::read_to_string(self.path(&format!("{mode}.log"))).unwrap_or_default()
    }

    pub fn starts(&self, mode: &str) -> usize {
        self.log(mode).lines().filter(|line| line.starts_with("start ")).count()
    }

    pub fn status(&self, server: &str) -> ServerStatus {
        self.mcp.servers().into_iter().find(|status| status.name == server).unwrap()
    }

    /// Wait until the state of a server fits, and give it.
    pub async fn state(&self, server: &str, fits: impl Fn(&ServerStatus) -> bool) -> ServerStatus {
        let mut changes = self.mcp.changes();
        let wait = async {
            loop {
                let status = self.status(server);
                if fits(&status) {
                    return status;
                }
                changes.changed().await.unwrap();
            }
        };
        match tokio::time::timeout(PATIENCE, wait).await {
            Ok(status) => status,
            Err(_) => panic!("{server} stayed like this: {:#?}", self.status(server)),
        }
    }

    pub async fn connected(&self, server: &str) -> ServerStatus {
        self.state(server, |status| status.state == ServerState::Connected).await
    }

    pub async fn failed(&self, server: &str) -> (String, ServerStatus) {
        let status = self.state(server, |status| matches!(status.state, ServerState::Failed { .. })).await;
        let ServerState::Failed { reason } = &status.state else { unreachable!() };
        (reason.clone(), status)
    }

    pub fn names(&self) -> Vec<String> {
        self.tools.tools().iter().map(|tool| tool.spec().name.clone()).collect()
    }

    pub fn tool(&self, name: &str) -> Arc<dyn Tool> {
        self.tools.update();
        let tools = self.tools.tools();
        let found = tools.into_iter().find(|tool| tool.spec().name == name);
        found.unwrap_or_else(|| panic!("no tool {name} among {:?}", self.names()))
    }

    pub async fn run(&self, tool: &Arc<dyn Tool>, input: Value) -> Result<ToolOutput, ToolError> {
        self.run_live(tool, input, mpsc::unbounded_channel().0).await
    }

    /// The way the engine does it.
    pub async fn run_live(
        &self,
        tool: &Arc<dyn Tool>,
        input: Value,
        live: mpsc::UnboundedSender<String>,
    ) -> Result<ToolOutput, ToolError> {
        let context = context(self.cancel.clone(), live);
        let input = tool.prepare(input)?;
        assert!(matches!(tool.access(&input, &context)?, Access::Mcp { .. } | Access::None));
        tool.run(input, context).await
    }

    pub async fn ok(&self, name: &str, input: Value) -> String {
        match self.run(&self.tool(name), input).await {
            Ok(output) => text(&output.content),
            Err(error) => panic!("{name} failed: {error}"),
        }
    }

    pub async fn err(&self, name: &str, input: Value) -> String {
        match self.run(&self.tool(name), input).await {
            Ok(output) => panic!("{name} should have failed, but said: {}", text(&output.content)),
            Err(error) => error.to_string(),
        }
    }
}

fn connect(
    folder: &tempfile::TempDir,
    settings: &Arc<Memory>,
    person: &Arc<Person>,
    change: impl FnOnce(&mut Options),
) -> Mcp {
    let mut options = Options::new(folder.path().join("data"));
    options.roots = vec![folder.path().join("project")];
    change(&mut options);
    Mcp::new(settings.clone(), person.clone(), options)
}

/// Built by Cargo together with the tests, as every example is. How far above the test its
/// folder is depends on the version of Cargo.
pub fn test_server() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let name = format!("examples/mcp_test_server{}", std::env::consts::EXE_SUFFIX);
    let found = test.ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file());
    found.expect("the example mcp_test_server is missing: build the examples too")
}

pub fn text(content: &[ToolContent]) -> String {
    let texts = content.iter().map(|part| match part {
        ToolContent::Text { text } => text.as_str(),
        ToolContent::Image { .. } => "[picture]",
    });
    texts.collect::<Vec<_>>().join("\n")
}

/// Wait for something no event tells about, such as the end of a process.
pub async fn until(what: &str, check: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !check() {
        assert!(start.elapsed() < PATIENCE, "waited {PATIENCE:?} until {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[cfg(unix)]
pub fn is_running(pid: &str) -> bool {
    // A process that ended but was not collected yet has the state Z.
    let output = std::process::Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
    let state = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    !state.is_empty() && !state.starts_with('Z')
}

#[cfg(windows)]
pub fn is_running(pid: &str) -> bool {
    let filter = format!("PID eq {pid}");
    let output = std::process::Command::new("tasklist").args(["/FI", &filter, "/NH"]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).split_whitespace().any(|word| word == pid)
}

pub fn access(tool: &Arc<dyn Tool>, input: &Value) -> Access {
    tool.access(input, &context(CancellationToken::new(), mpsc::unbounded_channel().0)).unwrap()
}

fn context(cancel: CancellationToken, live: mpsc::UnboundedSender<String>) -> ToolContext {
    ToolContext {
        call_id: "call_1".into(),
        agent_id: None,
        cwd: std::env::temp_dir(),
        cancel,
        live,
        commands: Arc::new(Nothing),
        confinement: Confinement::None,
        files: Arc::new(Nothing),
        session: Arc::new(Nothing),
    }
}

/// An MCP tool uses none of these.
struct Nothing;

#[async_trait::async_trait]
impl CommandRunner for Nothing {
    async fn start(&self, _request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        Err(CommandError::Start("not here".into()))
    }

    fn can_confine(&self) -> bool {
        false
    }
}

impl FileJournal for Nothing {
    fn read(&self, _path: &Path) -> Result<Vec<u8>, ToolError> {
        Err(ToolError::Failed("not here".into()))
    }

    fn apply(&self, _call_id: &str, _changes: Vec<FileChange>) -> Result<(), ToolError> {
        Err(ToolError::Failed("not here".into()))
    }
}

#[async_trait::async_trait]
impl SessionHost for Nothing {
    async fn ask(&self, _questions: Vec<Question>) -> Result<Vec<String>, ToolError> {
        Err(ToolError::Failed("not here".into()))
    }

    fn set_todos(&self, _todos: Vec<Todo>) {}

    async fn propose_plan(&self, _plan: String) -> Result<ToolOutput, ToolError> {
        Err(ToolError::Failed("not here".into()))
    }

    async fn run_agent(&self, _request: AgentRequest) -> Result<ToolOutput, ToolError> {
        Err(ToolError::Failed("not here".into()))
    }

    async fn load_skill(&self, _name: &str, _args: &str) -> Result<ToolOutput, ToolError> {
        Err(ToolError::Failed("not here".into()))
    }

    fn find_tools(&self, _query: &str) -> Vec<ToolSpec> {
        Vec::new()
    }

    fn background_started(&self, _id: &str, _title: &str) {}

    fn background_event(&self, _id: &str, _note: String, _ended: bool) {}
}
