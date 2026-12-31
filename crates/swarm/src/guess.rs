//! What a plan will take, and what one agent alone would take for the same job, said before
//! anything starts, so that a person can choose.
//!
//! **Rough numbers.** They are fitted to three jobs that a small fast model did both ways. Both ways are
//! worked out with the same ones, so their relation is worth more than either of them.

use blinkcode_protocol::{SwarmEstimate, SwarmPlan, SwarmTask};

use crate::Price;

/// What an agent needs for one line it writes or changes, with the thinking, reading and testing
/// around it.
const SECONDS_A_LINE: f64 = 0.13;
const TOKENS_A_LINE: f64 = 25.0;
/// Before an agent writes its first line, and after its last: finding its way, or being shown it.
const SECONDS_ALONE: f64 = 10.0;
const SECONDS_A_PART: f64 = 8.0;
/// The lead reads the project and plans. A fresh agent looks at the whole.
const SECONDS_TO_PLAN: f64 = 20.0;
const SECONDS_TO_LOOK: f64 = 30.0;
/// For a part whose size the plan doesn't say.
const LINES: f64 = 100.0;
/// Instructions and tools, which every call of an agent begins with.
const START: f64 = 8_000.0;
/// A plan that goes wrong costs a multiple: parts that are tried again, and a repair.
const WORST: f64 = 3.0;

/// The model calls of one agent.
struct Work {
    calls: f64,
    /// What a call reads, on average.
    context: f64,
    written: f64,
}

impl Work {
    fn usd(&self, price: Price) -> f64 {
        // What one call read and wrote comes from the cache in the next one.
        let fresh = (START + self.context).min(self.calls * self.context) * price.input;
        (fresh + self.calls * self.context * price.cached_input + self.written * price.output) / 1e6
    }

    /// One agent that writes so many lines. The more it has done, the more every call reads.
    fn alone(lines: f64) -> Self {
        Self {
            calls: 6.0 + lines / 150.0,
            context: START + 20.0 * lines,
            written: 1_000.0 + TOKENS_A_LINE * lines,
        }
    }

    fn part(lines: f64) -> Self {
        Self { calls: 3.0, context: START + 2_000.0 + 20.0 * lines, written: 300.0 + TOKENS_A_LINE * lines }
    }
}

fn lines(task: &SwarmTask) -> f64 {
    task.lines.map_or(LINES, |lines| f64::from(lines.max(1)))
}

/// Puts the guesses into a plan. They stay away when a price isn't known.
pub fn guess(plan: &mut SwarmPlan, price: impl Fn(&str) -> Option<Price>) {
    let prices = price(&plan.lead).zip(price(&plan.worker));
    plan.estimate = prices.map(|(lead, worker)| estimate(plan, lead, worker));
    plan.likely_usd = plan.estimate.map(|both| (both.swarm_usd, both.swarm_usd * WORST));
}

fn estimate(plan: &SwarmPlan, lead: Price, worker: Price) -> SwarmEstimate {
    let count = plan.tasks.len() as f64;
    let all: f64 = plan.tasks.iter().map(lines).sum();
    let planning =
        Work { calls: 5.0, context: START + 10.0 * all.min(2_000.0), written: 500.0 + 250.0 * count };
    let looking = Work { calls: 8.0, context: START + 12.0 * all, written: 5_000.0 };
    let looks = if plan.without_review { 0.0 } else { 1.0 };
    let parts: f64 = plan.tasks.iter().map(|task| Work::part(lines(task)).usd(worker)).sum();
    SwarmEstimate {
        swarm_seconds: SECONDS_TO_PLAN + side_by_side(plan) + looks * SECONDS_TO_LOOK,
        alone_seconds: SECONDS_ALONE + SECONDS_A_LINE * all,
        swarm_usd: planning.usd(lead) + parts + looks * looking.usd(lead),
        // One agent works on the model the person uses, which is the lead's.
        alone_usd: Work::alone(all).usd(lead),
    }
}

/// How long the parts take together: each begins once those before it are done and a place is free.
fn side_by_side(plan: &SwarmPlan) -> f64 {
    let mut free = vec![0.0_f64; plan.writers.max(1) as usize];
    let mut done: Vec<Option<f64>> = vec![None; plan.tasks.len()];
    let ready = |done: &[Option<f64>], task: &SwarmTask| -> Option<f64> {
        task.after.iter().try_fold(0.0_f64, |latest, name| {
            let at = plan.tasks.iter().position(|other| other.name == *name)?;
            Some(latest.max(done[at]?))
        })
    };
    // A plan with a circle was refused before, so each round finds one.
    for _ in 0..plan.tasks.len() {
        let open = plan.tasks.iter().enumerate().filter(|(at, _)| done[*at].is_none());
        let next = open
            .filter_map(|(at, task)| Some((at, ready(&done, task)?)))
            .min_by(|(_, one), (_, two)| one.total_cmp(two));
        let Some((at, ready)) = next else { break };
        let Some(place) = free.iter_mut().min_by(|one, two| one.total_cmp(two)) else { break };
        *place = place.max(ready) + SECONDS_A_PART + SECONDS_A_LINE * lines(&plan.tasks[at]);
        done[at] = Some(*place);
    }
    done.into_iter().flatten().fold(0.0, f64::max)
}

