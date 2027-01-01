//! One purse for a whole session, all its agents and all their helper calls.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use blinkcode_api::{Price, Purse};
use blinkcode_protocol::{Cost, Usage};
use tokio::sync::Notify;

use crate::{Claim, FromTill, Room, Surcharge, Till, host::AgentHost, lock};

/// An answer with less room than this is not worth its money: a model that thinks would hardly begin.
const LEAST_ANSWER: u64 = 2_000;

/// Near a limit a call gets half of what is left, so that agents side by side all find something.
/// But so much it always gets, if it is there.
const FAIR_ANSWER: u64 = 32_000;

/// How soon the till is asked again when running calls stand in the way.
const ASK_AGAIN: Duration = Duration::from_millis(200);

/// After so many times the person hears why nothing goes on. Most calls that stand in the way end sooner.
const TELL_AFTER: u32 = 5;

/// Tells the person why a call waits, and with `None` that it goes on.
pub(crate) type Tell<'a> = &'a (dyn Fn(Option<String>) + Sync);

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
    /// Of a plan. They paid for a part of `usd`, or for all of it.
    pub credits: f64,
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
    /// Calls that something else than the credits of a plan paid for.
    pub in_dollars: u64,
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
    in_dollars: u64,
    /// In billionths of a dollar, because ten thousand small sums must add up exactly.
    spent_nano: u64,
    reserved_nano: u64,
    is_at_limit: bool,
    reserved_tokens: u64,
}

/// What a call would like to do, before it is known how much of that the limits pay for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wish {
    /// The dearest one that can apply.
    pub price: Option<Price>,
    pub input: u64,
    /// Of `input`, what the provider surely has in its cache.
    pub cached: u64,
    /// The longest answer, with the thinking before it.
    pub output: u64,
    /// It is for a model that stands in. When that one is too dear, there may still be room for the one that was
    /// asked for.
    pub stands_in: bool,
    pub surcharge: Surcharge,
}

impl Wish {
    fn least_answer(&self) -> u64 {
        LEAST_ANSWER.min(self.output)
    }

    /// The most it costs at the provider's price, in dollars.
    pub fn at_price(&self) -> f64 {
        self.price.map_or(0.0, |price| price_of(&price, self.input, self.cached, self.output) as f64 / 1e9)
    }

    /// What may leave the account for it.
    fn nano(&self, output: u64) -> u64 {
        let at_price = self.price.map_or(0, |price| price_of(&price, self.input, self.cached, output));
        (at_price as f64 * self.surcharge.times).ceil() as u64
    }

    /// The longest answer that so much free money pays for. The one rule for every limit in dollars: of a run, a
    /// goal, a day, a month and a company. `None` when not even a useful one is paid for.
    fn answer_for(&self, free: u64) -> Option<u64> {
        let least = self.least_answer();
        free.checked_sub(self.nano(least))?;
        Some(self.output.min(share_of(self.tokens_for(free))).max(least))
    }

    /// Tokens of an answer that so much pays for, after all that is read. When they cost nothing there is no end, also
    /// with nothing left.
    fn tokens_for(&self, nano: u64) -> u64 {
        let each = self.price.map_or(0.0, |price| price.output) * 1e3 * self.surcharge.times;
        if each <= 0.0 {
            return u64::MAX;
        }
        // Whole ones only, and none less because of how numbers are rounded.
        (nano.saturating_sub(self.nano(0)) as f64 / each + 1e-6) as u64
    }
}

/// Money and tokens set aside for one call. Dropping it without a price gives them back.
pub(crate) struct Reservation {
    meter: Arc<Meter>,
    nano: u64,
    tokens: u64,
    /// The longest answer that this pays for.
    output: u64,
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
    /// What it was set aside for.
    wish: Wish,
    /// The longest answer the limits pay for, when that is less than the call would like.
    pub most_output: Option<u32>,
    parts: Vec<Reservation>,
    from_till: Option<Box<dyn FromTill>>,
    /// Goes with the rest when the call is counted.
    _claim: Claim,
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

