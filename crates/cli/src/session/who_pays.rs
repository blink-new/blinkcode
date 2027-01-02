//! What leaves a Blink account for a call. The AI balance pays the provider's price. The credits of a plan pay more, and
//! they take over when the balance is empty. So whoever sets money aside for a call has to know who pays.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_account::{Account, Environment, Hosts};
use blinkcode_engine::{Claim, Surcharge};
use blinkcode_models::Client;
use blinkcode_net::Net;
use blinkcode_protocol::Cost;
use tokio::{
    sync::{Mutex as Turn, Notify},
    time::timeout,
};

/// What a credit counts in dollars, until an answer says it. The company can change it.
const CREDIT_USD: f64 = 0.25;
/// Credits pay so many times the provider's price. Text has no smallest amount, and a session asks for nothing else.
const TIMES: f64 = 10.0 / 3.0;
/// An answer that took so many credits says what the rate is now. Of a smaller one it says how credits are rounded.
const TELLING: f64 = 1.0;
/// To show a price an answer of so many is enough. Text takes exactly what it costs.
const SHOWING: f64 = 0.01;
/// Whatever an answer says: with more than this no limit would let a call through.
const MOST_TIMES: f64 = 10.0;
/// The first call waits so long for the account.
const LONGEST: Duration = Duration::from_secs(3);

/// With less than this in the balance, and no credit, nothing is asked beside the work.
const LAST_USD: f64 = 0.05;

pub struct WhoPays {
    account: Option<Account>,
    /// Many agents ask the account once.
    asking: Turn<()>,
    known: Arc<Mutex<Known>>,
    /// Rings when another account pays.
    changed: Notify,
}

struct Known {
    /// How often another account came. What was asked of the one before doesn't count any more.
    account: u64,
    is_asked: bool,
    /// What is left in dollars, as far as this session knows. `None` when the account didn't say.
    balance: Option<f64>,
    credits: f64,
    /// What the calls that are on their way cost at most, at the provider's price.
    on_the_way: f64,
    /// Credits paid for the last call.
    by_credits: bool,
    credit_usd: f64,
    times: f64,
    /// What the last answer that was paid by credits says about `times`.
    last_times: Option<f64>,
    /// An answer has said who paid.
    is_told: bool,
    /// What the account has said about itself, for the time before the first answer.
    at_start: Option<Left>,
}

/// What an account had left when the session began: dollars, and credits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Left {
    pub balance: f64,
    pub credits: f64,
}

/// The part of the balance that one call counts on.
struct Held {
    known: Arc<Mutex<Known>>,
    usd: f64,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.known.lock().unwrap_or_else(PoisonError::into_inner).on_the_way -= self.usd;
    }
}

impl Known {
    fn of_account(account: u64) -> Self {
        Self {
            account,
            is_asked: false,
            balance: None,
            credits: 0.0,
            on_the_way: 0.0,
            by_credits: false,
            credit_usd: CREDIT_USD,
            times: TIMES,
            last_times: None,
            is_told: false,
            at_start: None,
        }
    }
}

impl WhoPays {
    pub fn new(net: &Net) -> Self {
        let hosts = Hosts::from_environment(&Environment::of_this_process()).ok();
        let known = Known::of_account(0);
        Self {
            account: hosts.map(|hosts| Account::new(net.clone(), hosts)),
            asking: Turn::default(),
            known: Arc::new(Mutex::new(known)),
            changed: Notify::new(),
        }
    }

    /// Somebody has signed in, so nothing that was learned about the one who paid before counts. Calls that are on
    /// their way still hold their part.
    pub fn another_account(&self) {
        let mut known = self.known();
        let on_the_way = known.on_the_way;
        *known = Known { on_the_way, ..Known::of_account(known.account + 1) };
        drop(known);
        self.changed.notify_one();
    }

    /// Waits until another account pays, also when that was a moment ago.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the account what is left, once. Without an answer the first call says who pays.
    pub async fn look(&self, client: &Client) {
        if self.known().is_asked {
            return;
        }
        let _turn = self.asking.lock().await;
        let Known { is_asked: false, account: who, .. } = *self.known() else { return };
        // One that a command prints is there only once somebody needs it. Without a key the call says what is wrong.
        let Ok(Some(key)) = client.key_to_send(false).await else { return };
        let Some(account) = &self.account else { return };
        let left = timeout(LONGEST, account.credits(&key)).await;
        let mut known = self.known();
        if known.account != who {
            return;
        }
        known.is_asked = true;
        if let Ok(Ok(left)) = left {
            (known.balance, known.credits) = (Some(left.balance.0), left.plan_credits.0);
        }
    }

