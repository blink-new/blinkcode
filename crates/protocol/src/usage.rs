//! Tokens and money.

use std::ops::{Add, AddAssign};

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
    /// The credits of a plan that paid for it. Then `usd` is what they are worth, and nobody paid dollars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paid: Option<PaidInCredits>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PaidInCredits {
    pub credits: f64,
    /// False when the AI balance paid the rest.
    pub whole: bool,
}

impl Cost {
    /// As whoever is paid has said it.
    pub fn reported(usd: f64) -> Self {
        Self { usd, reported: true, paid: None }
    }

    /// Worked out from a price list.
    pub fn estimated(usd: f64) -> Self {
        Self { usd, reported: false, paid: None }
    }
}

/// Of several calls together.
impl Add for Cost {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        let of = |cost: &Self| cost.paid.unwrap_or(PaidInCredits { credits: 0.0, whole: cost.usd == 0.0 });
        let (one, two) = (of(&self), of(&other));
        let paid = PaidInCredits { credits: one.credits + two.credits, whole: one.whole && two.whole };
        Self {
            usd: self.usd + other.usd,
            reported: self.reported && other.reported,
            paid: Some(paid).filter(|paid| paid.credits > 0.0),
        }
    }
}