    /// So little is left of a limit that only the work itself gets it.
    pub fn are_nearly_empty(&self) -> bool {
        let round = lock(&self.round).clone();
        self.list.iter().chain(&round).any(|meter| meter.is_nearly_empty())
    }

    /// What this agent and those it started have cost.
    pub fn spent(&self) -> Spent {
        self.list[0].spent()
    }

    /// Like [`Meter::reserve`], in all of them. All agents ask in the same order, from their
    /// own to the session's, so no two ever wait for each other.
    pub async fn reserve(&self, mut wish: Wish, tell: Tell<'_>) -> Result<SetAside, String> {
        let (wished, all) = (wish.output, wish);
        let mut meters = self.list.clone();
        meters.splice(meters.len() - 1..meters.len() - 1, lock(&self.round).clone());
        let mut aside = Vec::with_capacity(meters.len());
        for meter in &meters {
            let part = meter.reserve(&wish).await?;
            wish.output = part.output;
            aside.push(part);
        }
        // What the last purse can't pay for, the first ones need not hold ready.
        aside.iter_mut().for_each(|part| part.hold_only(&wish));
        let from_till = self.ask_till(wish, tell).await?;
        if let Some(usd) = from_till.as_ref().and_then(|money| money.usd()) {
            let paid = wish.tokens_for(nano(usd));
            wish.output = wish.output.min(paid.max(wish.least_answer()));
            aside.iter_mut().for_each(|part| part.hold_only(&wish));
        }
        let most_output = (wish.output < wished).then(|| u32::try_from(wish.output).unwrap_or(u32::MAX));
        Ok(SetAside { wish: all, most_output, parts: aside, from_till, _claim: Claim::default() })
    }

    async fn ask_till(&self, wish: Wish, tell: Tell<'_>) -> Result<Option<Box<dyn FromTill>>, String> {
        let Some(till) = &self.till else { return Ok(None) };
        let mut asked_before = 0;
        loop {
            let asked = Arc::clone(till);
            let room = tokio::task::spawn_blocking(move || {
                let usd = |output| wish.nano(output) as f64 / 1e9;
                let least = wish.least_answer();
                let takes = |free_usd: f64| usd(wish.answer_for(nano(free_usd)).unwrap_or(least));
                asked.set_aside(wish.price.map(|_| usd(least)), &takes)
            });
            let room = room.await;
            let room = room.map_err(|error| error.to_string())?;
            if asked_before >= TELL_AFTER && !matches!(room, Room::Wait(_)) {
                tell(None);
            }
            match room {
                Room::Yes(money) => return Ok(Some(money)),
                Room::Wait(why) => {
                    asked_before += 1;
                    if asked_before == TELL_AFTER {
                        tell(Some(why));
                    }
                    tokio::time::sleep(ASK_AGAIN).await;
                }
                Room::No(why) => return Err(why),
            }
        }
    }
}

/// The money for a call that is about to go out. Another model than the one that was asked may answer it.
pub(crate) struct Wallet<'a> {
    host: &'a AgentHost,
    /// The model that was asked for.
    asked: &'a str,
    wish: Wish,
    is_limited: bool,
    may_stand_in: bool,
    /// What is set aside, and for whom when another one stands in.
    aside: Mutex<Option<(SetAside, Option<StandIn>)>>,
}

/// A model that answers in place of the one that was asked for. It has a price of its own, and may be paid by
/// somebody else.
pub(crate) struct StandIn {
    pub model: String,
    pub price: Option<Price>,
}

impl<'a> Wallet<'a> {
    /// Without `may_stand_in` nobody but the one that was asked gets to read it.
    pub fn new(host: &'a AgentHost, asked: &'a str, aside: SetAside, may_stand_in: bool) -> Self {
        let is_limited = host.purses.need_a_price() || aside.is_limited();
        Self {
            host,
            asked,
            wish: aside.wish,
            is_limited,
            may_stand_in,
            aside: Mutex::new(Some((aside, None))),
        }
    }

