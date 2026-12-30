//! Fits the count of what this computer spends to what the engine asks for.

use std::sync::{Arc, Mutex, PoisonError};

use blinkcode_config::{Config, Period, Room as Found, SetAside, Spending, SpendingLimit};
use blinkcode_engine::{FromTill, Room, Till};

use super::{Draft, Ground};

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let desk = CashDesk::new(&ground.config, ground.cli.no_session_persistence);
    draft.parts.till = Some(Arc::new(desk));
}

/// Knows the limits as they are now: a higher one in the settings counts at the next call.
struct CashDesk(Arc<Inner>);

struct Inner {
    spending: Arc<Spending>,
    config: Mutex<Config>,
    /// The run shall leave no file. Its cost is written down only when a limit needs it.
    leaves_nothing: bool,
}

struct Money {
    desk: Arc<Inner>,
    /// `None` when nobody counts.
    aside: Option<SetAside>,
}

impl CashDesk {
    fn new(config: &Config, leaves_nothing: bool) -> Self {
        let spending = Spending::new(&config.paths().data);
        Self(Arc::new(Inner { spending, config: Mutex::new(config.clone()), leaves_nothing }))
    }
}

impl Inner {
    fn limits(&self) -> Vec<SpendingLimit> {
        let mut config = self.config.lock().unwrap_or_else(PoisonError::into_inner);
        // While the company's file can't be read, the limits from before hold.
        if let Ok(Some(new)) = config.reload() {
            *config = new;
        }
        config.spending_limits()
    }
}

impl Till for CashDesk {
    fn set_aside(&self, least_usd: Option<f64>) -> Room {
        let limits = self.0.limits();
        let money = |aside| Room::Yes(Box::new(Money { desk: Arc::clone(&self.0), aside }));
        if self.0.leaves_nothing && limits.is_empty() {
            return money(None);
        }
        match self.0.spending.set_aside(&limits, least_usd) {
            Found::Yes(aside) => money(Some(aside)),
            Found::Wait => Room::Wait,
            Found::No(why) => Room::No(why),
        }
    }
}

impl FromTill for Money {
    fn settle(self: Box<Self>, cost_usd: Option<f64>) -> Vec<String> {
        self.aside.map(|aside| aside.settle(&self.desk.limits(), cost_usd)).unwrap_or_default()
    }
}

/// What this computer spent, and of how much, on one line.
pub fn in_words(config: &Config) -> String {
    let spent = match Spending::new(&config.paths().data).totals() {
        Ok(spent) => spent,
        Err(why) => return why.to_string(),
    };
    let limits = config.spending_limits();
    let part = |period: Period, usd: f64, when: &str| {
        let limit = limits.iter().find(|limit| limit.period == period);
        let of = limit.map(|limit| format!(" of ${:.2}", limit.usd)).unwrap_or_default();
        format!("${usd:.2}{of} {when}")
    };
    let mut said =
        [part(Period::Day, spent.today_usd, "today"), part(Period::Month, spent.month_usd, "this month")]
            .join(", ");
    if spent.uncounted > 0 {
        said.push_str(&format!(", and {} calls whose price nobody knows", spent.uncounted));
    }
    said
}
