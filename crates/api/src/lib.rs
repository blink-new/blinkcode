//! What the engine is assembled from.
//!
//! The engine knows only these traits. Each implementation lives in its own crate, so a
//! model client, a tool or a sandbox can be built, tested and replaced on its own.

mod command;
mod files;
mod homes;
mod model;
mod network;
mod session;
mod shell;
mod tool;

pub use network::{NetworkPolicy, OnlyHosts};
pub use session::SecretWish;
pub use tool::{CallSecrets, SecretWant};

pub use command::{
    CommandError, CommandOutput, CommandRequest, CommandRunner, Confinement, LetGo, RunningCommand, Stream,
    Unreached,
};
pub use files::{FileChange, FileJournal};
pub use homes::holds_a_home;
pub use model::{ModelClient, ModelError, ModelStream, Price, Purse, WaitsFor};
pub use session::{AgentRequest, Isolation, SessionHost};
pub use shell::{only_from_path, shell_line};
pub use tool::{GoesOn, Tool, ToolContext, ToolError, ToolOutput};
