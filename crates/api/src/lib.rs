//! What the engine is assembled from.
//!
//! The engine knows only these traits. Each implementation lives in its own crate, so a
//! model client, a tool or a sandbox can be built, tested and replaced on its own.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod command;
mod files;
mod homes;
mod model;
mod session;
mod shell;
mod start;
mod tool;

pub use command::{
    CommandError, CommandOutput, CommandRequest, CommandRunner, Confinement, LetGo, RunningCommand, Stream,
};
pub use files::{FileChange, FileJournal};
pub use homes::holds_a_home;
pub use model::{ModelClient, ModelError, ModelStream, Price, Purse, WaitsFor};
pub use session::{AgentRequest, Isolation, SessionHost};
pub use shell::{NO_BASH, ScriptShell, git_bash, only_from_path, shell_line, whole};
pub use start::{Start, keeps_to_itself, output, output_of, output_within};
pub use tool::{GoesOn, Tool, ToolContext, ToolError, ToolOutput};
