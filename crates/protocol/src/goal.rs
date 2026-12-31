//! A goal: work that goes on round after round until it is reached.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    /// In the person's words.
    pub text: String,
    pub rounds: u32,
    pub spent_usd: f64,
    /// All rounds together cost no more than this.
    pub budget_usd: f64,
    /// The person wrote it. Else it is ours, and named only when it is reached.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_budget: bool,
    /// It pauses then in any case, in milliseconds since 1970.
    pub until: u64,
}

impl Goal {
    /// As somebody types it, with the limit in money when they had set one.
    pub fn as_command(&self) -> String {
        let limit = if self.own_budget { format!("max ${} ", self.budget_usd) } else { String::new() };
        format!("/goal {limit}{}", self.text)
    }
}

/// Why the work on a goal doesn't go on by itself. All but the first two can go on when the
/// person says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalEnd {
    Reached,
    Impossible,
    /// The person stopped it, or closed the program.
    Stopped,
    /// Its budget or its time is used up.
    Limit,
    /// Rounds went by and nothing came of them.
    Stuck,
    /// A round failed, such as when the provider was down.
    Failed,
}