/// What a person has to know to choose between a swarm and one agent.
pub fn advice(both: &SwarmEstimate) -> String {
    let (swarm, alone) = (in_words(both.swarm_seconds), in_words(both.alone_seconds));
    let price = times(both.swarm_usd / both.alone_usd.max(1e-9));
    let begin = if both.is_sooner() {
        format!("The swarm probably takes {swarm}, and one agent alone {alone}")
    } else {
        format!("One agent does this about as soon: it probably takes {alone}, and the swarm {swarm}")
    };
    format!("{begin}. The swarm costs about {price} (${:.2} and ${:.2}).", both.swarm_usd, both.alone_usd)
}

fn times(share: f64) -> String {
    match share {
        share if share < 0.75 => format!("{:.0}% of the price", share * 100.0),
        share if share < 1.5 => "the same".into(),
        share => format!("{share:.0} times the price"),
    }
}

fn in_words(seconds: f64) -> String {
    match (seconds / 60.0).round() {
        minutes if minutes < 1.0 => "less than a minute".into(),
        1.0 => "about a minute".into(),
        minutes => format!("about {minutes:.0} minutes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Price = Price { input: 0.25, cached_input: 0.005, output: 1.0 };
    const LARGE: Price = Price { input: 5.0, cached_input: 0.5, output: 25.0 };

    fn plan(parts: &[(&str, u32, &[&str])], writers: u32) -> SwarmPlan {
        let task = |(name, lines, after): &(&str, u32, &[&str])| SwarmTask {
            name: (*name).into(),
            lines: Some(*lines),
            after: after.iter().map(|name| (*name).to_owned()).collect(),
            ..SwarmTask::default()
        };
        let tasks = parts.iter().map(task).collect();
        SwarmPlan { tasks, writers, lead: "lead".into(), worker: "worker".into(), ..SwarmPlan::default() }
    }

    fn both(mut plan: SwarmPlan) -> SwarmEstimate {
        guess(&mut plan, |_| Some(SMALL));
        plan.estimate.unwrap()
    }

    /// The three jobs that were done both ways. One agent was as fast or faster in each, and the plan
    /// says so before anything starts.
    #[test]
    fn a_job_of_a_few_small_parts_is_for_one_agent() {
        let shop = ["a", "b", "c", "d", "e", "f", "g", "h"].map(|name| (name, 78, &[][..]));
        let money = [("a", 135, &[][..]), ("b", 167, &[]), ("c", 202, &[]), ("d", 205, &[]), ("e", 328, &[])];
        let before = &["a", "b", "c", "d", "e"][..];
        let charts = [
            ("a", 151, &[][..]),
            ("b", 172, &[]),
            ("c", 221, &[]),
            ("d", 204, &[]),
            ("e", 300, &[]),
            ("f", 360, before),
        ];
        for (job, alone_took) in [(plan(&shop, 4), 47.0), (plan(&money, 4), 116.0), (plan(&charts, 4), 214.0)]
        {
            let both = both(job);
            assert!(!both.is_sooner(), "{both:?}");
            assert!(both.swarm_usd > both.alone_usd, "{both:?}");
            assert!(
                (0.5..2.1).contains(&(both.alone_seconds / alone_took)),
                "{both:?}, it took {alone_took}"
            );
        }
    }

    #[test]
    fn many_parts_side_by_side_are_for_a_swarm() {
        let names: Vec<String> = (0..24).map(|n| format!("p{n}")).collect();
        let parts: Vec<(&str, u32, &[&str])> =
            names.iter().map(|name| (name.as_str(), 200, &[][..])).collect();
        let wide = both(plan(&parts, 8));
        assert!(wide.is_sooner(), "{wide:?}");
        assert!(both(plan(&parts, 1)).swarm_seconds > wide.alone_seconds, "one place is no swarm");
        // The same parts in a row take as long as they do in one agent.
        let row: Vec<Vec<&str>> = (0..24)
            .map(|n: usize| n.checked_sub(1).map(|n| names[n].as_str()).into_iter().collect())
            .collect();
        let parts: Vec<(&str, u32, &[&str])> =
            names.iter().zip(&row).map(|(name, after)| (name.as_str(), 200, after.as_slice())).collect();
        assert!(!both(plan(&parts, 8)).is_sooner());
    }

    #[test]
    fn small_models_can_make_a_swarm_the_cheaper_way() {
        let names: Vec<String> = (0..20).map(|n| format!("p{n}")).collect();
        let parts: Vec<(&str, u32, &[&str])> =
            names.iter().map(|name| (name.as_str(), 150, &[][..])).collect();
        let mut mixed = plan(&parts, 8);
        guess(&mut mixed, |name| Some(if name == "lead" { LARGE } else { SMALL }));
        let both = mixed.estimate.unwrap();
        assert!(both.swarm_usd < both.alone_usd, "{both:?}");
        assert!(advice(&both).contains("% of the price"), "{}", advice(&both));
        guess(&mut mixed, |name| (name == "lead").then_some(LARGE));
        assert_eq!((mixed.estimate, mixed.likely_usd), (None, None), "nothing is said without a price");
    }

    #[test]
    fn the_choice_is_said_in_words() {
        let both =
            SwarmEstimate { swarm_seconds: 240.0, alone_seconds: 540.0, swarm_usd: 0.3, alone_usd: 0.1 };
        assert_eq!(
            advice(&both),
            "The swarm probably takes about 4 minutes, and one agent alone about 9 minutes. The swarm costs \
             about 3 times the price ($0.30 and $0.10)."
        );
        let small = SwarmEstimate { alone_seconds: 50.0, swarm_seconds: 75.0, ..both };
        assert!(advice(&small).starts_with("One agent does this about as soon: it probably takes about a"));
    }
}
