//! One purse for a whole session, all its agents and all their helper calls.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use blinkcode_protocol::{Cost, Usage};
use tokio::sync::Notify;

use crate::{FromTill, ModelInfo, Price, Room, Till, contained::whose_mistake, lock};

/// What is set aside for the answer of a call before its real price is known.
const OUTPUT_SHARE: u64 = 2_000;

/// How soon the till is asked again when running calls stand in the way.
const ASK_AGAIN: Duration = Duration::from_millis(200);

/// Where a run stops by itself. `None` means no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Limits {
    /// Model calls for one prompt.
    pub turns: Option<u32>,
    /// Dollars for the session, subagents and helper calls included.
    pub usd: Option<f64>,
    /// Tokens read and written in the session.
    pub tokens: Option<u64>,
}

/// What a session has used so far.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spent {
    pub usage: Usage,
    pub usd: f64,
    /// Some calls had no price, so the real sum is higher.
    pub incomplete: bool,
    pub calls: u64,
    /// How long models took to answer, all calls added up.
    pub model_time: Duration,
}

/// What the meter shows at one moment, to tell what came in between.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Reading {
    pub spent: Spent,
    /// Calls whose price we worked out ourselves, and calls without any.
    pub estimated: u64,
    pub unpriced: u64,
}

pub(crate) struct Meter {
    state: Mutex<State>,
    settled: Notify,
}

#[derive(Default)]
struct State {
    limits: Limits,
    spent: Spent,
    estimated: u64,
    unpriced: u64,
    /// In billionths of a dollar, because ten thousand small sums must add up exactly.
    spent_nano: u64,
    reserved_nano: u64,
}

/// Money set aside for one call. Dropping it without a price gives the money back.
pub(crate) struct Reservation {
    meter: Arc<Meter>,
    nano: u64,
    since: Instant,
}

/// Every meter a call counts in: the agent's own first, the session's last.
#[derive(Clone)]
pub(crate) struct Purses {
    list: Vec<Arc<Meter>>,
    /// One more limit while a prompt runs that came by itself. The agents it starts share it.
    round: Arc<Mutex<Option<Arc<Meter>>>>,
    till: Option<Arc<dyn Till>>,
}

/// Money set aside for one call in every purse it is paid from.
pub(crate) struct SetAside {
    parts: Vec<Reservation>,
    from_till: Option<Box<dyn FromTill>>,
}

impl Purses {
    pub fn of_session(meter: &Arc<Meter>, till: Option<Arc<dyn Till>>) -> Self {
        let own = Meter::new(Limits::default(), Spent::default());
        Self { list: vec![own, Arc::clone(meter)], round: Arc::default(), till }
    }

    /// For an agent that is started by the one these belong to.
    pub fn within(&self, purse: Option<Arc<Meter>>) -> Self {
        let own = Meter::new(Limits::default(), Spent::default());
        let list = [own].into_iter().chain(purse).chain(self.list.iter().cloned()).collect();
        Self { list, round: Arc::clone(&self.round), till: self.till.clone() }
    }

    pub fn limit_round(&self, purse: Option<Arc<Meter>>) {
        *lock(&self.round) = purse;
    }

    /// Whether one of them has a limit in dollars, which nobody can keep without a price.
    pub fn need_a_price(&self) -> bool {
        let round = lock(&self.round).clone();
        self.list.iter().chain(&round).any(|meter| lock(&meter.state).limits.usd.is_some())
    }

    /// What this agent and those it started have cost.
    pub fn spent(&self) -> Spent {
        self.list[0].spent()
    }

    /// Like [`Meter::reserve`], in all of them. All agents ask in the same order, from their
    /// own to the session's, so no two ever wait for each other.
    pub async fn reserve(&self, info: &ModelInfo, input: u64, cached: u64) -> Result<SetAside, String> {
        let mut meters = self.list.clone();
        meters.splice(meters.len() - 1..meters.len() - 1, lock(&self.round).clone());
        let mut aside = Vec::with_capacity(meters.len());
        for meter in &meters {
            aside.push(meter.reserve(info, input, cached).await?);
        }
        let least = info.price.map(|price| least_cost(&price, info, input, cached) as f64 / 1e9);
        Ok(SetAside { parts: aside, from_till: self.ask_till(least).await? })
    }

    async fn ask_till(&self, least_usd: Option<f64>) -> Result<Option<Box<dyn FromTill>>, String> {
        let Some(till) = &self.till else { return Ok(None) };
        loop {
            let asked = Arc::clone(till);
            // When it breaks, nothing is spent.
            let work = blinkcode_api::contained::like_me(move || asked.set_aside(least_usd));
            let room = tokio::task::spawn_blocking(work).await;
            match room.map_err(|error| error.to_string())? {
                Room::Yes(money) => return Ok(Some(money)),
                Room::Wait => tokio::time::sleep(ASK_AGAIN).await,
                Room::No(why) => return Err(why),
            }
        }
    }
}

