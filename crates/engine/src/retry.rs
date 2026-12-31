//! When a failed model call is sent again, and how long that waits.

use std::{
    hash::{BuildHasher, RandomState},
    time::{Duration, Instant, SystemTime},
};

use blinkcode_api::ModelError;
use tokio::sync::futures::Notified;
use tokio_util::sync::CancellationToken;

/// Only the engine retries. A model client reports the first failure and stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetryPolicy {
    /// How often one call is sent again at least.
    pub attempts: u32,
    /// For how long it is tried at least. A provider that is busy for a minute must not cost the
    /// work of an hour, however quickly it says no.
    pub at_least: Duration,
    /// Doubles with every attempt, up to `longest_wait`.
    pub first_wait: Duration,
    pub longest_wait: Duration,
    /// A provider that asks for more than this gets no wait: the person is told instead.
    pub longest_asked: Duration,
    /// How long to wait for a network. Meanwhile nothing counts as an attempt.
    pub longest_offline: Duration,
}

impl RetryPolicy {
    /// A person sees the countdown and can choose another model. Without one nobody can, and the
    /// whole task would be lost.
    pub fn with_a_person(attended: bool) -> Self {
        let at_least = if attended { Self::default().at_least } else { Duration::from_secs(10 * 60) };
        Self { at_least, ..Self::default() }
    }

    /// How long to wait before an answer that was empty is asked for again, for the first time, the
    /// second and so on. Whoever says nothing is often only overloaded.
    pub fn after_nothing(&self, times: u32) -> Duration {
        let wait =
            self.first_wait.saturating_mul(2).saturating_mul(4_u32.saturating_pow(times.saturating_sub(1)));
        wait.min(self.longest_wait).mul_f64(0.75 + random() / 2.0)
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            attempts: 10,
            at_least: Duration::from_secs(2 * 60),
            first_wait: Duration::from_millis(500),
            longest_wait: Duration::from_secs(60),
            longest_asked: Duration::from_secs(15 * 60),
            longest_offline: Duration::from_secs(12 * 60 * 60),
        }
    }
}

/// A cut that comes this late in an answer costs real time and money each time.
const LATE: Duration = Duration::from_secs(30);
/// This many late cuts at the same moment are no accident.
const SAME_CUTS: usize = 3;
/// After two lost answers of at least this price the person decides.
const DEAR_USD: f64 = 1.0;

/// "In zero seconds" is taken at its word this often in a row. Whoever goes on saying it is only busy.
const AT_ONCE: u32 = 3;

/// Without a network we look for one at least this often.
const LOOK_AGAIN: Duration = Duration::from_secs(10);

/// The failures of one model call.
#[derive(Debug, Default)]
pub(crate) struct Failures {
    pub count: u32,
    /// How often in a row the provider said "at once".
    at_once: u32,
    /// How often we waited, which is what our own waits grow by.
    waits: u32,
    /// When it failed first.
    since: Option<Instant>,
    cuts: Vec<Duration>,
    dear: u32,
    /// Since when there is no network, and how often that was seen.
    offline: Option<(SystemTime, u32)>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Next {
    Wait(Duration),
    /// With what to add to the message of the error.
    GiveUp(Option<String>),
}

impl Failures {
    /// `lasted` is how long the answer had been running, if it had begun.
    pub fn next(
        &mut self,
        policy: &RetryPolicy,
        error: &ModelError,
        lasted: Option<Duration>,
        lost_usd: f64,
    ) -> Next {
        if !error.may_retry() {
            return Next::GiveUp(None);
        }
        if let ModelError::Offline { .. } = error {
            return self.wait_for_network(policy);
        }
        self.offline = None;
        if let Some(late) = lasted.filter(|lasted| *lasted >= LATE) {
            self.cuts.push(late);
            if let Some(after) = self.same_cut() {
                return Next::GiveUp(Some(format!(
                    "The connection was cut {SAME_CUTS} times after about {after} seconds. A proxy or a \
                     firewall on the way probably limits how long a connection may last."
                )));
            }
        }
        if lost_usd >= DEAR_USD {
            self.dear += 1;
            if self.dear >= 2 {
                return Next::GiveUp(Some(
                    "Two long answers were lost and paid for, so it was not sent a third time by itself."
                        .into(),
                ));
            }
        }
        if let Some(asked) = error.retry_after().filter(|asked| *asked > policy.longest_asked) {
            return Next::GiveUp(Some(format!("It asks to wait {}.", in_words(asked))));
        }
        if self.count >= policy.attempts && self.left(policy).is_zero() {
            return Next::GiveUp((self.count > 0).then(|| format!("It was sent {} times.", self.count + 1)));
        }
        self.since.get_or_insert_with(Instant::now);
        self.count += 1;
        self.at_once = if error.retry_after() == Some(Duration::ZERO) { self.at_once + 1 } else { 0 };
        if (1..=AT_ONCE).contains(&self.at_once) {
            return Next::Wait(Duration::ZERO);
        }
        self.waits += 1;
        Next::Wait(self.wait(policy, error.retry_after()))
    }

