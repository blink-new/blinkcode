//! What a plan will take, and what one agent alone would take for the same job, said before
//! anything starts, so that a person can choose.
//!
//! **Rough numbers.** They are fitted to nine runs of five jobs that a small fast model did both ways, which
//! the first test below lists. Where they are wrong they should be wrong against the swarm.

use blinkcode_protocol::{SwarmEstimate, SwarmPlan, SwarmTask};

use crate::Price;

/// What one agent needs for a line it writes or changes, with the thinking, reading and testing around
/// it.
const SECONDS_A_LINE: f64 = 0.1;
const TOKENS_A_LINE: f64 = 25.0;
/// The same when all of it is one change over and over: it writes a script.
const SECONDS_A_LINE_ALIKE: f64 = 0.055;
const TOKENS_A_LINE_ALIKE: f64 = 12.0;
/// A writer of a swarm sees only its own part, so each finds out for itself what one agent finds out
/// once.
const SECONDS_A_LINE_APART: f64 = 0.17;
const TOKENS_A_LINE_APART: f64 = 50.0;
/// Before an agent writes its first line, and after its last.
const SECONDS_ALONE: f64 = 10.0;
const SECONDS_A_PART: f64 = 30.0;
/// The lead reads the project and plans. A fresh agent looks at the whole, and now and then something
/// has to be repaired.
const SECONDS_TO_PLAN: f64 = 30.0;
const SECONDS_TO_LOOK: f64 = 25.0;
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
    fn alone(lines: f64, tokens_a_line: f64) -> Self {
        Self {
            calls: 6.0 + lines / 150.0,
            context: START + 20.0 * lines,
            written: 1_000.0 + tokens_a_line * lines,
        }
    }

    fn part(lines: f64) -> Self {
        Self {
            calls: 3.0,
            context: START + 2_000.0 + 20.0 * lines,
            written: 3_000.0 + TOKENS_A_LINE_APART * lines,
        }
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
        Work { calls: 5.0, context: START + 10.0 * all.min(2_000.0), written: 3_000.0 + 150.0 * count };
    let looking = Work { calls: 8.0, context: START + 12.0 * all, written: 3_000.0 };
    let (seconds, tokens) = if plan.alike {
        (SECONDS_A_LINE_ALIKE, TOKENS_A_LINE_ALIKE)
    } else {
        (SECONDS_A_LINE, TOKENS_A_LINE)
    };
    let looks = if plan.without_review { 0.0 } else { 1.0 };
    let parts: f64 = plan.tasks.iter().map(|task| Work::part(lines(task)).usd(worker)).sum();
    SwarmEstimate {
        swarm_seconds: SECONDS_TO_PLAN + side_by_side(plan) + looks * SECONDS_TO_LOOK,
        alone_seconds: SECONDS_ALONE + seconds * all,
        swarm_usd: planning.usd(lead) + parts + looks * looking.usd(lead),
        // One agent works on the model the person uses, which is the lead's.
        alone_usd: Work::alone(all, tokens).usd(lead),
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
        *place = place.max(ready) + SECONDS_A_PART + SECONDS_A_LINE_APART * lines(&plan.tasks[at]);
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

    /// Every job that was done both ways, with the parts its plan had and the seconds both ways really
    /// took. **Nowhere may the estimate be for the swarm when it wasn't clearly sooner.** The other way
    /// round it may: whoever wants the swarm can still have it.
    #[test]
    fn the_estimate_promises_no_more_than_was_measured() {
        let eight = ["a", "b", "c", "d", "e", "f", "g", "h"].map(|name| (name, 78, &[][..]));
        let five = [("a", 135, &[][..]), ("b", 167, &[]), ("c", 202, &[]), ("d", 205, &[]), ("e", 328, &[])];
        let before = &["a", "b", "c", "d", "e"][..];
        let six = [
            ("a", 151, &[][..]),
            ("b", 172, &[]),
            ("c", 221, &[]),
            ("d", 204, &[]),
            ("e", 300, &[]),
            ("f", 360, before),
        ];
        let names: Vec<String> = (0..24).map(|n| format!("p{n}")).collect();
        let many = |count: usize, lines: u32, after: &'static [&'static str]| {
            names[..count].iter().map(|name| (name.as_str(), lines, after)).collect::<Vec<_>>()
        };
        // Tests for twenty-four modules, three times: in 24, 8 and 6 parts.
        let (small, middle, large) = (many(24, 100, &[]), many(8, 300, &[]), many(6, 483, &[]));
        // One change in twenty modules, which all wait for the first part.
        let mut change = many(20, 105, &["p0"]);
        change[0].2 = &[];
        let alike = |plan: SwarmPlan| SwarmPlan { alike: true, ..plan };
        let quick = |plan: SwarmPlan| SwarmPlan { without_review: true, ..plan };
        for (what, plan, swarm, alone) in [
            ("eight faults", plan(&eight, 4), 178.0, 47.0),
            ("money", plan(&five, 4), 295.0, 116.0),
            ("charts", plan(&six, 4), 392.0, 214.0),
            ("tests in 24 parts", plan(&small, 8), 187.0, 235.0),
            ("tests in 8 parts", quick(plan(&middle, 8)), 146.0, 235.0),
            ("tests in 6 parts", quick(plan(&large, 8)), 144.0, 235.0),
            ("one change", quick(plan(&change, 8)), 153.0, 126.0),
            ("one change, and the lead says so", alike(plan(&change, 8)), 266.0, 126.0),
        ] {
            let said = both(plan);
            assert!(!said.is_sooner() || swarm * 3.0 <= alone * 2.0, "{what}: {said:?}");
            assert!((0.5..2.0).contains(&(said.alone_seconds / alone)), "{what}: {said:?}, it took {alone}");
            assert!((0.4..2.0).contains(&(said.swarm_seconds / swarm)), "{what}: {said:?}, it took {swarm}");
        }
        assert!(both(quick(plan(&large, 8))).is_sooner(), "it isn't against every swarm");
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
