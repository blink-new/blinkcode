//! A place for a tool to run in that gives it nothing.
#![allow(dead_code, reason = "the test server and the tests use different parts")]

use std::{path::Path, sync::Arc};

use blinkcode_api::{
    AgentRequest, CommandError, CommandRequest, CommandRunner, Confinement, FileChange, FileJournal,
    RunningCommand, SessionHost, ToolContext, ToolError, ToolOutput,
};
use blinkcode_protocol::{Question, Todo, ToolSpec};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub fn context(cancel: CancellationToken, live: mpsc::UnboundedSender<String>) -> ToolContext {
    context_in(cancel, live, Arc::new(Nothing))
}

pub fn context_in(
    cancel: CancellationToken,
    live: mpsc::UnboundedSender<String>,
    session: Arc<dyn SessionHost>,
) -> ToolContext {
    ToolContext {
        call_id: "call_1".into(),
        agent_id: None,
        cwd: std::env::temp_dir(),
        cancel,
        live,
        commands: Arc::new(Nothing),
        confinement: Confinement::None,
        files: Arc::new(Nothing),
        session,
        secrets: blinkcode_api::CallSecrets::default(),
        notes_steps: false,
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
    fn read(&self, _real: &Path, _file: &std::fs::File) -> Result<Vec<u8>, ToolError> {
        Err(ToolError::Failed("not here".into()))
    }

    fn apply(&self, _call_id: &str, _changes: Vec<FileChange>) -> Result<(), ToolError> {
        Err(ToolError::Failed("not here".into()))
    }
}

#[async_trait::async_trait]
impl SessionHost for Nothing {
    fn masker(&self) -> blinkcode_protocol::Masker {
        blinkcode_protocol::Masker::default()
    }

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

    fn is_listed(&self, _: &str) -> bool {
        false
    }

    fn background_started(&self, _id: &str, _title: &str) {}

    fn background_event(&self, _id: &str, _note: String, _ended: bool) {}
}
