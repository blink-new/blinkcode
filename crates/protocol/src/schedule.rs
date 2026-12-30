//! Prompts that come by themselves: again and again, or at a time.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    /// Such as `s1`.
    pub id: String,
    pub prompt: String,
    pub when: When,
    /// Milliseconds since 1970. Absent while a round of a loop runs that sets its own pace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    /// How often it has come so far.
    pub rounds: u32,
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
