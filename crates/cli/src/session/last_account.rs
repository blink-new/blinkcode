//! What the account said last. The page of `/usage` has it in its first frame, and the next start of the program knows it
//! before anybody was asked. One file for each workspace; no key is in it, and nothing that belongs to one key alone.

use std::{io::Write, path::PathBuf, time::UNIX_EPOCH};

use blinkcode_account::{Credits, Every, KeyInfo, Plan};
use blinkcode_config::Paths;
use blinkcode_tui::usage::{Account, Allowance, KeyLimit, Period};
use jiff::{Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    /// In milliseconds since 1970.
    at: u64,
    /// Which of the three questions it has answered: for the plan, for what is left, and for the key.
    answered: [bool; 3],
    /// As it is sold: `Max 30,000`.
    plan: Option<String>,
    /// What the key says of it, such as `max`, for a service that doesn't know the question for the plan.
    plan_of_key: Option<String>,
    /// What can be spent, and what is used of it.
    allowance: Option<(f64, f64)>,
    has_weeks: Option<bool>,
    /// As the service writes it.
    new_at: Option<String>,
    credits_left: Option<f64>,
    extra: Option<f64>,
    balance: Option<f64>,
    /// The name of the workspace.
    pub name: Option<String>,
    #[serde(skip)]
    of_key: OfKey,
}

/// Another key of the same workspace has other numbers, so these are only kept in memory.
#[derive(Debug, Clone, Default, PartialEq)]
struct OfKey {
    limit: Option<(f64, f64)>,
    new_at: Option<String>,
    spent: Option<[f64; 3]>,
}

fn now() -> u64 {
    UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64)
}

/// `Jan 14`, on this computer's clock.
fn day(time: &str) -> Option<String> {
    let time: Timestamp = time.parse().ok()?;
    Some(time.to_zoned_datetime(TimeZone::system()).strftime("%b %-d").to_string())
}

/// `Max`: `GET /key` writes the name of a plan small.
pub fn with_capital(plan: &str) -> String {
    let mut letters = plan.chars();
    letters.next().map_or_else(String::new, |first| format!("{}{}", first.to_uppercase(), letters.as_str()))
}

/// Only a name that can't lead anywhere else.
fn file(workspace: &str) -> Option<PathBuf> {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-';
    let is_usable = !workspace.is_empty() && workspace.len() <= 64 && workspace.chars().all(is_plain);
    let paths = Paths::from_env().ok().filter(|_| is_usable)?;
    Some(paths.data.join("cache").join(format!("account-{workspace}.json")))
}

/// Somebody signs out, so nothing of theirs stays.
pub fn forget(workspace: &str) {
    file(workspace).and_then(|file| std::fs::remove_file(file).ok());
}

impl Said {
    /// What this workspace said last, on this computer.
    pub fn read(workspace: Option<&str>) -> Option<Self> {
        let said: Self = serde_json::from_slice(&std::fs::read(file(workspace?)?).ok()?).ok()?;
        Some(said.still_true(now()))
    }

    /// Nobody misses it when it can't be written.
    pub fn keep(&self, workspace: Option<&str>) {
        let write = || {
            let file = file(workspace?)?;
            let folder = file.parent()?;
            std::fs::create_dir_all(folder).ok()?;
            // For this person alone, as every file of this kind.
            let mut new = tempfile::NamedTempFile::new_in(folder).ok()?;
            new.write_all(&serde_json::to_vec(self).ok()?).ok()?;
            new.persist(file).ok()
        };
        if workspace.is_some() && write().is_none() {
            tracing::debug!(target: "account", "what the account said can't be kept");
        }
    }

    /// The credits are new since then, so what was used of the old ones says nothing.
    fn still_true(mut self, now: u64) -> Self {
        let is_over = |time: &String| {
            time.parse::<Timestamp>()
                .is_ok_and(|time| time.as_millisecond() <= i64::try_from(now).unwrap_or(0))
        };
        if self.new_at.as_ref().is_some_and(is_over) {
            (self.allowance, self.new_at, self.credits_left) = (None, None, None);
        }
        self
    }

