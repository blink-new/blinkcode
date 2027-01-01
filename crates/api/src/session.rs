use std::path::Path;

use blinkcode_protocol::{Access, Masker, PermissionMode, Question, Todo, ToolSpec};

use crate::{ToolError, ToolOutput};

/// What a tool may ask of the session it runs in. The engine implements it, once per agent.
#[async_trait::async_trait]
pub trait SessionHost: Send + Sync {
    /// Put questions to the person and wait for one answer each. Fails at once when nobody is
    /// there to answer, as in a script.
    async fn ask(&self, questions: Vec<Question>) -> Result<Vec<String>, ToolError>;

    fn set_todos(&self, todos: Vec<Todo>);

    /// Show a plan for approval. The text says what was decided and is meant for the model.
    async fn propose_plan(&self, plan: String) -> Result<ToolOutput, ToolError>;

    /// Run a subagent. Returns its report, or at once with its id when it goes on by itself.
    async fn run_agent(&self, request: AgentRequest) -> Result<ToolOutput, ToolError>;

    /// The instructions of a skill, with `args` filled in.
    async fn load_skill(&self, name: &str, args: &str) -> Result<ToolOutput, ToolError>;

    /// Servers that are still starting get the time they may take, so that what they bring can be
    /// found. Returns at once when none is, and with true when one still isn't there.
    async fn wait_for_tools(&self) -> bool {
        false
    }

    /// Find tools that are not in the request yet, and add them from the next call on.
    fn find_tools(&self, query: &str) -> Vec<ToolSpec>;

    /// Whether the tool of this name stands in the list that every request has.
    fn is_listed(&self, name: &str) -> bool;

    /// Returns when the person wants nobody to wait for this call any longer. What it started goes
    /// on in the background, and the call returns.
    async fn sent_to_background(&self, _call_id: &str) {
        std::future::pending().await
    }

    /// The shell of this agent is in another folder now, and its next command begins there.
    fn folder_changed(&self, _folder: &Path) {}

    /// A command goes on after its call returned. The session shows it, and a script waits for
    /// it before it ends.
    fn background_started(&self, id: &str, title: &str);

    /// The same for a command nobody wanted in the background: its time was up, or it left
    /// something behind that runs. A script doesn't wait for it once the model has stopped.
    fn background_left(&self, id: &str, title: &str) {
        self.background_started(id, title);
    }

    /// Whether a command that took too long is still there after the last answer.
    fn outlives_the_answer(&self) -> bool {
        true
    }

    /// Wake the model with `note`: the command ended, a line matched, or its time is up. An
    /// empty note wakes nobody, because the model already knows.
    fn background_event(&self, id: &str, note: String, ended: bool);

    /// Variables that commands have in the sandbox and never outside it.
    fn lost_outside(&self) -> Vec<String> {
        Vec::new()
    }

    /// A variable that a hook of the person has set for commands.
    fn exported(&self, _name: &str) -> Option<String> {
        None
    }

    /// Whether the person themselves gave the command, and no agent. It runs as in their own terminal.
    fn is_of_the_person(&self) -> bool {
        false
    }

    /// Ask the person for a key or a password. The text for the model says whether it is there,
    /// and never what it is.
    async fn request_secret(&self, _wish: SecretWish) -> Result<ToolOutput, ToolError> {
        Err(ToolError::Failed("This session can't take a secret.".into()))
    }

    /// Hides the secrets of this session, also those that are still to come. Whoever stands between a tool and the
    /// session passes it on: what a tool saves is searched with it.
    fn masker(&self) -> Masker;

    /// The mode that holds now. It can change while the session runs.
    fn permission_mode(&self) -> PermissionMode {
        PermissionMode::Default
    }
}

/// A key or a password an agent needs. All texts are its own words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretWish {
    /// Of the variable.
    pub name: String,
    pub label: String,
    pub why: String,
    pub page: Option<String>,
    /// The command it is for: an [`Access::Execute`].
    pub command: Option<Access>,
    /// The one there is did not work.
    pub replace: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentRequest {
    pub description: String,
    pub prompt: String,
    /// The name of an agent definition. The general one when absent.
    pub agent: Option<String>,
    pub model: Option<String>,
    pub background: bool,
    pub isolation: Isolation,
    /// Go on with an earlier agent, with everything it knows.
    pub resume: Option<String>,
    /// The call that asks for it.
    pub call_id: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Isolation {
    /// The same files as its parent.
    #[default]
    Shared,
    /// A Git worktree of its own.
    Worktree,
}
