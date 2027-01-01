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

/// What the account says. Each part is there only when it did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Account {
    /// Such as `Max`.
    pub plan: Option<String>,
    pub allowance: Option<Allowance>,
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

/// The credits of this period.
#[derive(Debug, Clone, PartialEq)]
pub struct Allowance {
    pub limit: f64,
    pub used: f64,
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
    pub week: Option<Option<Week>>,
    pub has_details: bool,
    /// Somebody wants to add money. Where no browser opens, the address has to be there to read.
    pub has_address: bool,
}

impl Usage {
    pub fn learn(&mut self, news: News) {
        match news {
            News::Payer(payer) => self.payer = Some(payer),
            News::Account(account) => (self.account, self.is_offline) = (Some(account), false),
            News::Offline => (self.account, self.is_offline) = (Some(None), true),
            News::Week(week) => self.week = Some(week),
        }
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
    pub has_details: bool,
}
