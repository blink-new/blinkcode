//! What a swarm will probably cost, said before it starts.
//!
//! **Nobody has measured these numbers yet.** They are the least and the most that seemed likely
//! for tasks of one to five files, and are replaced by our own runs once there are any.

use blinkcode_protocol::SwarmPlan;

use crate::Price;

/// Model calls of one agent, the tokens each call reads, and the share of those from the cache.
struct Effort {
    calls: f64,
    context: f64,
    cached: f64,
}

/// What an agent writes in one call.
const WRITTEN: f64 = 600.0;

impl Effort {
    fn usd(&self, price: Price) -> f64 {
        let read = self.context * (self.cached * price.cached_input + (1.0 - self.cached) * price.input);
        self.calls * (read + WRITTEN * price.output) / 1e6
    }
}

/// From least to most, whatever the limit is: a limit below it is worth knowing about. `None`
/// when a price isn't known.
pub fn likely(plan: &SwarmPlan, price: impl Fn(&str) -> Option<Price>) -> Option<(f64, f64)> {
    let (lead, worker) = (price(&plan.lead)?, price(&plan.worker)?);
    let tasks = plan.tasks.len() as f64;
    let least = Effort { calls: 8.0, context: 12_000.0, cached: 0.9 };
    let most = Effort { calls: 40.0, context: 40_000.0, cached: 0.8 };
    let low = tasks * least.usd(worker) + least.usd(lead);
    // Every fourth task goes through all its tries.
    let high = tasks * (1.5 * most.usd(worker) + 0.25 * most.usd(lead)) + 2.0 * most.usd(lead);
    Some((low, high))
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_protocol::SwarmTask;

    #[test]
    fn a_guess_grows_with_the_tasks_and_needs_both_prices() {
        let plan = SwarmPlan {
            tasks: vec![SwarmTask::default(); 6],
            lead: "large".into(),
            worker: "small".into(),
            budget_usd: 3.0,
            ..SwarmPlan::default()
        };
        let price = |model: &str| match model {
            "large" => Some(Price { input: 1.0, cached_input: 0.1, output: 4.0 }),
            "small" => Some(Price { input: 0.1, cached_input: 0.01, output: 0.4 }),
            _ => None,
        };
        let (low, high) = likely(&plan, price).unwrap();
        assert!(0.0 < low && low < high, "{low} to {high}");
        let more = SwarmPlan { tasks: vec![SwarmTask::default(); 12], ..plan.clone() };
        assert!(likely(&more, price).unwrap().0 > low);
        assert_eq!(likely(&SwarmPlan { worker: "new".into(), ..plan }, price), None);
    }
}
