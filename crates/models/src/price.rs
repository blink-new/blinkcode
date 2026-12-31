//! What a call costs when the provider doesn't say.

use blinkcode_protocol::{Cost, Usage};
use serde::{Deserialize, Serialize};

/// Dollars for a million tokens.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Prices {
    #[serde(flatten)]
    pub base: Rates,
    /// Higher prices for long requests, smallest `min_input` first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<Tier>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    /// Absent, cached tokens cost what others do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
}

/// These rates hold for the whole call once its input reaches `min_input` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tier {
    pub min_input: u64,
    #[serde(flatten)]
    pub rates: Rates,
}

impl Prices {
    /// What holds for a request with so many tokens.
    pub fn for_input(&self, input: u64) -> Rates {
        let tiers = self.tiers.iter().filter(|tier| input >= tier.min_input);
        tiers.max_by_key(|tier| tier.min_input).map_or(self.base, |tier| tier.rates)
    }

    pub fn cost(&self, usage: &Usage) -> Cost {
        let rates = self.for_input(usage.input);
        // A server can claim more cached tokens than input. That must not make a call cheaper.
        let cache_read = usage.cache_read.min(usage.input);
        let cache_write = usage.cache_write.min(usage.input - cache_read);
        let fresh = usage.input - cache_read - cache_write;
        let millionths = fresh as f64 * rates.input
            + cache_read as f64 * rates.cache_read.unwrap_or(rates.input)
            + cache_write as f64 * rates.cache_write.unwrap_or(rates.input)
            + usage.output as f64 * rates.output;
        Cost::estimated(millionths / 1e6)
    }

    /// The least a request can cost before a word is answered, for checking a budget. It counts
    /// everything as cached, because only the provider knows what is.
    pub fn at_least(&self, input: u64) -> f64 {
        self.cost(&Usage { input, cache_read: input, ..Usage::default() }).usd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prices() -> Prices {
        let base = Rates { input: 2.0, output: 10.0, cache_read: Some(0.1), cache_write: Some(2.5) };
        let long = Rates { input: 4.0, output: 15.0, cache_read: Some(0.2), cache_write: None };
        Prices { base, tiers: vec![Tier { min_input: 272_001, rates: long }] }
    }

    #[test]
    fn each_kind_of_token_has_its_own_price() {
        let usage =
            Usage { input: 100_000, cache_read: 80_000, cache_write: 10_000, output: 1_000, reasoning: 900 };
        let cost = prices().cost(&usage);
        assert!((cost.usd - (0.02 + 0.008 + 0.025 + 0.01)).abs() < 1e-12, "{}", cost.usd);
        assert!(!cost.reported);
    }

    #[test]
    fn a_long_request_costs_the_higher_price() {
        let at = |input| prices().cost(&Usage { input, ..Usage::default() }).usd;
        assert!((at(272_000) - 0.544).abs() < 1e-9);
        assert!((at(272_001) - 1.088_004).abs() < 1e-9);
    }

    #[test]
    fn impossible_counts_do_not_make_a_negative_price() {
        let usage = Usage { input: 10, cache_read: 1_000, cache_write: 1_000, ..Usage::default() };
        assert!((prices().cost(&usage).usd - 1e-6).abs() < 1e-12);
    }

    #[test]
    fn a_missing_cache_price_is_the_full_price() {
        let plain = Prices { base: Rates { input: 1.0, output: 1.0, ..Rates::default() }, tiers: vec![] };
        let usage = Usage { input: 1_000_000, cache_read: 500_000, ..Usage::default() };
        assert!((plain.cost(&usage).usd - 1.0).abs() < 1e-12);
    }
}