    /// For a call that costs `usd` at most at the provider's price. The balance has to pay for it and for all that are
    /// on their way in this session, or credits may take over.
    pub fn claim(&self, usd: f64) -> Claim {
        let mut known = self.known();
        known.on_the_way += usd;
        let may_take_over = known.credits >= 1.0 && known.balance.is_some_and(|left| left < known.on_the_way);
        let surcharge = if known.by_credits || may_take_over {
            Surcharge { times: known.times }
        } else {
            Surcharge::default()
        };
        Claim { surcharge, held: Some(Box::new(Held { known: Arc::clone(&self.known), usd })) }
    }

    /// The account has said what is left, for everybody who wants to know who pays next.
    pub fn began_with(&self, left: Option<Left>) {
        self.known().at_start = left;
    }

    /// How many credits a dollar of a provider's price takes, when credits pay next. An answer says that best, and
    /// before the first one what was left at the start. Nothing here changes what a limit sets aside.
    pub fn credits_for_a_dollar(&self) -> Option<f64> {
        let known = self.known();
        let pays = match known.at_start {
            _ if known.is_told => known.by_credits,
            Some(left) => left.balance <= 0.0 && left.credits >= 1.0,
            None => false,
        };
        pays.then(|| known.last_times.unwrap_or(TIMES) / known.credit_usd)
    }

    /// What is left, as far as anybody knows, is for the work itself.
    pub fn is_empty(&self) -> bool {
        let known = self.known();
        let (balance, credits) = match (known.balance, known.at_start) {
            (Some(balance), _) => (balance, known.credits),
            (None, Some(left)) => (left.balance, left.credits),
            (None, None) => return false,
        };
        balance < LAST_USD && credits < 1.0
    }

