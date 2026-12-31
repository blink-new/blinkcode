//! One request to a model and the stream that answers it.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Cost, Message, Usage};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments object.
    pub input_schema: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelRequest {
    pub model: String,
    /// One random value for each conversation, the same in every call of it, also after a
    /// resume. A subagent has its own. It keeps a conversation with one provider, which is
    /// what keeps its prompt cache warm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ///
    /// `session/a1` is a conversation of its own that shares its start with those of `session`:
    /// the provider only hears what stands before the slash.
    pub conversation: Option<String>,
    /// Kept apart from `messages` so it stays byte-for-byte the same between turns, which
    /// is what makes a provider's prompt cache hit.
    pub system: String,
    /// Shared, not copied: a long conversation is megabytes, and it is sent on every call.
    pub messages: Vec<Arc<Message>>,
    pub tools: Vec<ToolSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    /// The answer must match this JSON Schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    /// Somebody has set a limit in dollars, so nobody answers whose price isn't known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_price: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModelEvent {
    /// Comes once, before anything else. `model` is the one that really answers, which can
    /// differ from the one asked for. `id` finds the call again at the provider, so that the
    /// price of an interrupted answer can be looked up.
    Start {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    TextDelta {
        text: String,
    },
    ReasoningDelta {
        text: String,
    },
    /// Ends a block of reasoning: what must be sent back with the text since the last block.
    /// It can come without text. Reasoning that never got one was cut off.
    ReasoningOpaque {
        value: Value,
    },
    ToolCallStart {
        index: usize,
        id: String,
        name: String,
    },
    ToolCallDelta {
        index: usize,
        arguments: String,
    },
    /// The call is complete. A call without this event was cut off and must not run.
    ToolCallEnd {
        index: usize,
    },
    Usage {
        usage: Usage,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost: Option<Cost>,
    },
    /// Something the provider wants the person to know, such as what paid for the call.
    Notice {
        text: String,
    },
    Finish {
        reason: FinishReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Stop,
    ToolCalls,
    Length,
    ContentFilter,
    /// The stream ended without a reason. Treated as an interrupted answer, never as done.
    Unknown,
}
