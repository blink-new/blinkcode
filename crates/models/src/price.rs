//! What a call costs: as the provider says it, and when it doesn't.

use blinkcode_protocol::{Cost, Usage};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json::Read;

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

/// What an answer says it cost, in any form and for a decision. The place is its `usage`, and where that names
/// no price, what the Vercel AI Gateway writes into `provider_metadata`. `None` when nobody says it in a way
/// that can be read: a limit in dollars hangs on it, so zero is never a guess.
pub(crate) fn named(usage: Option<&Value>, metadata: Option<&Value>) -> Option<Cost> {
    let usage = usage.filter(|usage| usage.at("cost").is_some());
    // Both numbers are of one place. Another one may speak of another bill.
    let (cost, market) = match (usage, metadata.and_then(|all| all.at("gateway"))) {
        (Some(usage), _) => {
            let market = usage.at("market_cost").or_else(|| usage.at("cost_details.upstream_inference_cost"));
            (usage.at("cost"), market)
        }
        (None, Some(gateway)) => (gateway.at("cost"), gateway.at("marketCost")),
        (None, None) => return None,
    };
    let market = dollars(market).filter(|market| *market > 0.0);
    // Without any bill the price of the market is still more than a list knows. One that can't be read is odd.
    let Some(cost) = cost else { return market.map(Cost::estimated) };
    let cost = dollars(Some(cost))?;
    let has_own_key = usage.and_then(|usage| usage.at("is_byok")) == Some(&Value::Bool(true));
    if cost > 0.0 && !has_own_key {
        return Some(Cost::reported(cost));
    }
    // With a key of their own behind the gateway the person pays that provider, and the gateway knows only what
    // others pay there.
    match market {
        Some(market) => Some(Cost::estimated(cost + market)),
        None => (!has_own_key).then(|| Cost::reported(cost)),
    }
}

/// A number, or a text with one.
fn dollars(value: Option<&Value>) -> Option<f64> {
    let value = value?;
    let usd = value.as_f64().or_else(|| value.as_str()?.trim().parse().ok())?;
    (usd.is_finite() && usd >= 0.0).then_some(usd)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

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

    #[test]
    fn what_an_answer_says_it_cost() {
        let of = |usage: Value, gateway: Value| named(Some(&usage), Some(&json!({"gateway": gateway})));
        let nothing = || json!({});
        // The gateway's own bill, as a number or as a text.
        assert_eq!(of(json!({"cost": 0.02, "market_cost": 0.01}), nothing()), Some(Cost::reported(0.02)));
        let both = json!({"cost": "0.0021", "marketCost": "0.002"});
        assert_eq!(of(nothing(), both.clone()), Some(Cost::reported(0.0021)));
        assert_eq!(of(json!({"cost": null}), both.clone()), Some(Cost::reported(0.0021)));
        // `usage` goes first, also when it says zero: Blink may know better than whoever stands behind it.
        assert_eq!(of(json!({"cost": 0}), both), Some(Cost::reported(0.0)));
        // A key of one's own: zero, or only the gateway's fee, is not what the person pays.
        let own = |cost: f64, market: Value| json!({"cost": cost, "is_byok": true, "market_cost": market});
        assert_eq!(of(nothing(), json!({"cost": "0", "marketCost": "0.5"})), Some(Cost::estimated(0.5)));
        assert_eq!(of(own(0.0, json!(0.5)), nothing()), Some(Cost::estimated(0.5)));
        assert_eq!(of(own(0.25, json!(0.5)), nothing()), Some(Cost::estimated(0.75)));
        let elsewhere =
            json!({"cost": 0.25, "is_byok": true, "cost_details": {"upstream_inference_cost": 0.5}});
        assert_eq!(of(elsewhere, nothing()), Some(Cost::estimated(0.75)));
        for unknown in [json!(null), json!(0), json!("?")] {
            assert_eq!(of(own(0.0, unknown.clone()), nothing()), None, "{unknown}");
        }
        // What can't be read is no price, and never zero.
        for odd in
            [json!("removed"), json!(""), json!("NaN"), json!("inf"), json!("-1"), json!(-1), json!([])]
        {
            assert_eq!(of(nothing(), json!({"cost": odd, "marketCost": "0.5"})), None, "{odd}");
            assert_eq!(of(json!({"cost": odd}), nothing()), None, "{odd}");
        }
        assert_eq!(of(nothing(), json!({"marketCost": "0.5"})), Some(Cost::estimated(0.5)));
        assert_eq!(of(nothing(), json!({"marketCost": "0"})), None);
        assert_eq!(named(None, None), None);
    }
}
