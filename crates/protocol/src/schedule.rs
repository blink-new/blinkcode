//! Prompts that come by themselves: again and again, or at a time.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    /// Such as `s1`.
    pub id: String,
    pub prompt: String,
    pub when: When,
    /// Milliseconds since 1970. Absent while a round of a loop runs that sets its own pace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    /// How often it has come so far, and what that cost.
    pub rounds: u32,
    pub spent_usd: f64,
    /// All rounds together cost no more than this. It ends when that is reached.
    pub budget_usd: f64,
    /// The person wrote it. Else it is ours, and named only when it is reached.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_budget: bool,
    /// It ends then in any case, in milliseconds since 1970. Absent for one that comes once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum When {
    /// A loop. It ends with an interrupt, a failure, or the session.
    Every {
        seconds: u64,
    },
    /// A loop whose agent says after each round when the next one comes.
    OwnPace,
    Once,
    /// Every day at this time of this zone, such as `Europe/Berlin`.
    Daily {
        hour: i8,
        minute: i8,
        zone: String,
    },
}

impl When {
    pub fn is_loop(&self) -> bool {
        matches!(self, Self::Every { .. } | Self::OwnPace)
    }
}