impl SetAside {
    /// The cost, and lines the person should read now.
    pub fn settle(
        self,
        usage: Usage,
        reported: Option<Cost>,
        price: Option<Price>,
    ) -> (Option<Cost>, Vec<String>) {
        let mut cost = None;
        for part in self.parts {
            cost = part.settle(usage, reported, price);
        }
        let news = self.from_till.map(|money| money.settle(cost.map(|cost| cost.usd)));
        (cost, news.unwrap_or_default())
    }
}

impl Meter {
    pub fn new(limits: Limits, already: Spent) -> Arc<Self> {
        let state = State { limits, spent: already, spent_nano: nano(already.usd), ..State::default() };
        Arc::new(Self { state: Mutex::new(state), settled: Notify::new() })
    }

    /// Sets aside the least a call will cost. Waits when only running calls stand in the way,
    /// and refuses when the limit is reached. The text of the error is for the person.
    pub async fn reserve(
        self: &Arc<Self>,
        info: &ModelInfo,
        input: u64,
        cached: u64,
    ) -> Result<Reservation, String> {
        let nano = self.least_cost(info, input, cached)?;
        loop {
            let settled = self.settled.notified();
            tokio::pin!(settled);
            settled.as_mut().enable();
            if self.try_reserve(nano)? {
                return Ok(Reservation { meter: Arc::clone(self), nano, since: Instant::now() });
            }
            settled.await;
        }
    }

    /// The person gives more, or less. Calls that wait look again.
    pub fn set_usd(&self, limit: Option<f64>) {
        lock(&self.state).limits.usd = limit;
        self.settled.notify_waiters();
    }

    pub fn read(&self) -> Reading {
        let state = lock(&self.state);
        Reading { spent: state.spent, estimated: state.estimated, unpriced: state.unpriced }
    }

    pub fn spent(&self) -> Spent {
        lock(&self.state).spent
    }

    fn least_cost(&self, info: &ModelInfo, input: u64, cached: u64) -> Result<u64, String> {
        match (info.price, lock(&self.state).limits.usd) {
            (Some(price), _) => Ok(least_cost(&price, info, input, cached)),
            (None, None) => Ok(0),
            (None, Some(_)) => Err("This model has no known price, so a limit in dollars can't be kept. Write its \
                                    `price` in the settings, under `models`, or set a limit in tokens instead."
                .into()),
        }
    }

    /// True when the money was set aside, false when a running call has to end first.
    fn try_reserve(&self, nano_usd: u64) -> Result<bool, String> {
        // Whoever broke while counting may have left out a call.
        if self.state.is_poisoned() {
            return Err(format!(
                "Nobody knows any more what was spent, so nothing more is. {}",
                whose_mistake()
            ));
        }
        let mut state = lock(&self.state);
        if let Some(limit) = state.limits.tokens {
            let used = state.spent.usage.input + state.spent.usage.output;
            if used >= limit {
                return Err(format!("The limit of {limit} tokens is reached: {used} were used."));
            }
        }
        if let Some(limit) = state.limits.usd {
            let limit_nano = nano(limit);
            if state.spent_nano + nano_usd > limit_nano {
                return Err(format!(
                    "The limit of {} is reached: {} is spent, and the next call costs at least {}.",
                    in_words(limit_nano),
                    in_words(state.spent_nano),
                    in_words(nano_usd)
                ));
            }
            if state.spent_nano + state.reserved_nano + nano_usd > limit_nano {
                return Ok(false);
            }
        }
        state.reserved_nano += nano_usd;
        Ok(true)
    }
}

impl Reservation {
    /// Counts a finished call and gives its cost, worked out from the price when the provider
    /// didn't say.
    pub fn settle(self, usage: Usage, reported: Option<Cost>, price: Option<Price>) -> Option<Cost> {
        let cost = reported.or_else(|| {
            let usd = price_of(&price?, usage.input, usage.cache_read, usage.output) as f64 / 1e9;
            Some(Cost { usd, reported: false })
        });
        let mut state = lock(&self.meter.state);
        state.spent.usage += usage;
        state.spent.calls += 1;
        state.spent.model_time += self.since.elapsed();
        match cost {
            Some(cost) => {
                state.spent_nano += nano(cost.usd);
                state.estimated += u64::from(!cost.reported);
            }
            None => {
                state.spent.incomplete = true;
                state.unpriced += 1;
            }
        }
        state.spent.usd = state.spent_nano as f64 / 1e9;
        cost
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        lock(&self.meter.state).reserved_nano -= self.nano;
        self.meter.settled.notify_waiters();
    }
}

