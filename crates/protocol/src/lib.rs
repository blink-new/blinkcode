//! The contract between the agent engine, the model clients and every front end.
//!
//! Nothing here does I/O. A front end sends [`Command`]s and reads [`Event`]s; the engine
//! talks to models with [`message`] and [`model`] types. The session file and the
//! `stream-json` output are both made of the same [`Event`]s, so a recorded session can
//! always be replayed.

pub mod access;
pub mod command;
pub mod cut;
pub mod event;
mod forms;
pub mod goal;
pub mod host;
pub mod message;
pub mod model;
pub mod report;
pub mod schedule;
pub mod secret;
pub mod swarm;
pub mod unseen;
pub mod usage;

pub use access::{
    Access, AnsweredBy, Decision, Keep, PermissionMode, PlanAnswer, Reach, RuleScope, ScriptSum, SecretUse,
};
pub use command::{Command, OwnCommand};
pub use event::{
    ErrorKind, Event, EventBody, HookOutcome, OwnEnd, Question, QuestionOption, Todo, TodoStatus, TurnOutcome,
};
pub use goal::{Goal, GoalEnd, GoalMark};
pub use host::{HOST_VERSION, HostCommand, HostEvent, OpenFrom, OpenSession, Opened};
pub use message::{Message, Part, Role, ToolCall, ToolContent, ToolResult};
pub use model::{Effort, FinishReason, ModelEvent, ModelRequest, ToolSpec};
pub use report::{Receipt, RewindPlan, Takeover, TakeoverText};
pub use schedule::{Schedule, When};
pub use secret::{MaskStream, Masker, Secret};
pub use swarm::{Swarm, SwarmOrder, SwarmPlan, SwarmStep, SwarmTask};
pub use unseen::hides;
pub use usage::{Cost, PaidInCredits, Usage};