    /// Nothing was sent, so nothing was lost: looking again soon costs nothing.
    fn wait_for_network(&mut self, policy: &RetryPolicy) -> Next {
        let (since, times) = self.offline.unwrap_or((SystemTime::now(), 0));
        self.offline = Some((since, times + 1));
        if since.elapsed().unwrap_or_default() >= policy.longest_offline {
            return Next::GiveUp(Some(format!("That was so for {}.", in_words(policy.longest_offline))));
        }
        Next::Wait(policy.first_wait.saturating_mul(1 << times.min(5)).min(LOOK_AGAIN))
    }

    /// How long it is still tried in any case.
    fn left(&self, policy: &RetryPolicy) -> Duration {
        policy.at_least.saturating_sub(self.since.map_or(Duration::ZERO, |since| since.elapsed()))
    }

    /// About how many attempts there will be at most, for the screen.
    pub fn most(&self, policy: &RetryPolicy) -> u32 {
        let more = self.left(policy).as_secs().div_ceil(policy.longest_wait.as_secs().max(1));
        policy.attempts.max(self.count + u32::try_from(more).unwrap_or(u32::MAX))
    }

    /// Spread out, so that two hundred agents refused in the same moment don't come back in
    /// the same moment.
    fn wait(&self, policy: &RetryPolicy, asked: Option<Duration>) -> Duration {
        let doubled =
            policy.first_wait.saturating_mul(1 << (self.waits - 1).min(20)).min(policy.longest_wait);
        match asked {
            None => doubled / 2 + doubled.mul_f64(random()),
            Some(asked) => {
                let spread = (policy.first_wait * 3).max(asked / 2);
                // Some say "one second" for as long as they are busy, so our own waits grow too.
                asked.max(doubled / 2) + spread.mul_f64(random())
            }
        }
    }