/// How much of the price of a call was for reading.
pub(crate) fn share_of_reading(price: Option<Price>, usage: &Usage) -> f64 {
    let Some(price) = price else { return 0.0 };
    let of = |output| price_of(&price, usage.input, usage.cache_read, output) as f64;
    of(0) / of(usage.output).max(1.0)
}

fn least_cost(price: &Price, info: &ModelInfo, input: u64, cached: u64) -> u64 {
    let share = info.max_output_tokens.map_or(OUTPUT_SHARE, |most| OUTPUT_SHARE.min(most.into()));
    price_of(price, input, cached, share)
}

/// In billionths of a dollar: a price for a million tokens is that many thousandths of it.
fn price_of(price: &Price, input: u64, cached: u64, output: u64) -> u64 {
    let cached = cached.min(input);
    let sum = (input - cached) as f64 * price.input
        + cached as f64 * price.cached_input
        + output as f64 * price.output;
    (sum * 1e3).round().max(0.0) as u64
}

fn nano(usd: f64) -> u64 {
    (usd * 1e9).round().max(0.0) as u64
}

/// A sum above nothing is never shown as nothing.
pub(crate) fn dollars(usd: f64) -> String {
    in_words(nano(usd))
}

fn in_words(nano: u64) -> String {
    match nano {
        0 => "$0".into(),
        1..10_000_000 => format!("${:.4}", (nano as f64 / 1e9).max(0.0001)),
        _ => format!("${:.2}", nano as f64 / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(input: f64, output: f64) -> ModelInfo {
        ModelInfo { price: Some(Price { input, cached_input: input / 10.0, output }), ..ModelInfo::default() }
    }

    fn reported(usd: f64) -> Option<Cost> {
        Some(Cost { usd, reported: true })
    }

    fn dollars_limit(usd: f64) -> Limits {
        Limits { usd: Some(usd), ..Limits::default() }
    }

    /// MODEL-257
    #[tokio::test]
    async fn a_call_that_can_not_fit_is_not_made() {
        let meter = Meter::new(dollars_limit(1.0), Spent { usd: 0.69, ..Spent::default() });
        let error = meter.reserve(&info(3.0, 15.0), 190_000, 0).await.err().unwrap();
        assert_eq!(
            error,
            "The limit of $1.00 is reached: $0.69 is spent, and the next call costs at least $0.60."
        );
        assert!(meter.reserve(&info(3.0, 15.0), 190_000, 180_000).await.is_ok(), "cached tokens are cheaper");
    }

    /// Whoever broke while counting may have left something out, so nothing more is spent.
    #[tokio::test]
    async fn nothing_is_spent_after_a_break_in_the_counting() {
        let meter = Meter::new(dollars_limit(1.0), Spent::default());
        let broken = Arc::clone(&meter);
        std::thread::spawn(move || {
            let _state = broken.state.lock().unwrap();
            panic!("on purpose");
        })
        .join()
        .unwrap_err();
        let error = meter.reserve(&info(3.0, 15.0), 100, 0).await.err().unwrap();
        assert!(error.starts_with("Nobody knows any more what was spent"), "{error}");
    }

    /// MODEL-258, AGENT-182
    #[tokio::test]
    async fn parallel_agents_never_pass_the_limit_together() {
        let meter = Meter::new(dollars_limit(5.0), Spent { usd: 4.0, ..Spent::default() });
        let mut agents = tokio::task::JoinSet::new();
        for _ in 0..40 {
            let meter = Arc::clone(&meter);
            agents.spawn(async move {
                let Ok(reservation) = meter.reserve(&info(3.0, 15.0), 90_000, 0).await else { return false };
                tokio::time::sleep(Duration::from_millis(1)).await;
                reservation.settle(Usage::default(), reported(0.30), None);
                true
            });
        }
        let made = agents.join_all().await.into_iter().filter(|made| *made).count();
        assert_eq!(made, 3);
        assert!((meter.spent().usd - 4.9).abs() < 1e-9);
    }

    /// A call waits for room in each purse it is paid from, and hears when one grows.
    #[tokio::test]
    async fn every_purse_has_to_have_room() {
        let session = Meter::new(dollars_limit(10.0), Spent::default());
        let small = Meter::new(dollars_limit(0.5), Spent::default());
        let agent = Purses::of_session(&session, None).within(Some(Arc::clone(&small)));
        let model = info(3.0, 15.0);
        let first = agent.reserve(&model, 90_000, 0).await.unwrap();
        let second = agent.reserve(&model, 90_000, 0);
        tokio::pin!(second);
        let waits = tokio::time::timeout(Duration::from_millis(20), &mut second).await;
        assert!(waits.is_err(), "the first call may leave enough");
        small.set_usd(Some(1.0));
        let second = second.await.unwrap();
        assert_eq!(first.settle(Usage::default(), reported(0.2), None).0, reported(0.2));
        second.settle(Usage::default(), reported(0.1), None);
        assert_eq!((agent.spent().calls, small.spent().calls, session.spent().calls), (2, 2, 2));
        assert_eq!(small.spent().usd, session.spent().usd);
        small.set_usd(Some(0.1));
        let refused = agent.reserve(&model, 90_000, 0).await.err().unwrap();
        assert!(refused.starts_with("The limit of $0.10 is reached"), "{refused}");
    }

    /// Another session may be just about to end its call, so the till is asked again.
    #[tokio::test]
    async fn the_till_of_the_computer_has_the_last_word() {
        struct Drawer(Mutex<(Vec<&'static str>, Vec<Option<f64>>)>);
        struct Note(Arc<Drawer>);
        struct Shop(Arc<Drawer>);
        impl Till for Shop {
            fn set_aside(&self, least_usd: Option<f64>) -> Room {
                assert_eq!(least_usd, Some(0.6));
                match lock(&self.0.0).0.pop() {
                    Some("wait") => Room::Wait,
                    Some("no") => Room::No("closed until tomorrow".into()),
                    _ => Room::Yes(Box::new(Note(Arc::clone(&self.0)))),
                }
            }
        }
        impl FromTill for Note {
            fn settle(self: Box<Self>, cost_usd: Option<f64>) -> Vec<String> {
                lock(&self.0.0).1.push(cost_usd);
                vec!["nearly".into()]
            }
        }
        let drawer = Arc::new(Drawer(Mutex::new((vec!["no", "yes", "wait"], Vec::new()))));
        let session = Meter::new(Limits::default(), Spent::default());
        let agent = Purses::of_session(&session, Some(Arc::new(Shop(Arc::clone(&drawer))))).within(None);
        let aside = agent.reserve(&info(3.0, 15.0), 190_000, 0).await.unwrap();
        assert_eq!(
            aside.settle(Usage::default(), reported(0.3), None),
            (reported(0.3), vec!["nearly".into()])
        );
        assert_eq!(agent.reserve(&info(3.0, 15.0), 190_000, 0).await.err().unwrap(), "closed until tomorrow");
        assert_eq!(lock(&drawer.0).1, [Some(0.3)]);
        assert_eq!(lock(&session.state).reserved_nano, 0, "what was set aside here is given back");
    }

    /// MODEL-269
    #[tokio::test]
    async fn small_sums_add_up_exactly() {
        let meter = Meter::new(Limits::default(), Spent::default());
        for _ in 0..10_000 {
            let reservation = meter.reserve(&info(1.0, 1.0), 10, 0).await.unwrap();
            reservation.settle(Usage::default(), reported(0.000_123), None);
        }
        assert_eq!(meter.spent().usd, 1.23);
        assert_eq!(in_words(4_900_000), "$0.0049");
        assert_eq!(in_words(3), "$0.0001");
    }

    /// MODEL-183, MODEL-267
    #[tokio::test]
    async fn an_unknown_price_is_said_and_never_zero() {
        let free_run = Meter::new(Limits::default(), Spent::default());
        let reservation = free_run.reserve(&ModelInfo::default(), 10, 0).await.unwrap();
        assert_eq!(reservation.settle(Usage { input: 10, ..Usage::default() }, None, None), None);
        assert!(free_run.spent().incomplete);
        let limited = Meter::new(dollars_limit(1.0), Spent::default());
        assert!(
            limited.reserve(&ModelInfo::default(), 10, 0).await.err().unwrap().contains("no known price")
        );
    }

    #[tokio::test]
    async fn a_dropped_call_gives_its_money_back() {
        let meter = Meter::new(dollars_limit(1.0), Spent::default());
        let first = meter.reserve(&info(3.0, 0.0), 300_000, 0).await.unwrap();
        let second =
            tokio::time::timeout(Duration::from_millis(20), meter.reserve(&info(3.0, 0.0), 300_000, 0)).await;
        assert!(second.is_err(), "the second call waits for the first");
        drop(first);
        assert!(meter.reserve(&info(3.0, 0.0), 300_000, 0).await.is_ok());
    }
}