    /// What is set aside for whoever answers. Nothing after a refusal, and then nobody does.
    pub fn into_aside(self) -> Option<(SetAside, Option<StandIn>)> {
        self.aside.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait::async_trait]
impl Purse for Wallet<'_> {
    fn is_limited(&self) -> bool {
        self.is_limited
    }

    fn input(&self) -> u64 {
        self.wish.input
    }

    async fn change_price(&self, model: &str, price: Option<Price>) -> Result<Option<u32>, String> {
        // First, or the call would stand in its own way.
        drop(lock(&self.aside).take());
        let stands_in = model != self.asked;
        if stands_in && !self.may_stand_in {
            return Err("It is asked of one model only.".into());
        }
        // What one provider has in its cache no other one has.
        let cached = if stands_in { 0 } else { self.wish.cached };
        // Another one may be paid by another account, and what that takes on top is worked out anew.
        self.host.shared.parts.catalog.look_who_pays(model, self.is_limited).await;
        let aside = self.host.set_aside(model, Wish { price, cached, stands_in, ..self.wish }).await?;
        let most = aside.most_output;
        let stand_in = stands_in.then(|| StandIn { model: model.to_owned(), price });
        *lock(&self.aside) = Some((aside, stand_in));
        Ok(most)
    }
}

impl SetAside {
    pub fn held_by(self, claim: Claim) -> Self {
        Self { _claim: claim, ..self }
    }

    /// A limit of a day, a month or a company holds for this call.
    pub fn is_limited(&self) -> bool {
        self.from_till.as_ref().is_some_and(|money| money.usd().is_some())
    }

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

    /// Sets aside the most a call can cost, for an answer as long as the limits pay for. Waits when only
    /// running calls stand in the way, and refuses when the limit is reached. The text of the error is
    /// for the person.
    pub async fn reserve(self: &Arc<Self>, wish: &Wish) -> Result<Reservation, String> {
        loop {
            let settled = self.settled.notified();
            tokio::pin!(settled);
            settled.as_mut().enable();
            {
                let mut state = lock(&self.state);
                if let Some(output) = state.room_for(wish)? {
                    let (nano, tokens) = (wish.nano(output), wish.input + output);
                    state.reserved_nano += nano;
                    state.reserved_tokens += tokens;
                    let (meter, since) = (Arc::clone(self), Instant::now());
                    return Ok(Reservation { meter, nano, tokens, output, since });
                }
            }
            settled.await;
        }
    }

    /// The person gives more, or less. Calls that wait look again.
    pub fn set_usd(&self, limit: Option<f64>) {
        let mut state = lock(&self.state);
        (state.limits.usd, state.is_at_limit) = (limit, false);
        drop(state);
        self.settled.notify_waiters();
    }

    /// A call had no room in here, and nobody has given more since.
    pub fn is_at_limit(&self) -> bool {
        lock(&self.state).is_at_limit
    }

    fn is_nearly_empty(&self) -> bool {
        const LAST: f64 = 0.95;
        let State { limits, spent, .. } = &*lock(&self.state);
        let tokens = (spent.usage.input + spent.usage.output) as f64;
        limits.usd.is_some_and(|most| spent.usd >= most * LAST)
            || limits.tokens.is_some_and(|most| tokens >= most as f64 * LAST)
    }

    pub fn read(&self) -> Reading {
        let state = lock(&self.state);
        Reading {
            spent: state.spent,
            estimated: state.estimated,
            unpriced: state.unpriced,
            in_dollars: state.in_dollars,
        }
    }

    pub fn spent(&self) -> Spent {
        lock(&self.state).spent
    }
}