    pub fn at(&self) -> u64 {
        self.at
    }

    /// It is true now, as far as the account has answered.
    pub fn is_fresh(&mut self) {
        self.at = now();
    }

    /// `None` where there is no plan, or the service doesn't know the question.
    pub fn learn_plan(&mut self, plan: Option<Plan>) {
        self.answered[0] = true;
        let plan = plan.unwrap_or_default();
        self.allowance = plan.allowance().map(|(limit, used)| (limit.0, used.0));
        self.has_weeks = plan.credits_period.map(|period| period == Every::Week);
        self.new_at = plan.credits_reset_at;
        self.extra = plan.credits_extra.map(|extra| extra.0);
        self.plan = plan.name;
    }

    pub fn learn_credits(&mut self, credits: Option<Credits>) {
        self.answered[1] = true;
        self.credits_left = credits.map(|credits| credits.plan_credits.0);
        self.balance = credits.map(|credits| credits.balance.0);
    }

    pub fn learn_key(&mut self, key: &KeyInfo) {
        self.answered[2] = true;
        self.plan_of_key.clone_from(&key.plan);
        self.of_key = OfKey {
            limit: key.limit.zip(key.limit_remaining).map(|(limit, left)| (limit.0, left.0)),
            new_at: key.limit_resets_at.clone(),
            spent: Some([key.spent_today.0, key.spent_this_week.0, key.spent_this_month.0]),
        };
    }

    /// Nothing is missing because it is still on its way.
    pub fn is_whole(&self) -> bool {
        self.answered == [true; 3]
    }

    /// For the page. `page` is where money is added.
    pub fn shown(&self, page: Option<String>, is_whole: bool) -> Account {
        let OfKey { limit, new_at, spent } = &self.of_key;
        Account {
            plan: self.plan.clone().or_else(|| self.plan_of_key.as_deref().map(with_capital)),
            allowance: self.allowance.map(|(limit, used)| Allowance {
                limit,
                used,
                period: self.has_weeks.map(|is| if is { Period::Week } else { Period::Month }),
                new_on: self.new_at.as_deref().and_then(day),
            }),
            credits_left: self.credits_left,
            extra: self.extra,
            balance: self.balance,
            key: limit.map(|(limit, left)| KeyLimit { limit, left, new_on: new_at.as_deref().and_then(day) }),
            spent: *spent,
            page: page.filter(|_| self.balance.is_some()),
            workspace: self.name.clone(),
            is_whole,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credits_that_are_new_since_then_are_not_shown_as_used() {
        let said = Said {
            allowance: Some((1_500.0, 570.0)),
            new_at: Some("2027-01-14T12:00:00.000Z".into()),
            balance: Some(3.0),
            ..Said::default()
        };
        let time = |text: &str| text.parse::<Timestamp>().unwrap().as_millisecond() as u64;
        assert_eq!(said.clone().still_true(time("2027-01-14T11:59:00Z")), said);
        let after = said.still_true(time("2027-01-14T12:00:00Z"));
        assert_eq!((after.allowance, after.balance), (None, Some(3.0)));
    }

    #[test]
    fn a_strange_name_of_a_workspace_leads_nowhere() {
        for name in ["", "../keys", "a/b", "a.b"] {
            assert!(file(name).is_none(), "{name}");
        }
    }

    /// Only a new service says how long the credits last. The rhythm of the subscription is another one.
    #[test]
    fn the_period_is_said_only_when_the_account_says_it() {
        let period = |period: Option<Every>| {
            let mut said = Said::default();
            let (limit, used) =
                (Some(blinkcode_account::PlanCredits(10.0)), Some(blinkcode_account::PlanCredits(1.0)));
            let every = Some(Every::Month);
            let plan = Plan {
                credits_limit: limit,
                credits_used: used,
                every,
                credits_period: period,
                ..Plan::default()
            };
            said.learn_plan(Some(plan));
            said.shown(None, true).allowance.unwrap().period
        };
        assert_eq!(period(None), None);
        assert_eq!(period(Some(Every::Week)), Some(Period::Week));
    }
}
