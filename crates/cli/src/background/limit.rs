//! What a session that nobody watches may spend when the person gave it no limit.

use crate::session::Left;

/// Never more than this, whoever pays.
const MOST_USD: f64 = 10.0;
/// When the account doesn't say what is left.
const UNKNOWN_USD: f64 = 3.0;

/// A limit of ours. What it is in dollars follows what a credit counts, and never gets more than it was at the start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ours {
    most_usd: f64,
    /// Of the AI balance, which pays first.
    dollars: f64,
    /// Of the credits of a plan, which take over after that.
    credits: f64,
}

impl Ours {
    pub fn with_a_key_of_their_own() -> Self {
        Self { most_usd: MOST_USD, dollars: MOST_USD, credits: 0.0 }
    }

    /// The balance and half of the credits. A whole month of a small plan can be less than [`MOST_USD`].
    pub fn of(left: Option<Left>) -> Self {
        let unknown = Self { most_usd: UNKNOWN_USD, dollars: UNKNOWN_USD, credits: 0.0 };
        let Some(Left { balance, credits, credit_usd }) = left else { return unknown };
        let dollars = balance.clamp(0.0, MOST_USD);
        let credits = (credits / 2.0).min((MOST_USD - dollars) / credit_usd).max(0.0);
        let most_usd = dollars + credits * credit_usd;
        // With nothing left the account refuses the first request and says why.
        if most_usd > 0.0 { Self { most_usd, dollars, credits } } else { unknown }
    }

    pub fn usd(&self, credit_usd: f64) -> f64 {
        (self.dollars + self.credits * credit_usd).min(self.most_usd)
    }

    /// When credits alone pay.
    pub fn in_credits(&self) -> Option<f64> {
        (self.dollars <= 0.0).then_some(self.credits)
    }
}

/// `1,250`, and `2.5` of a few.
pub fn count(credits: f64) -> String {
    if credits >= 10.0 || credits.fract() == 0.0 {
        return blinkcode_tui::thousands(credits as u64);
    }
    format!("{credits:.1}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(balance: f64, credits: f64) -> Ours {
        Ours::of(Some(Left { balance, credits, credit_usd: 0.25 }))
    }

    #[test]
    fn it_is_half_of_what_a_plan_has_left_and_ten_dollars_at_most() {
        for (balance, credits, usd, in_credits) in [
            (0.0, 120.0, 10.0, Some(40.0)),
            (0.0, 50.0, 6.25, Some(25.0)),
            (-0.2, 50.0, 6.25, Some(25.0)),
            (20.0, 120.0, 10.0, None),
            (1.0, 10.0, 2.25, None),
            (2.0, 0.0, 2.0, None),
            (0.0, 0.0, UNKNOWN_USD, None),
        ] {
            let ours = of(balance, credits);
            assert_eq!((ours.usd(0.25), ours.in_credits()), (usd, in_credits), "{balance} and {credits}");
        }
        assert_eq!(Ours::of(None).usd(0.25), 3.0);
    }

    /// The company can change what a credit counts. Half of them was said, and so many dollars.
    #[test]
    fn it_follows_what_a_credit_counts_and_never_grows() {
        let ours = of(0.0, 50.0);
        assert_eq!((ours.usd(0.1), ours.usd(0.5)), (2.5, 6.25));
        assert_eq!((count(1_250.0), count(2.5), count(2.0)), ("1,250".into(), "2.5".into(), "2".into()));
    }
}
