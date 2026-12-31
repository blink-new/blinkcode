//! What the program tells a model in the middle of its work, at the end of a result: that a
//! change is not checked yet, and how much of a limit is used. A line there leaves everything
//! before it as it was sent, so the cache keeps its worth.

use std::time::{Duration, Instant};

use crate::{agent::Agent, meter::dollars, receipt::Evidence};

/// Shares of a limit at which the model hears of it, in percent.
const HALF: u32 = 50;
const NEARLY: u32 = 80;

/// Belongs to everything with which we send a model on by ourselves. Without it, words such as
/// "find what isn't done" were an order to rewrite the whole history of a repository.
pub(crate) const WITHIN: &str =
    "Do nothing that the person didn't ask for, least of all what can't be taken back.";
const CHECK: &str = "This change is not checked yet. Before you say that the work is done, run what shows \
                     that it works, such as the tests or the build.";
const END_WELL: &str = "Bring the work to a good end now: finish what you began, check it, and leave out what \
                        was not asked for.";

/// The limits of a whole run, as they were set at its start.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RunLimits {
    pub usd: Option<f64>,
    pub time: Option<Duration>,
    pub began: Instant,
}

/// What this agent was told already.
#[derive(Debug, Default)]
pub(crate) struct Told {
    /// The number of checks there had been when it was reminded to make one.
    reminded: Option<u64>,
    money: u32,
    time: u32,
}

impl Agent {
    /// Notes for the results of a step that began at `began`.
    pub(crate) fn asides(&mut self, began: u64) -> Vec<String> {
        let shared = &self.host.shared;
        let mut notes = Vec::new();
        if self.info().remind_to_check
            && self.host.tools.has("Bash")
            && !self.host.is_apart()
            && let Some(checks) = shared.evidence.unchecked_since(began)
            && self.told.reminded != Some(checks)
        {
            self.told.reminded = Some(checks);
            notes.push(format!("{CHECK} {WITHIN}"));
        }
        let limits = shared.limits;
        if let Some(limit) = limits.usd {
            let spent = shared.meter.spent().usd;
            let used = format!("{} of {}", dollars(spent), dollars(limit));
            notes.extend(about(&mut self.told.money, "money", spent / limit, &used));
        }
        if let Some(limit) = limits.time {
            let spent = limits.began.elapsed();
            let used = format!("{} of {}", in_words(spent), in_words(limit));
            let share = spent.as_secs_f64() / limit.as_secs_f64().max(f64::MIN_POSITIVE);
            notes.extend(about(&mut self.told.time, "time", share, &used));
        }
        notes
    }
}

impl Evidence {
    /// How many checks there have been, when files changed since `began` and none looked at them.
    fn unchecked_since(&self, began: u64) -> Option<u64> {
        self.changed_after(began).then(|| self.checks_so_far()).filter(|_| self.standing().is_empty())
    }
}

/// A line when a share is reached for the first time. After the higher one the lower is no news.
fn about(told: &mut u32, what: &str, share: f64, used: &str) -> Option<String> {
    let percent = if share.is_finite() { (share * 100.0) as u32 } else { NEARLY };
    let reached = [NEARLY, HALF].into_iter().find(|mark| percent >= *mark)?;
    if *told >= reached {
        return None;
    }
    *told = reached;
    let line = format!("{percent}% of the {what} for this run is used: {used}.");
    Some(if reached == NEARLY { format!("{line} {END_WELL}") } else { line })
}

fn in_words(time: Duration) -> String {
    let seconds = time.as_secs();
    if seconds < 120 { format!("{seconds} s") } else { format!("{} min", seconds / 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_share_is_told_once_and_a_late_start_hears_only_the_last() {
        let mut told = 0;
        let mut hear = |share| about(&mut told, "money", share, "x of y");
        assert_eq!(hear(0.49), None);
        assert_eq!(hear(0.5).as_deref(), Some("50% of the money for this run is used: x of y."));
        assert_eq!((hear(0.6), hear(0.79)), (None, None));
        assert!(hear(0.83).unwrap_or_default().starts_with("83% of the money"));
        assert_eq!((hear(0.9), hear(0.5), hear(2.0)), (None, None, None));
        let mut late = 0;
        assert!(about(&mut late, "time", 0.95, "").is_some_and(|line| line.contains("good end")));
        assert_eq!(about(&mut late, "time", 0.95, ""), None);
    }
}
