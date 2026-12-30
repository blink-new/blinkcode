//! Tokens and money.

use std::ops::AddAssign;

use serde::{Deserialize, Serialize};

/// Tokens of one call or a sum of calls. `input` includes the cached part.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// Includes `reasoning`.
    pub output: u64,
    pub reasoning: u64,
}

impl Usage {
    /// What the next request will at least hold, and so how full the context is.
    pub fn context(&self) -> u64 {
        self.input + self.output
    }

    pub fn cache_hit_rate(&self) -> Option<f64> {
        (self.input > 0).then_some(self.cache_read as f64 / self.input as f64)
    }
}

impl AddAssign for Usage {
    fn add_assign(&mut self, other: Self) {
        self.input += other.input;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        self.output += other.output;
        self.reasoning += other.reasoning;
    }
}

/// Dollars. `reported` is false when we worked it out from a price list.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub usd: f64,
    pub reported: bool,
}
