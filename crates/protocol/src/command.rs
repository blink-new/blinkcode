//! What a front end can ask of a running session.

use serde::{Deserialize, Serialize};

use crate::{Decision, Part, PermissionMode, model::Effort};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Start a turn, or steer the running one: it is read before the next model call.
    Prompt {
        parts: Vec<Part>,
    },
    /// Stop the running turn. What was done stays done and is recorded.
    Interrupt,
    /// Don't wait any longer to send a failed call again.
    RetryNow,
    Permission {
        request_id: String,
        decision: Decision,
    },
    Answer {
        request_id: String,
        answers: Vec<String>,
    },
    SetModel {
        model: String,
    },
    SetEffort {
        effort: Effort,
    },
    SetPermissionMode {
        mode: PermissionMode,
    },
    Compact {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<String>,
    },
    /// Go back to just before an earlier prompt, or, to redo, before the `Rewound` event.
    Rewind {
        to_event: u64,
        files: bool,
        conversation: bool,
    },
    /// Message, or stop, one agent of a swarm or a subagent.
    AgentMessage {
        agent_id: String,
        text: String,
    },
    AgentStop {
        agent_id: String,
    },
    Shutdown,
}
