//! The contract between the agent engine, the model clients and every front end.
//!
//! Nothing here does I/O. A front end sends [`Command`]s and reads [`Event`]s; the engine
//! talks to models with [`message`] and [`model`] types. The session file and the
//! `stream-json` output are both made of the same [`Event`]s, so a recorded session can
//! always be replayed.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

pub mod access;
pub mod command;
pub mod cut;
pub mod elsewhere;
pub mod event;
pub mod goal;
pub mod host;
pub mod mcp;
pub mod message;
pub mod model;
pub mod report;
pub mod schedule;
pub mod secret;
pub mod starting;
pub mod swarm;
pub mod tool_names;
pub mod unseen;
pub mod usage;

pub use access::{Access, AnsweredBy, Decision, PermissionMode, PlanAnswer, RuleScope, ScriptSum};
pub use command::{Command, OwnCommand};
pub use elsewhere::{
    OTHER_COMPUTERS, away, away_from, in_one_look, is_its_real_name, is_on_another_computer, link_away, look,
    may_look, open_to_look, within_reach,
};
pub use event::{
    ErrorKind, Event, EventBody, HookOutcome, OwnEnd, Question, QuestionOption, Todo, TodoStatus, TurnOutcome,
};
pub use goal::{Goal, GoalEnd, GoalMark};
pub use host::{HOST_VERSION, HostCommand, HostEvent, OpenFrom, OpenSession, Opened};
pub use mcp::{McpName, names_a_server};
pub use message::{Message, Part, Role, ToolCall, ToolContent, ToolResult};
pub use model::{Effort, FinishReason, ModelEvent, ModelRequest, ToolSpec};
pub use report::{Receipt, RewindPlan, Takeover, TakeoverText};
pub use schedule::{Schedule, When};
pub use secret::{MaskStream, Masker, Secret};
pub use swarm::{Swarm, SwarmOrder, SwarmPlan, SwarmStep, SwarmTask};
pub use tool_names::names_of_tool;
pub use unseen::hides;
pub use usage::{Cost, PaidInCredits, Usage};
