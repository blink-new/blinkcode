use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_protocol::{Access, McpName, Secret, ToolContent, ToolSpec};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::{CommandRunner, Confinement, FileJournal, SessionHost};

/// Something the model can do.
///
/// The engine calls `prepare`, then `access`, asks the permission engine about the answer, and
/// only then calls `run`. All of them see the same arguments, which are also what the person
/// was shown.
#[async_trait::async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> &ToolSpec;

    /// For a tool of somebody else's server: what people call it. The model's name for it is in `spec`.
    fn of_server(&self) -> Option<&McpName> {
        None
    }

    /// Check the arguments and repair what has only one possible meaning, such as a number
    /// written as text or a known other name. An error should name every argument.
    fn prepare(&self, input: Value) -> Result<Value, ToolError> {
        Ok(input)
    }

    /// Everything this call will touch. Whatever is missing here is refused in `run`.
    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError>;

    /// One line for the screen, such as `src/main.rs` or `cargo test`.
    fn title(&self, input: &Value) -> String;

    /// The same tool without the right to make, move or delete a file, for an agent that has `Edit` and
    /// not `Write`. `None` when it does nothing of that kind.
    fn only_for_edits(&self) -> Option<Arc<dyn Tool>> {
        None
    }

    /// The secrets of the person this call wants for a command. The engine asks the person, and
    /// `run` finds them in its [`ToolContext`]. One that is not named here isn't there.
    fn secrets(&self, _input: &Value) -> Option<SecretWant> {
        None
    }

    /// Whether this call may run beside others. Only for calls that change nothing.
    fn runs_in_parallel(&self, _input: &Value) -> bool {
        false
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError>;

    /// How long `run` can take to come to its end after `cancel`, at worst. Whoever called it waits
    /// so long and no longer, and what it had to say then is lost.
    fn time_to_stop(&self) -> Duration {
        Duration::from_secs(2)
    }
}

/// Which secrets a command gets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretWant {
    pub names: Vec<String>,
    /// The command runs and has them already, and this call types something into it.
    pub has_them: bool,
}

#[derive(Clone)]
pub struct ToolContext {
    pub call_id: String,
    pub agent_id: Option<String>,
    /// The project folder, or the agent's worktree. It never changes during a session.
    pub cwd: PathBuf,
    /// Set when the person interrupts. A tool stops, cleans up and says what it had done.
    pub cancel: CancellationToken,
    /// Live output for the screen.
    pub live: UnboundedSender<String>,
    pub commands: Arc<dyn CommandRunner>,
    /// What the permission engine allowed this call to touch.
    pub confinement: Confinement,
    pub files: Arc<dyn FileJournal>,
    pub session: Arc<dyn SessionHost>,
    /// The exit code of the line hides that of a check in it, so [`ToolOutput::steps`] is asked for.
    pub notes_steps: bool,
    /// Those the person allowed this call, and no other call ever sees.
    pub secrets: CallSecrets,
}

/// The secrets of one call. They travel with it, so nothing has to find out whose they are.
#[derive(Clone, Default)]
pub struct CallSecrets(Arc<Mutex<Option<ByName>>>);

type ByName = Vec<(String, Secret)>;

impl CallSecrets {
    pub fn new(secrets: Vec<(String, Secret)>) -> Self {
        Self(Arc::new(Mutex::new(Some(secrets))))
    }

    /// Gives what is there of these names, once. The rest is gone with it.
    pub fn take(&self, names: &[String]) -> Vec<(String, Secret)> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner).take().unwrap_or_default();
        all.into_iter().filter(|(name, _)| names.contains(name)).collect()
    }

    /// Whether somebody has taken them.
    pub fn were_taken(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolOutput {
    /// What the model reads.
    pub content: Vec<ToolContent>,
    /// What only the screen shows, such as a diff.
    pub display: Option<Value>,
    /// What only the model reads, behind the rest. The person finds it where they look at what the model was told.
    pub told: Option<String>,
    /// Tells the model that the call did not do what it was for. Not every exit code other than 0
    /// means that: `grep` says 1 for "nothing found".
    pub is_error: bool,
    /// How the command ended that this call ran to its end. Set only by a tool that ran one:
    /// the receipt of a turn is made from it, and never from what the model says.
    pub exit_code: Option<i32>,
    /// Hosts the command was refused before it failed. After a yes to them it can run again, from the
    /// beginning. Empty when that makes no sense, for example for one in the background.
    pub refused_hosts: Vec<String>,
    /// What the shell noted before each command of the line, and twice at its end: `$?`, and then how each part of
    /// the last pipe ended. Empty when nobody asked for it, or the shell can't tell.
    pub steps: Vec<Vec<i32>>,
    /// The command goes on after this call, or something that it started.
    pub goes_on: Option<GoesOn>,
}

/// A command in the background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoesOn {
    /// As in [`SessionHost::background_event`](crate::SessionHost::background_event).
    pub id: String,
    /// The model wanted it there from the start. Otherwise it took too long, or the person sent it there.
    pub began_there: bool,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self { content: vec![ToolContent::Text { text: text.into() }], ..Self::default() }
    }

    fn words(&self) -> String {
        let texts = self.content.iter().filter_map(|content| match content {
            ToolContent::Text { text } => Some(text.as_str()),
            ToolContent::Image { .. } => None,
        });
        texts.collect::<Vec<_>>().join("\n")
    }
}

/// Goes to the model as a failed result, so it should say how to do it right.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ToolError {
    #[error("{0}")]
    Failed(String),
    #[error("interrupted: {0}")]
    Interrupted(String),
    /// The same, with what the call had done until then and what the screen shows of it.
    #[error("interrupted: {}", .0.words())]
    Stopped(Box<ToolOutput>),
}
