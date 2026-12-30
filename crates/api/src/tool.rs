use std::{path::PathBuf, sync::Arc};

use blinkcode_protocol::{Access, ToolContent, ToolSpec};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::{CommandRunner, Confinement, FileJournal};

/// Something the model can do.
///
/// The engine calls `access` first, asks the permission engine about the answer, and only
/// then calls `run`. Arguments were already checked against `spec().input_schema`.
#[async_trait::async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> &ToolSpec;

    /// Everything this call will touch. Whatever is missing here is refused in `run`.
    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError>;

    /// One line for the screen, such as `src/main.rs` or `cargo test`.
    fn title(&self, input: &Value) -> String;

    /// Whether this call may run beside others. Only for calls that change nothing.
    fn runs_in_parallel(&self, _input: &Value) -> bool {
        false
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError>;
}

#[derive(Clone)]
pub struct ToolContext {
    pub call_id: String,
    pub agent_id: Option<String>,
    pub cwd: PathBuf,
    /// Set when the person interrupts. A tool stops, cleans up and says what it had done.
    pub cancel: CancellationToken,
    /// Live output for the screen.
    pub live: UnboundedSender<String>,
    pub commands: Arc<dyn CommandRunner>,
    /// What the permission engine allowed this call to touch.
    pub confinement: Confinement,
    pub files: Arc<dyn FileJournal>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolOutput {
    /// What the model reads.
    pub content: Vec<ToolContent>,
    /// What only the screen shows, such as a diff.
    pub display: Option<Value>,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self { content: vec![ToolContent::Text { text: text.into() }], display: None }
    }
}

/// Goes to the model as a failed result, so it should say how to do it right.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ToolError {
    #[error("{0}")]
    Failed(String),
    #[error("interrupted: {0}")]
    Interrupted(String),
}
