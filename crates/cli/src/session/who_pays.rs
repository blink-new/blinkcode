//! What leaves a Blink account for a call. The AI balance pays the provider's price. The credits of a plan pay more, and
//! they take over when the balance is empty. So whoever sets money aside for a call has to know who pays.

use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_account::{Account, Environment, Hosts};
use blinkcode_engine::Surcharge;
use blinkcode_net::Net;
use blinkcode_protocol::{Cost, Secret};
use tokio::{sync::OnceCell, time::timeout};

/// What a credit counts in dollars, until an answer says it. The company can change it.
const CREDIT_USD: f64 = 0.25;
/// Credits pay so many times the provider's price, and so many of them for the smallest call.
const TIMES: f64 = 10.0 / 3.0;
const LEAST_CREDITS: f64 = 0.1;
/// An answer that took so many credits says what the rate is now. Of a smaller one it says how credits are rounded.
const TELLING: f64 = 1.0;
/// Whatever an answer says: with more than this no limit would let a call through.
const MOST_TIMES: f64 = 10.0;
/// The first call waits so long for the account.
const LONGEST: Duration = Duration::from_secs(3);

pub struct WhoPays {
    account: Option<Account>,
    asked: OnceCell<()>,
    known: Mutex<Known>,
}

struct Known {
    /// What is left in dollars, as far as this session knows. `None` when the account didn't say.
    balance: Option<f64>,
    credits: f64,
    /// Credits paid for the last call.
    by_credits: bool,
    credit_usd: f64,
    times: f64,
}

impl WhoPays {
    pub fn new(net: &Net) -> Self {
        let hosts = Hosts::from_environment(&Environment::of_this_process()).ok();
        let known =
            Known { balance: None, credits: 0.0, by_credits: false, credit_usd: CREDIT_USD, times: TIMES };
        Self {
            account: hosts.map(|hosts| Account::new(net.clone(), hosts)),
            asked: OnceCell::new(),
            known: Mutex::new(known),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the account what is left, once. Without an answer the first call says who pays.
    pub async fn look(&self, key: Option<Secret>) {
        let ask = async {
            let (Some(account), Some(key)) = (&self.account, key) else { return };
            if let Ok(Ok(left)) = timeout(LONGEST, account.credits(&key)).await {
                let mut known = self.known();
                (known.balance, known.credits) = (Some(left.balance.0), left.plan_credits.0);
            }
        };
        self.asked.get_or_init(|| ask).await;
    }

    /// For a call that costs `usd` at most at the provider's price.
    pub fn surcharge(&self, usd: f64) -> Surcharge {
        let known = self.known();
        let may_take_over = known.credits >= 1.0 && known.balance.is_some_and(|balance| balance < usd);
        if !known.by_credits && !may_take_over {
            return Surcharge::default();
        }
        Surcharge { times: known.times, least: LEAST_CREDITS * known.credit_usd }
    }

    pub fn learn(&self, cost: &Cost, at_price: Option<f64>) {
        let mut known = self.known();
        known.by_credits = cost.paid.is_some();
        let Some(paid) = cost.paid else {
            known.balance = known.balance.map(|balance| balance - cost.usd);
            return;
        };
        known.credits = (known.credits - paid.credits).max(0.0);
        if !paid.whole || paid.credits <= 0.0 {
            return;
        }
        known.credit_usd = cost.usd / paid.credits;
        if let Some(at_price) = at_price.filter(|usd| paid.credits >= TELLING && *usd > 0.0) {
            // What is in a cache or not makes our own number a guess, so it only ever gets more careful.
            known.times = known.times.max(cost.usd / at_price).min(MOST_TIMES);
        }
    }
}

#[cfg(test)]
mod tests {
    use blinkcode_protocol::PaidInCredits;

    use super::*;

    fn with(balance: Option<f64>, credits: f64) -> WhoPays {
        let who = WhoPays::new(&Net::new(blinkcode_net::Settings::default()));
        let mut known = who.known();
        (known.balance, known.credits) = (balance, credits);
        drop(known);
        who
    }

    fn by_credits(usd: f64, credits: f64) -> Cost {
        Cost { paid: Some(PaidInCredits { credits, whole: true }), ..Cost::reported(usd) }
    }

    #[test]
    fn credits_take_more_as_soon_as_they_may_pay() {
        let usual = Surcharge::default();
        assert_eq!(with(Some(20.0), 100.0).surcharge(0.5), usual, "the balance pays");
        assert_eq!(with(None, 0.0).surcharge(0.5), usual, "nobody knows yet");
        assert_eq!(with(Some(0.2), 0.0).surcharge(0.5), usual, "there is nothing that could take over");
        let careful = Surcharge { times: TIMES, least: 0.025 };
        assert_eq!(with(Some(0.2), 100.0).surcharge(0.5), careful, "they may take over in this call");
        let who = with(Some(1.0), 100.0);
        assert_eq!(who.surcharge(0.5), usual);
        who.learn(&Cost::reported(0.7), Some(0.7));
        assert_eq!(who.surcharge(0.5), careful, "0.3 are left");
        who.learn(&Cost::reported(0.1), Some(0.1));
        // Somebody has filled it up.
        who.known().balance = Some(50.0);
        assert_eq!(who.surcharge(0.5), usual);
    }

    /// As the gateway has said it: 0.1 credits are $0.025. That can change, and then the answers say so.
    #[test]
    fn the_rate_is_the_one_of_the_answers() {
        let who = with(None, 0.0);
        who.learn(&by_credits(0.025, 0.1), Some(0.000_4));
        assert_eq!(
            who.surcharge(0.5),
            Surcharge { times: TIMES, least: 0.025 },
            "a small call tells no rate"
        );
        who.learn(&by_credits(1.0, 2.0), Some(0.2));
        let dearer = who.surcharge(0.5);
        assert!((dearer.times - 5.0).abs() < 1e-9 && (dearer.least - 0.05).abs() < 1e-9, "{dearer:?}");
        who.learn(&Cost::reported(0.1), Some(0.1));
        assert_eq!(who.surcharge(0.5), Surcharge::default(), "the balance pays again");
    }
}
