//! Fits the count of what this computer spends to what the engine asks for.

use std::sync::Arc;

use blinkcode_config::{Config, Period, Room as Found, SetAside, Spending, SpendingLimit};
use blinkcode_engine::{FromTill, Room, Till};

use super::{Draft, Ground, Live};

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    draft.parts.till = Some(Arc::new(CashDesk(Arc::new(Inner {
        spending: Spending::new(&ground.config.paths().data),
        live: Arc::clone(&ground.live),
        leaves_nothing: ground.cli.no_session_persistence,
    }))));
}

/// Knows the limits as they are now: a higher one in the settings counts at the next call.
struct CashDesk(Arc<Inner>);

struct Inner {
    spending: Arc<Spending>,
    live: Arc<Live>,
    /// The run shall leave no file. Its cost is written down only when a limit needs it.
    leaves_nothing: bool,
}

struct Money {
    desk: Arc<Inner>,
    /// `None` when nobody counts.
    aside: Option<SetAside>,
}

impl Inner {
    fn limits(&self) -> Vec<SpendingLimit> {
        self.live.now().spending_limits()
    }
}

impl Till for CashDesk {
    fn set_aside(&self, least_usd: Option<f64>, takes: &dyn Fn(f64) -> f64) -> Room {
        let limits = self.0.limits();
        let money = |aside| Room::Yes(Box::new(Money { desk: Arc::clone(&self.0), aside }));
        if self.0.leaves_nothing && limits.is_empty() {
            return money(None);
        }
        match self.0.spending.set_aside(&limits, least_usd, takes) {
            Found::Yes(aside) => money(Some(aside)),
            Found::Wait(why) => Room::Wait(why),
            Found::No(why) => Room::No(why),
        }
    }
}

impl FromTill for Money {
    fn usd(&self) -> Option<f64> {
        self.aside.as_ref()?.usd
    }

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
        said.push_str(&format!(", plus {} calls with unknown prices", spent.uncounted));
    }
    said + ", on this computer"
}
