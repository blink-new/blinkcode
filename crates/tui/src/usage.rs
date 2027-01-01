//! What `/usage` and `/status` know. The screen shows what it has at once; the rest comes when somebody has
//! asked the account and read the session files.

use crate::format::Receivers;

/// One piece of news for the page that is open.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    Payer(Payer),
    /// `None` when the account didn't answer.
    Account(Option<Account>),
    /// It couldn't be asked, because this computer has no network.
    Offline,
    /// What was known the last time, for a page that opened before the session was there.
    Known {
        account: Account,
        at: u64,
    },
    /// `None` when there is nothing to tell.
    Week(Option<Week>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payer {
    Blink,
    /// Blink, with a key that only runs models. It may not ask for the plan or the balance.
    BlinkKey,
    /// Somebody else, by name: an own key, or a server on this computer.
    Other(String),
}

/// What was known the last time, so that the page has numbers in its first frame. Of the account that is signed in now,
/// and never of another one.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub payer: Payer,
    pub account: Option<Account>,
    pub week: Option<Week>,
    /// When the account said it, in milliseconds since 1970.
    pub at: u64,
}

/// What the account says. Each part is there only when it did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Account {
    /// It has said everything. Before that a part that is missing says nothing yet.
    pub is_whole: bool,
    /// Such as `Max`.
    pub plan: Option<String>,
    pub allowance: Option<Allowance>,
    /// When the account said that, in milliseconds since 1970, if it hasn't answered this question just now.
    pub plan_at: Option<u64>,
    /// Everything that can be spent, extra credits included.
    pub credits_left: Option<f64>,
    /// What is left beside the allowance.
    pub extra: Option<f64>,
    /// Dollars.
    pub balance: Option<f64>,
    pub key: Option<KeyLimit>,
    /// With this key, in dollars: today, this week, this month.
    pub spent: Option<[f64; 3]>,
    /// Where money is added.
    pub page: Option<String>,
    /// Who pays, by name.
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
    Month,
}

/// The credits of this period.
#[derive(Debug, Clone, PartialEq)]
pub struct Allowance {
    pub limit: f64,
    pub used: f64,
    /// How long they have to last, when somebody knows.
    pub period: Option<Period>,
    /// Such as `Jan 14`. Without it nobody knows whether they will be new.
    pub new_on: Option<String>,
}

/// What an owner allows this key, in dollars.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyLimit {
    pub limit: f64,
    pub left: f64,
    pub new_on: Option<String>,
}

/// What was spent on this computer in the last days, today last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Week {
    /// Such as `Mon`, with a number to compare it with the others.
    pub days: Vec<(String, f64)>,
    pub spent: Receivers,
    /// The models used most, with their share of all.
    pub models: Vec<(String, f64)>,
}

/// The page while it is open.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    pub payer: Option<Payer>,
    /// The outer one is `None` as long as the account hasn't answered.
    pub account: Option<Option<Account>>,
    pub is_offline: bool,
    /// When the account said these numbers, in milliseconds since 1970.
    pub said_at: Option<u64>,
    /// It is asked now.
    pub is_asking: bool,
    /// It was asked and didn't answer. Earlier numbers stay.
    pub has_failed: bool,
    pub week: Option<Option<Week>>,
    pub has_details: bool,
    /// Somebody wants to add money. Where no browser opens, the address has to be there to read.
    pub has_address: bool,
}

impl Usage {
    pub fn learn(&mut self, news: News, now: u64) {
        match news {
            News::Payer(payer) => self.payer = Some(payer),
            News::Known { account, at } => {
                if self.account.is_none() {
                    (self.account, self.said_at) = (Some(Some(account)), Some(at));
                }
            }
            News::Account(Some(account)) => {
                if account.is_whole {
                    (self.said_at, self.is_asking) = (Some(now), false);
                }
                (self.account, self.is_offline, self.has_failed) = (Some(Some(account)), false, false);
            }
            News::Account(None) | News::Offline => {
                (self.is_offline, self.has_failed, self.is_asking) = (news == News::Offline, true, false);
                // Numbers with their age say more than that there are none.
                if self.known_account().is_none() {
                    self.account = Some(None);
                }
            }
            News::Week(week) => self.week = Some(week),
        }
    }

    /// What was known the last time, until something newer is there.
    pub fn knew(&mut self, known: Known) {
        self.payer = Some(known.payer);
        if let Some(account) = known.account {
            (self.account, self.said_at) = (Some(Some(account)), Some(known.at));
        }
        if let Some(week) = known.week {
            self.week = Some(Some(week));
        }
    }

    /// How old the numbers of the plan are, from a minute on. Nobody has to know it before. They can be older than the
    /// others, when only that question had no answer.
    pub fn age(&self, now: u64) -> Option<u64> {
        let at = self.known_account()?.plan_at.or(self.said_at);
        at.map(|at| now.saturating_sub(at)).filter(|age| *age >= 60_000)
    }

    /// Asking again can change something.
    pub fn may_ask_again(&self, now: u64) -> bool {
        !self.is_asking && (self.has_failed || self.age(now).is_some())
    }

    pub fn known_account(&self) -> Option<&Account> {
        self.account.as_ref()?.as_ref()
    }
}

/// The page of `/status` while it is open.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    /// Names and values from outside the screen, once they are there.
    pub more: Option<Vec<(String, String)>>,
    /// Who pays, once the account has said it.
    pub workspace: Option<String>,
}