impl State {
    /// The longest answer the limits pay for. `None` when a running call has to end first.
    fn room_for(&mut self, wish: &Wish) -> Result<Option<u64>, String> {
        let least = wish.least_answer();
        let mut output = wish.output;
        if let Some(limit) = self.limits.tokens {
            let used = self.spent.usage.input + self.spent.usage.output;
            let needs = wish.input + least;
            if used + needs > limit {
                return Err(format!(
                    "The limit of {limit} tokens is reached: {used} were used, and the next call needs at least \
                     {needs}."
                ));
            }
            let free = limit.saturating_sub(used + self.reserved_tokens);
            if needs > free {
                return Ok(None);
            }
            output = output.min(share_of(free - wish.input));
        }
        if let Some(limit) = self.limits.usd {
            if wish.price.is_none() {
                return Err("This model has no known price, so a limit in dollars can't be kept. Write its \
                            `price` in the settings, under `models`, or set a limit in tokens instead."
                    .into());
            };
            let (limit, costs) = (nano(limit), wish.nano(least));
            if self.spent_nano + costs > limit {
                self.is_at_limit |= !wish.stands_in;
                return Err(format!(
                    "The limit of {} is reached: {} is spent, and the next call costs at least {}.",
                    in_words(limit),
                    in_words(self.spent_nano),
                    in_words(costs)
                ));
            }
            let free = limit.saturating_sub(self.spent_nano + self.reserved_nano);
            let Some(paid) = wish.answer_for(free) else { return Ok(None) };
            output = output.min(paid);
        }
        Ok(Some(output.max(least)))
    }
}

/// What one call may take of it.
fn share_of(free: u64) -> u64 {
    free.min((free / 2).max(FAIR_ANSWER))
}