    pub fn learn(&self, cost: &Cost, at_price: Option<f64>) {
        let mut known = self.known();
        known.is_told |= cost.reported || cost.paid.is_some();
        let Some(paid) = cost.paid else {
            known.balance = known.balance.map(|balance| balance - cost.usd);
            // Our own guess says nothing about who paid.
            known.by_credits &= !cost.reported;
            return;
        };
        known.by_credits = true;
        known.credits = (known.credits - paid.credits).max(0.0);
        if !paid.whole {
            known.balance = known.balance.map(|_| 0.0);
            return;
        }
        if paid.credits <= 0.0 {
            return;
        }
        known.credit_usd = cost.usd / paid.credits;
        let Some(at_price) = at_price.filter(|usd| *usd > 0.0) else { return };
        let times = cost.usd / at_price;
        if paid.credits >= SHOWING {
            known.last_times = Some(times);
        }
        if paid.credits >= TELLING {
            // What is in a cache or not makes our own number a guess, so it only ever gets more careful.
            known.times = known.times.max(times).min(MOST_TIMES);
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

    /// 4P14
    #[test]
    fn what_a_price_is_in_credits() {
        let who = with(None, 0.0);
        let with_left = |balance: f64, credits: f64| {
            who.began_with(Some(Left { balance, credits }));
            who.credits_for_a_dollar()
        };
        let usual = TIMES / CREDIT_USD;
        assert_eq!(who.credits_for_a_dollar(), None, "nobody knows yet");
        assert_eq!(with_left(5.0, 100.0), None, "the balance goes first");
        assert_eq!(with_left(0.0, 0.0), None, "there are none");
        assert_eq!(with_left(0.0, 100.0), Some(usual));
        // Next to nothing says nothing about the rate.
        who.learn(&by_credits(0.001, 0.004), Some(0.0001));
        assert_eq!(with_left(5.0, 100.0), Some(usual), "an answer knows better");
        who.learn(&by_credits(0.5, 2.0), Some(0.0625));
        assert_eq!(who.credits_for_a_dollar(), Some(32.0));
        who.learn(&by_credits(0.0625, 0.25), Some(0.03125));
        assert_eq!(who.credits_for_a_dollar(), Some(8.0), "a lower one counts as well, also of a small call");
        who.learn(&Cost::estimated(0.1), None);
        assert_eq!(who.credits_for_a_dollar(), Some(8.0), "our own guess says nothing");
        who.learn(&Cost::reported(0.1), None);
        assert_eq!(who.credits_for_a_dollar(), None, "somebody has added money");
    }

    #[test]
    fn credits_take_more_as_soon_as_they_may_pay() {
        let usual = Surcharge::default();
        assert_eq!(with(Some(20.0), 100.0).claim(0.5).surcharge, usual, "the balance pays");
        assert_eq!(with(None, 0.0).claim(0.5).surcharge, usual, "nobody knows yet");
        assert_eq!(with(Some(0.2), 0.0).claim(0.5).surcharge, usual, "there is nothing that could take over");
        let careful = Surcharge { times: TIMES };
        assert_eq!(with(Some(0.2), 100.0).claim(0.5).surcharge, careful, "they may take over in this call");
        let who = with(Some(1.0), 100.0);
        assert_eq!(who.claim(0.5).surcharge, usual);
        who.learn(&Cost::reported(0.7), Some(0.7));
        assert_eq!(who.claim(0.5).surcharge, careful, "0.3 are left");
        who.learn(&Cost::reported(0.1), Some(0.1));
        // Somebody has filled it up.
        who.known().balance = Some(50.0);
        assert_eq!(who.claim(0.5).surcharge, usual);
    }

    /// Five agents with $1 and calls of $0.50: the balance pays two of them, whoever comes first.
    #[test]
    fn calls_side_by_side_do_not_count_on_the_same_money() {
        let who = with(Some(1.0), 100.0);
        let mut claims: Vec<Claim> = (0..5).map(|_| who.claim(0.5)).collect();
        let usual = |claim: &Claim| claim.surcharge == Surcharge::default();
        assert_eq!(claims.iter().map(usual).collect::<Vec<_>>(), [true, true, false, false, false]);
        // One is counted and cost less than it might have.
        who.learn(&Cost::reported(0.1), Some(0.1));
        drop(claims.remove(0));
        assert!(!usual(&who.claim(0.5)), "four are on their way, and 0.9 are left");
        claims.clear();
        assert!(usual(&who.claim(0.5)));
        // One that was cut off without a bill. Ours is a guess, and says nothing about who paid.
        who.learn(&by_credits(0.025, 0.1), None);
        who.learn(&Cost::estimated(0.2), Some(0.2));
        assert!(!usual(&who.claim(0.1)), "credits paid for the last one that somebody has billed");
    }

    /// Nothing of the one who paid before counts, and calls that are on their way still do.
    #[test]
    fn another_account_begins_anew() {
        let who = with(Some(0.0), 100.0);
        who.began_with(Some(Left { balance: 0.0, credits: 100.0 }));
        who.learn(&by_credits(1.0, 2.0), Some(0.2));
        let on_its_way = who.claim(0.5);
        assert!(who.credits_for_a_dollar().is_some() && on_its_way.surcharge != Surcharge::default());
        who.another_account();
        assert_eq!(who.credits_for_a_dollar(), None);
        assert_eq!(who.claim(0.5).surcharge, Surcharge::default(), "nobody knows yet");
        assert!(!who.known().is_asked && who.known().on_the_way == 0.5);
        drop(on_its_way);
        assert_eq!(who.known().on_the_way, 0.0);
    }

    /// As the gateway has said it: 0.1 credits are $0.025. That can change, and then the answers say so.
    #[test]
    fn the_rate_is_the_one_of_the_answers() {
        let who = with(None, 0.0);
        who.learn(&by_credits(0.025, 0.1), Some(0.000_4));
        assert_eq!(who.claim(0.5).surcharge, Surcharge { times: TIMES }, "a small call tells no rate");
        who.learn(&by_credits(1.0, 2.0), Some(0.2));
        let dearer = who.claim(0.5).surcharge;
        assert!((dearer.times - 5.0).abs() < 1e-9, "{dearer:?}");
        who.learn(&Cost::reported(0.1), Some(0.1));
        assert_eq!(who.claim(0.5).surcharge, Surcharge::default(), "the balance pays again");
    }
}