    fn same_cut(&self) -> Option<u64> {
        let last = self.cuts.last_chunk::<SAME_CUTS>()?;
        let (least, most) = (last.iter().min()?, last.iter().max()?);
        (*most - *least <= *most / 10).then_some(most.as_secs())
    }
}

/// Between 0 and 1. Good enough to spread waits, and not for anything secret.
pub(crate) fn random() -> f64 {
    RandomState::new().hash_one(0u8) as f64 / u64::MAX as f64
}

fn in_words(duration: Duration) -> String {
    match duration.as_secs() {
        seconds @ 0..120 => format!("{seconds} seconds"),
        seconds @ 120..7_200 => format!("{} minutes", seconds.div_ceil(60)),
        seconds => format!("{} hours", seconds.div_ceil(3_600)),
    }
}

/// Waits by the clock on the wall, so a computer that slept through the wait goes on at once
/// when it wakes. Returns false when the turn was interrupted.
pub(crate) async fn wait(delay: Duration, asked: Notified<'_>, cancel: &CancellationToken) -> bool {
    let until = SystemTime::now() + delay;
    tokio::pin!(asked);
    loop {
        let Ok(left) = until.duration_since(SystemTime::now()) else { return true };
        tokio::select! {
            biased;
            () = cancel.cancelled() => return false,
            () = &mut asked => return true,
            () = tokio::time::sleep(left.min(Duration::from_secs(1)).max(Duration::from_millis(1))) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy(retry_after: Option<Duration>) -> ModelError {
        ModelError::Unavailable { message: "busy".into(), retry_after, status: None }
    }

    fn wait_after(failures: &mut Failures, retry_after: Option<Duration>) -> Duration {
        match failures.next(&RetryPolicy::default(), &busy(retry_after), None, 0.0) {
            Next::Wait(wait) => wait,
            other => panic!("{other:?}"),
        }
    }

    /// MODEL-057: a network that is gone costs no attempt, and what comes after it begins anew.
    #[test]
    fn without_a_network_it_waits_and_counts_nothing() {
        let policy = RetryPolicy::default();
        let offline = ModelError::Offline { message: "no network".into() };
        let mut failures = Failures::default();
        for _ in 0..500 {
            let Next::Wait(wait) = failures.next(&policy, &offline, None, 0.0) else { panic!("it gave up") };
            assert!(wait <= LOOK_AGAIN, "{wait:?}");
        }
        assert_eq!(failures.count, 0);
        failures.offline = Some((SystemTime::now() - policy.longest_offline, 9));
        assert!(matches!(failures.next(&policy, &offline, None, 0.0), Next::GiveUp(Some(_))));
        wait_after(&mut failures, None);
        assert_eq!((failures.count, failures.offline), (1, None));
    }

    /// MODEL-240, MODEL-243, MODEL-245
    #[test]
    fn waits_grow_and_end_after_ten() {
        let mut failures = Failures::default();
        let waits: Vec<Duration> = (0..10).map(|_| wait_after(&mut failures, None)).collect();
        assert!(waits[0] >= Duration::from_millis(250) && waits[0] <= Duration::from_millis(750));
        assert!(waits[9] >= Duration::from_secs(30) && waits[9] <= Duration::from_secs(90));
        // Quick refusals don't use up the time, so it goes on until that is over too.
        assert!(matches!(failures.next(&RetryPolicy::default(), &busy(None), None, 0.0), Next::Wait(_)));
        failures.since = Instant::now().checked_sub(RetryPolicy::default().at_least);
        let end = failures.next(&RetryPolicy::default(), &busy(None), None, 0.0);
        assert_eq!(end, Next::GiveUp(Some("It was sent 12 times.".into())));
    }

    /// A provider that says "at once" is taken at its word, but not for ever.
    #[test]
    fn at_once_is_at_once_three_times() {
        let mut failures = Failures::default();
        let mut wait = |asked: u64| wait_after(&mut failures, Some(Duration::from_secs(asked)));
        let first: Vec<Duration> = (0..5).map(|_| wait(0)).collect();
        assert_eq!(first[..3], [Duration::ZERO; 3]);
        // Our own waits begin where they always do.
        assert!((250..=1_750).contains(&first[3].as_millis()), "{first:?}");
        assert!((500..=2_000).contains(&first[4].as_millis()), "{first:?}");
        assert!(wait(5) >= Duration::from_secs(5));
        assert_eq!(wait(0), Duration::ZERO, "it said something else in between");
    }

    /// MODEL-240: "busy, wait one second", again and again. The waits grow all the same, and nobody
    /// gives up before the time is over: ten minutes without a person, two with one.
    #[test]
    fn a_provider_that_always_says_one_second_is_waited_for() {
        for (attended, minutes) in [(false, 10), (true, 2)] {
            let policy = RetryPolicy::with_a_person(attended);
            assert_eq!(policy.at_least, Duration::from_secs(minutes * 60));
            let (mut failures, mut waited, mut times) = (Failures::default(), Duration::ZERO, 0);
            // The clock of the test goes by the waits.
            while waited < policy.at_least {
                let second = Some(Duration::from_secs(1));
                let Next::Wait(wait) = failures.next(&policy, &busy(second), None, 0.0) else {
                    panic!("it gave up after {waited:?}");
                };
                waited += wait;
                times += 1;
                failures.since = Instant::now().checked_sub(waited);
                assert!(failures.most(&policy) >= times);
            }
            assert!(waited < policy.at_least + Duration::from_secs(120) && times < 40, "{waited:?} {times}");
        }
    }

    #[test]
    fn empty_answers_are_waited_for_longer_each_time() {
        let policy = RetryPolicy::default();
        for (times, least, most) in [(1, 0.7, 1.3), (2, 2.9, 5.1), (3, 11.9, 20.1), (9, 44.9, 75.1)] {
            let wait = policy.after_nothing(times).as_secs_f64();
            assert!((least..=most).contains(&wait), "{times}: {wait}");
        }
    }

    /// MODEL-240, MODEL-250
    #[test]
    fn what_the_server_asks_for_is_kept() {
        let mut failures = Failures::default();
        assert!(wait_after(&mut failures, Some(Duration::from_secs(7))) >= Duration::from_secs(7));
        assert!(wait_after(&mut failures, Some(Duration::ZERO)) > Duration::ZERO);
        let day = busy(Some(Duration::from_secs(86_400)));
        let end = failures.next(&RetryPolicy::default(), &day, None, 0.0);
        assert_eq!(end, Next::GiveUp(Some("It asks to wait 24 hours.".into())));
    }

    /// MODEL-244
    #[test]
    fn two_hundred_agents_do_not_come_back_together() {
        let mut waits: Vec<u128> = (0..200)
            .map(|_| wait_after(&mut Failures::default(), Some(Duration::from_secs(2))).as_millis())
            .collect();
        waits.sort_unstable();
        let most = waits.iter().map(|at| waits.iter().filter(|w| (*at..at + 100).contains(*w)).count()).max();
        assert!(most.unwrap() <= 40, "{most:?} of 200 within 100 ms");
        assert!(waits[199] - waits[0] >= 1_000);
    }

    /// MODEL-242
    #[test]
    fn what_can_not_get_better_is_not_sent_again() {
        let error = ModelError::Payment { message: "no money".into(), url: None };
        assert_eq!(Failures::default().next(&RetryPolicy::default(), &error, None, 0.0), Next::GiveUp(None));
    }

    /// MODEL-078, MODEL-261
    #[test]
    fn the_same_expensive_failure_is_not_paid_for_ten_times() {
        let mut failures = Failures::default();
        let cut = |failures: &mut Failures, seconds, usd| {
            failures.next(&RetryPolicy::default(), &busy(None), Some(Duration::from_secs(seconds)), usd)
        };
        assert!(matches!(cut(&mut failures, 60, 0.0), Next::Wait(_)));
        assert!(matches!(cut(&mut failures, 61, 0.0), Next::Wait(_)));
        assert!(
            matches!(cut(&mut failures, 60, 0.0), Next::GiveUp(Some(text)) if text.contains("61 seconds"))
        );
        let mut failures = Failures::default();
        assert!(matches!(cut(&mut failures, 300, 1.2), Next::Wait(_)));
        assert!(matches!(cut(&mut failures, 100, 1.1), Next::GiveUp(Some(_))));
    }

    /// MODEL-246
    #[tokio::test]
    async fn a_wait_ends_at_once_when_the_person_says_so() {
        let (now, cancel) = (tokio::sync::Notify::new(), CancellationToken::new());
        let hour = Duration::from_secs(3_600);
        let (went_on, ()) = tokio::join!(wait(hour, now.notified(), &cancel), async { now.notify_waiters() });
        assert!(went_on);
        let (went_on, ()) = tokio::join!(wait(hour, now.notified(), &cancel), async { cancel.cancel() });
        assert!(!went_on);
    }
}
