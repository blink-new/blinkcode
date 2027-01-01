//! Giving a session to another process in the middle of its work.
//!
//! The conversation, the undo journal, the plan and what comes by itself stand in the session file.
//! What only this process knows goes along here: whether a turn was at work, what was typed and not
//! read yet, what has been proved so far, and what was spent. The other process then goes on with the
//! next step as if nothing had happened.

use blinkcode_protocol::{Effort, Part, PermissionMode};
use serde::{Deserialize, Serialize};

use crate::{
    Spent,
    receipt::{Mark, State},
    schedule::Handed,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HandedOver {
    /// A turn was at work. It goes on with its next step.
    pub is_at_work: bool,
    /// It worked on the goal of the session, which goes on with its next round.
    pub has_goal: bool,
    /// Words of the person that the model hasn't read.
    pub prompts: Vec<Vec<Part>>,
    pub mode: PermissionMode,
    pub model: String,
    pub effort: Option<Effort>,
    /// Prompts that come by themselves, loops too.
    pub(crate) schedules: Handed,
    pub spent: Spent,
    pub(crate) evidence: State,
    /// Where the turn began that goes on, for its receipt.
    pub(crate) began: Option<Mark>,
}

impl HandedOver {
    /// Whether the other process has something to do.
    pub fn has_work(&self) -> bool {
        self.is_at_work || self.has_goal || !self.prompts.is_empty() || !self.schedules.is_empty()
    }
}
