//! What a front end can ask of a running session.

use serde::{Deserialize, Serialize};

use crate::{Decision, Part, PermissionMode, PlanAnswer, SwarmOrder, model::Effort};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Start a turn, or steer the running one: it is read before the next model call.
    Prompt {
        parts: Vec<Part>,
    },
    /// Stop the running turn. What was done stays done and is recorded.
    Interrupt,
    /// What stands behind `/loop`: a prompt that comes again and again, with how often in front
    /// (`5m check the build`) or without, or `stop`. `for 2h` and `max $3` before the prompt
    /// change when it ends.
    Loop {
        words: String,
    },
    /// What stands behind `/goal`: the goal, with `for 2h` and `max $3` before it when the usual
    /// limits don't fit, or `stop`, `go on`, or nothing to hear how far it is.
    Goal {
        words: String,
    },
    /// What stands behind `/schedule`: when and what (`17:30 write the summary`, `in 2h …`,
    /// `daily 9:00 …`), `stop s1`, or nothing for the list.
    Schedule {
        words: String,
    },
    /// A question beside the work. It is answered from what the conversation holds, with
    /// `EventBody::Beside`, and is not part of it afterwards.
    Beside {
        question: String,
    },
    /// Say what the session cost so far, and for what, with `EventBody::Usage`.
    Usage,
    /// Say what fills the context window, with `EventBody::Context`. Asks no model.
    Context,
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
    /// The answer to `PlanProposed`.
    AnswerPlan {
        request_id: String,
        answer: PlanAnswer,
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
        /// Files of the plan's `conflicts` to put back all the same. Their present content
        /// is saved first.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        overwrite: Vec<String>,
    },
    /// Ask for all prompts one can go back to. `PromptsListed` answers.
    ListPrompts,
    /// Ask what a rewind would do. `RewindPlanned` answers. Without an event it means the
    /// last prompt.
    PlanRewind {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_event: Option<u64>,
    },
    /// Go on with the session offered in `TakeoverFound`. Only now may anything of it leave
    /// this machine.
    TakeOver {
        id: String,
    },
    /// Show what `TakeOver` would send. `TakeoverShown` answers; nothing leaves this machine.
    ShowTakeover {
        id: String,
    },
    /// Start fresh, and don't offer this session again.
    DeclineTakeover {
        id: String,
    },
    /// Message, or stop, one agent of a swarm or a subagent.
    AgentMessage {
        agent_id: String,
        text: String,
    },
    AgentStop {
        agent_id: String,
    },
    /// Plan, start, steer or end a swarm.
    Swarm(SwarmOrder),
    Shutdown,
}