impl Reservation {
    /// Counts a finished call and gives its cost, worked out from the price when the provider
    /// didn't say.
    pub fn settle(self, usage: Usage, reported: Option<Cost>, price: Option<Price>) -> Option<Cost> {
        let cost = reported.or_else(|| {
            let usd = price_of(&price?, usage.input, usage.cache_read, usage.output) as f64 / 1e9;
            Some(Cost::estimated(usd))
        });
        let mut state = lock(&self.meter.state);
        state.spent.usage += usage;
        state.spent.calls += 1;
        state.spent.model_time += self.since.elapsed();
        match cost {
            Some(cost) => {
                state.spent_nano += nano(cost.usd);
                state.estimated += u64::from(!cost.reported);
                state.spent.credits += cost.paid.map_or(0.0, |paid| paid.credits);
                let is_in_dollars = cost.usd > 0.0 && !cost.paid.is_some_and(|paid| paid.whole);
                state.in_dollars += u64::from(is_in_dollars);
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

impl Reservation {
    fn hold_only(&mut self, wish: &Wish) {
        let (nano, tokens) = (wish.nano(wish.output), wish.input + wish.output);
        let mut state = lock(&self.meter.state);
        state.reserved_nano -= self.nano - nano;
        state.reserved_tokens -= self.tokens - tokens;
        drop(state);
        (self.nano, self.tokens, self.output) = (nano, tokens, wish.output);
        self.meter.settled.notify_waiters();
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut state = lock(&self.meter.state);
        state.reserved_nano -= self.nano;
        state.reserved_tokens -= self.tokens;
        drop(state);
        self.meter.settled.notify_waiters();
    }
}

/// How much of the price of a call was for reading.
pub(crate) fn share_of_reading(price: Option<Price>, usage: &Usage) -> f64 {
    let Some(price) = price else { return 0.0 };
    let of = |output| price_of(&price, usage.input, usage.cache_read, output) as f64;
    of(0) / of(usage.output).max(1.0)
}

/// What a call costs at the provider's price, in dollars.
pub(crate) fn at_price(price: Option<Price>, usage: &Usage) -> Option<f64> {
    Some(price_of(&price?, usage.input, usage.cache_read, usage.output) as f64 / 1e9)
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

    /// A call with so many tokens in, and an answer of 8,000 at most.
    fn wish(input: f64, output: f64, tokens: u64, cached: u64) -> Wish {
        let price = Some(Price { input, cached_input: input / 10.0, output });
        Wish {
            price,
            input: tokens,
            cached,
            output: 8_000,
            stands_in: false,
            surcharge: Surcharge::default(),
        }
    }

    fn reported(usd: f64) -> Option<Cost> {
        Some(Cost::reported(usd))
    }

    fn dollars_limit(usd: f64) -> Limits {
        Limits { usd: Some(usd), ..Limits::default() }
    }

    /// Credits of a plan pay 3.33 times the provider's price. Calls that all take the most they may end below the limit.
    #[tokio::test]
    async fn a_limit_holds_for_what_leaves_the_account() {
        let surcharge = Surcharge { times: 10.0 / 3.0 };
        for (limit, tokens) in [(0.10, 3_000), (1.0, 20_000), (1.0, 0), (0.04, 0)] {
            let meter = Meter::new(dollars_limit(limit), Spent::default());
            let mut calls = 0;
            loop {
                let wish = Wish { output: 32_000, surcharge, ..wish(1.0, 5.0, tokens, 0) };
                let Ok(reservation) = meter.reserve(&wish).await else { break };
                let at_price = price_of(&wish.price.unwrap(), tokens, 0, reservation.output) as f64 / 1e9;
                let cost = at_price * surcharge.times;
                reservation.settle(Usage::default(), reported(cost), None);
                calls += 1;
            }
            let spent = meter.spent().usd;
            assert!(calls > 0 && spent <= limit + 1e-8, "{calls} calls for {spent} of {limit}");
        }
    }

    /// MODEL-257
    #[tokio::test]
    async fn a_call_that_can_not_fit_is_not_made() {
        let meter = Meter::new(dollars_limit(1.0), Spent { usd: 0.69, ..Spent::default() });
        let error = meter.reserve(&wish(3.0, 15.0, 190_000, 0)).await.err().unwrap();
        assert_eq!(
            error,
            "The limit of $1.00 is reached: $0.69 is spent, and the next call costs at least $0.60."
        );
        assert!(meter.reserve(&wish(3.0, 15.0, 190_000, 180_000)).await.is_ok(), "cached tokens are cheaper");
    }

    #[tokio::test]
    async fn a_stand_in_that_is_too_dear_leaves_room_for_the_model_that_was_asked() {
        let meter = Meter::new(dollars_limit(1.0), Spent { usd: 0.69, ..Spent::default() });
        let dear = wish(3.0, 15.0, 190_000, 0);
        assert!(meter.reserve(&Wish { stands_in: true, ..dear }).await.is_err());
        assert!(!meter.is_at_limit());
        assert!(meter.reserve(&wish(0.3, 1.5, 190_000, 0)).await.is_ok());
        assert!(meter.reserve(&dear).await.is_err());
        assert!(meter.is_at_limit());
    }

    /// An answer never costs more than what is left, whoever else is at work.
    #[tokio::test]
    async fn a_call_gets_the_answer_that_the_rest_pays_for() {
        // Reading is free, and a million tokens of answer cost $10.
        let long = |output| Wish { output, ..wish(0.0, 10.0, 5_000, 0) };
        let meter = Meter::new(dollars_limit(1.0), Spent { usd: 0.97, ..Spent::default() });
        let part = meter.reserve(&long(8_000)).await.unwrap();
        assert_eq!(part.output, 3_000);
        let beside = tokio::time::timeout(Duration::from_millis(20), meter.reserve(&long(8_000))).await;
        assert!(beside.is_err(), "it waits for what the first one leaves");
        part.settle(Usage::default(), reported(0.011), None);
        let error = meter.reserve(&long(8_000)).await.err().unwrap();
        assert!(error.contains("$0.98 is spent, and the next call costs at least $0.02"), "{error}");
        assert_eq!(meter.reserve(&long(1_500)).await.unwrap().output, 1_500, "a model with short answers");

        let meter = Meter::new(dollars_limit(1.0), Spent::default());
        let first = meter.reserve(&long(128_000)).await.unwrap();
        let second = meter.reserve(&long(128_000)).await.unwrap();
        let third = meter.reserve(&long(128_000)).await.unwrap();
        assert_eq!([first.output, second.output, third.output], [50_000, 32_000, 18_000]);
        let fourth = tokio::time::timeout(Duration::from_millis(20), meter.reserve(&long(128_000))).await;
        assert!(fourth.is_err());
    }

    /// Nothing by nothing is no number, and as a whole one it is 0.
    #[tokio::test]
    async fn an_answer_that_costs_nothing_has_no_end() {
        let free = Wish { output: 128_000, ..wish(0.0, 0.0, 5_000, 0) };
        let used_up = Meter::new(dollars_limit(1.0), Spent { usd: 1.0, ..Spent::default() });
        assert_eq!(used_up.reserve(&free).await.unwrap().output, 128_000);
        let held = Meter::new(dollars_limit(1.0), Spent { usd: 0.4, ..Spent::default() });
        let _least = held.reserve(&wish(3.0, 15.0, 190_000, 0)).await.unwrap();
        assert_eq!(lock(&held.state).reserved_nano, 600_000_000, "a call that runs holds all the rest");
        assert_eq!(held.reserve(&free).await.unwrap().output, 128_000);
    }

    /// The same for tokens: what is read counts, and what others may still use.
    #[tokio::test]
    async fn a_limit_in_tokens_is_kept_too() {
        let limits = Limits { tokens: Some(20_000), ..Limits::default() };
        let used = Usage { input: 4_000, output: 1_000, ..Usage::default() };
        let meter = Meter::new(limits, Spent { usage: used, ..Spent::default() });
        let first = meter.reserve(&wish(1.0, 1.0, 5_000, 0)).await.unwrap();
        assert_eq!(first.output, 8_000);
        let beside =
            tokio::time::timeout(Duration::from_millis(20), meter.reserve(&wish(1.0, 1.0, 5_000, 0))).await;
        assert!(beside.is_err());
        first.settle(Usage { input: 5_000, output: 2_000, ..Usage::default() }, None, None);
        assert_eq!(meter.reserve(&wish(1.0, 1.0, 5_000, 0)).await.unwrap().output, 3_000);
        let error = meter.reserve(&wish(1.0, 1.0, 7_000, 0)).await.err().unwrap();
        assert_eq!(
            error,
            "The limit of 20000 tokens is reached: 12000 were used, and the next call needs at least 9000."
        );
    }

    /// MODEL-258, AGENT-182
    #[tokio::test]
    async fn parallel_agents_never_pass_the_limit_together() {
        let meter = Meter::new(dollars_limit(5.0), Spent { usd: 4.0, ..Spent::default() });
        let mut agents = tokio::task::JoinSet::new();
        for _ in 0..40 {
            let meter = Arc::clone(&meter);
            agents.spawn(async move {
                let Ok(reservation) = meter.reserve(&wish(3.0, 15.0, 90_000, 0)).await else { return false };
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
        let call = wish(3.0, 15.0, 90_000, 0);
        let first = agent.reserve(call, &|_| {}).await.unwrap();
        let second = agent.reserve(call, &|_| {});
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
        let refused = agent.reserve(call, &|_| {}).await.err().unwrap();
        assert!(refused.starts_with("The limit of $0.10 is reached"), "{refused}");
    }

    /// Another session may be just about to end its call, so the till is asked again.
    #[tokio::test]
    async fn the_till_of_the_computer_has_the_last_word() {
        struct Drawer(Mutex<(Vec<&'static str>, Vec<Option<f64>>)>);
        struct Note(Arc<Drawer>);
        struct Shop(Arc<Drawer>);
        impl Till for Shop {
            fn set_aside(&self, least_usd: Option<f64>, takes: &dyn Fn(f64) -> f64) -> Room {
                assert_eq!((least_usd, takes(f64::INFINITY)), (Some(0.6), 0.69));
                match lock(&self.0.0).0.pop() {
                    Some("wait") => Room::Wait("Only $0.40 is left".into()),
                    Some("no") => Room::No("closed until tomorrow".into()),
                    _ => Room::Yes(Box::new(Note(Arc::clone(&self.0)))),
                }
            }
        }
        impl FromTill for Note {
            fn usd(&self) -> Option<f64> {
                Some(0.645)
            }
            fn settle(self: Box<Self>, cost_usd: Option<f64>) -> Vec<String> {
                lock(&self.0.0).1.push(cost_usd);
                vec!["nearly".into()]
            }
        }
        let drawer = Arc::new(Drawer(Mutex::new((vec!["no", "yes", "wait"], Vec::new()))));
        let told = Mutex::new(Vec::new());
        let tell = |why| lock(&told).push(why);
        let session = Meter::new(Limits::default(), Spent::default());
        let agent = Purses::of_session(&session, Some(Arc::new(Shop(Arc::clone(&drawer))))).within(None);
        let aside = agent.reserve(wish(3.0, 15.0, 190_000, 0), &tell).await.unwrap();
        assert_eq!(aside.most_output, Some(5_000), "what the till gave pays for that");
        assert_eq!(lock(&session.state).reserved_nano, 645_000_000);
        assert_eq!(
            aside.settle(Usage::default(), reported(0.3), None),
            (reported(0.3), vec!["nearly".into()])
        );
        assert_eq!(
            agent.reserve(wish(3.0, 15.0, 190_000, 0), &tell).await.err().unwrap(),
            "closed until tomorrow"
        );
        assert_eq!(lock(&drawer.0).1, [Some(0.3)]);
        assert_eq!(lock(&session.state).reserved_nano, 0, "what was set aside here is given back");
        assert!(lock(&told).is_empty(), "a moment is nothing to speak of");
        lock(&drawer.0).0.extend(["yes"].into_iter().chain(["wait"; 7]));
        assert!(agent.reserve(wish(3.0, 15.0, 190_000, 0), &tell).await.is_ok());
        assert_eq!(*lock(&told), [Some("Only $0.40 is left".to_owned()), None], "once, and that it goes on");
    }

    /// MODEL-269
    #[tokio::test]
    async fn small_sums_add_up_exactly() {
        let meter = Meter::new(Limits::default(), Spent::default());
        for _ in 0..10_000 {
            let reservation = meter.reserve(&wish(1.0, 1.0, 10, 0)).await.unwrap();
            reservation.settle(Usage::default(), reported(0.000_123), None);
        }
        assert_eq!(meter.spent().usd, 1.23);
        assert_eq!(in_words(4_900_000), "$0.0049");
        assert_eq!(in_words(3), "$0.0001");
    }

    /// MODEL-183, MODEL-267
    #[tokio::test]
    async fn an_unknown_price_is_said_and_never_zero() {
        let unknown = Wish { price: None, ..wish(0.0, 0.0, 10, 0) };
        let free_run = Meter::new(Limits::default(), Spent::default());
        let reservation = free_run.reserve(&unknown).await.unwrap();
        assert_eq!(reservation.settle(Usage { input: 10, ..Usage::default() }, None, None), None);
        assert!(free_run.spent().incomplete);
        let limited = Meter::new(dollars_limit(1.0), Spent::default());
        assert!(limited.reserve(&unknown).await.err().unwrap().contains("no known price"));
    }

    #[tokio::test]
    async fn a_dropped_call_gives_its_money_back() {
        let meter = Meter::new(dollars_limit(1.0), Spent::default());
        let first = meter.reserve(&wish(3.0, 0.0, 300_000, 0)).await.unwrap();
        let second =
            tokio::time::timeout(Duration::from_millis(20), meter.reserve(&wish(3.0, 0.0, 300_000, 0))).await;
        assert!(second.is_err(), "the second call waits for the first");
        drop(first);
        assert!(meter.reserve(&wish(3.0, 0.0, 300_000, 0)).await.is_ok());
    }
}
