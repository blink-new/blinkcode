use std::fmt;

use serde_json::Value;
use url::Url;

use crate::Hosts;

/// An amount of money. Never add it to [`PlanCredits`].
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Dollars(pub f64);

impl fmt::Display for Dollars {
    /// An amount above nothing is never shown as nothing.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 <= -0.005 { "-" } else { "" };
        if self.0 > 0.0 && self.0 < 0.01 {
            f.write_str("less than $0.01")
        } else {
            write!(f, "{sign}${:.2}", self.0.abs())
        }
    }
}

/// Credits of a plan, which are not dollars.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct PlanCredits(pub f64);

impl fmt::Display for PlanCredits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Rounded down: a call needs at least one whole credit.
        let tenths = (self.0 * 10.0).floor() as i64;
        let rest = match tenths.unsigned_abs() % 10 {
            0 => String::new(),
            rest => format!(".{rest}"),
        };
        let sign = if tenths < 0 { "-" } else { "" };
        let end = if tenths == 10 { "" } else { "s" };
        write!(f, "{sign}{}{rest} plan credit{end}", with_commas(tenths.unsigned_abs() / 10))
    }
}

/// `1,026,521`.
fn with_commas(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// What `GET /key` says.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct KeyInfo {
    pub label: Option<String>,
    /// Such as `starter`. New names can appear.
    pub plan: Option<String>,
    /// The Free plan can't run models through the gateway.
    pub is_free: bool,
    pub limit: Option<Dollars>,
    pub limit_remaining: Option<Dollars>,
    /// When the limit starts again, as the service writes it.
    pub limit_resets_at: Option<String>,
    pub spent: Dollars,
    pub spent_today: Dollars,
    pub spent_this_week: Dollars,
    pub spent_this_month: Dollars,
    pub expires_at: Option<String>,
    /// Empty means every model.
    pub allowed_models: Vec<String>,
}

impl KeyInfo {
    pub(crate) fn read(answer: &Value) -> Option<Self> {
        let data = answer.get("data")?.as_object()?;
        let text = |name: &str| data.get(name)?.as_str().map(str::to_owned);
        let money = |name: &str| data.get(name).and_then(number).map(Dollars);
        Some(Self {
            label: text("label"),
            plan: text("plan"),
            is_free: data.get("is_free_tier").and_then(Value::as_bool).unwrap_or(false),
            limit: money("limit"),
            limit_remaining: money("limit_remaining"),
            limit_resets_at: text("limit_resets_at"),
            spent: money("usage").unwrap_or_default(),
            spent_today: money("usage_daily").unwrap_or_default(),
            spent_this_week: money("usage_weekly").unwrap_or_default(),
            spent_this_month: money("usage_monthly").unwrap_or_default(),
            expires_at: text("expires_at"),
            allowed_models: data
                .get("allowed_models")
                .and_then(Value::as_array)
                .map(|models| models.iter().filter_map(|m| m.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
        })
    }
}

/// What `GET /credits` says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Credits {
    /// The AI balance: pays the provider's list price.
    pub balance: Dollars,
    /// Used when the balance can't pay, at a higher rate.
    pub plan_credits: PlanCredits,
}

impl Credits {
    pub(crate) fn read(answer: &Value) -> Option<Self> {
        let data = answer.get("data")?;
        Some(Self {
            balance: Dollars(number(data.get("remaining")?)?),
            plan_credits: PlanCredits(data.get("plan_credits").and_then(number).unwrap_or(0.0)),
        })
    }

    /// A call needs money in the balance, or at least one plan credit.
    pub fn can_pay(&self) -> bool {
        self.balance.0 > 0.0 || self.plan_credits.0 >= 1.0
    }
}

/// How often the credits of a plan are new.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Every {
    Week,
    Month,
}

/// The credits that come with a plan, as `GET /api/v1/plan` says it. What the service doesn't say is
/// `None`: an older one leaves out everything from `credits_limit` on.
///
/// The day on which the subscription renews is left out on purpose. A yearly plan renews in months while
/// its credits are new every month.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    /// Such as `Max 30,000`.
    pub name: Option<String>,
    /// The size of the plan as it is sold, for its name. What can be spent is `credits_limit`: credits
    /// that were carried over make it larger, and a trial has less.
    pub credits: Option<PlanCredits>,
    pub every: Option<Every>,
    /// What can be spent until the credits are new. See [`Self::allowance`].
    pub credits_limit: Option<PlanCredits>,
    /// How long the credits last until they are new. An older service doesn't say it, and then nobody should: the
    /// rhythm of the subscription is another one.
    pub credits_period: Option<Every>,
    /// Of `credits_limit`, since it was new.
    pub credits_used: Option<PlanCredits>,
    /// When the credits are new again, as the service writes it. `None` also when they won't be, because
    /// a payment is due or the plan ends before.
    pub credits_reset_at: Option<String>,
    /// What is left beside the allowance, such as a bonus. [`Credits::plan_credits`] has both together,
    /// so it says nothing about the allowance.
    pub credits_extra: Option<PlanCredits>,
}

impl Plan {
    /// The limit and what is used of it, for a bar. `None` unless the service says both: the size of the
    /// plan never stands in for the limit.
    pub fn allowance(&self) -> Option<(PlanCredits, PlanCredits)> {
        self.credits_limit.filter(|limit| limit.0 > 0.0).zip(self.credits_used)
    }

    /// `Some(None)` is the Free plan, which has no allowance for a model here.
    pub(crate) fn read(answer: &Value) -> Option<Option<Self>> {
        let plan = answer.get("plan")?.as_object()?;
        let text = |name: &str| plan.get(name)?.as_str().map(str::to_owned);
        let credits = |name: &str| plan.get(name).and_then(number).map(PlanCredits);
        if text("id").as_deref() == Some("free") {
            return Some(None);
        }
        let every = |name: &str| match plan.get(name)?.as_str()? {
            "week" => Some(Every::Week),
            "month" => Some(Every::Month),
            _ => None,
        };
        Some(Some(Self {
            name: text("name"),
            credits: credits("credits"),
            every: every("credits_every"),
            credits_period: every("credits_period"),
            credits_limit: credits("credits_limit"),
            credits_used: credits("credits_used"),
            credits_reset_at: text("credits_reset_at"),
            credits_extra: credits("credits_extra"),
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub id: String,
    pub name: String,
}

impl Workspace {
    pub(crate) fn read(answer: &Value) -> Option<Self> {
        let found = answer.get("balance")?.get("workspace")?;
        let text = |name: &str| Some(found.get(name)?.as_str()?.to_owned());
        Some(Self { id: text("id")?, name: text("name")? })
    }
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.parse().ok()).filter(|n| n.is_finite())
}

/// Everything about a key that decides whether it can run a model now.
#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    pub key: KeyInfo,
    /// `None` for a key that only runs AI: it can't read the balance.
    pub credits: Option<Credits>,
    /// `None` when the service would not say, which stops nothing.
    pub workspace: Option<Workspace>,
    /// Who pays, also where nobody asked for the name.
    pub workspace_id: Option<String>,
}

impl Standing {
    pub(crate) fn of(mut self, workspace: Option<Workspace>) -> Self {
        self.workspace_id = workspace.as_ref().map(|workspace| workspace.id.clone());
        self.workspace = workspace;
        self
    }

    /// What is said about it has the page to add money in it.
    pub(crate) fn names_the_page(&self) -> bool {
        self.credits.is_some_and(|credits| credits.balance.0 <= 0.0)
    }

    /// What is missing before a model can answer. `None` means ready.
    pub fn next_step(&self, hosts: &Hosts) -> Option<NextStep> {
        if self.key.is_free {
            return Some(NextStep::ChoosePlan { page: hosts.plans_page() });
        }
        if self.key.limit_remaining.is_some_and(|left| left.0 <= 0.0) {
            return Some(NextStep::AskOwner { again_at: self.key.limit_resets_at.clone() });
        }
        if self.credits.is_some_and(|credits| !credits.can_pay()) {
            return Some(NextStep::AddMoney { page: self.add_money_page(hosts) });
        }
        None
    }

    /// One thing worth knowing although everything works. Show it once a session.
    pub fn advice(&self, hosts: &Hosts) -> Option<String> {
        let credits = self.credits.filter(|credits| credits.balance.0 <= 0.0 && credits.can_pay())?;
        Some(format!(
            "Your AI balance is empty, so your plan credits pay: {} left. They pay 3.33 times the provider's \
             price, and the AI balance pays the provider's own: {}",
            with_commas(credits.plan_credits.0 as u64),
            self.add_money_page(hosts)
        ))
    }

    fn add_money_page(&self, hosts: &Hosts) -> Url {
        hosts.add_money_page(self.workspace_id.as_deref())
    }
}

/// The one thing the person does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextStep {
    SignIn,
    ChoosePlan {
        page: Url,
    },
    /// The plan has no access to this model, but to others.
    OtherModel {
        page: Url,
    },
    AddMoney {
        page: Url,
    },
    /// Only an owner of the workspace can change it. `again_at` is when the limit starts again.
    AskOwner {
        again_at: Option<String>,
    },
    /// The key waits for its owner on this network. A new sign-in would not help.
    ApproveKey,
    TryAgain,
}

impl NextStep {
    /// The page to open for it.
    pub fn page(&self) -> Option<&Url> {
        match self {
            Self::ChoosePlan { page } | Self::OtherModel { page } | Self::AddMoney { page } => Some(page),
            _ => None,
        }
    }
}

impl fmt::Display for NextStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SignIn => f.write_str("Sign in again with /login or `blinkcode login`"),
            Self::ChoosePlan { page } => {
                write!(f, "The Free plan can't run models here. Choose a plan: {page}")
            }
            Self::OtherModel { page } => {
                write!(f, "Choose another model with /model or upgrade your plan: {page}")
            }
            Self::AddMoney { page } => write!(f, "Add money to your AI balance: {page}"),
            Self::AskOwner { again_at: None } => f.write_str("A workspace owner can change this"),
            Self::AskOwner { again_at: Some(when) } => {
                write!(
                    f,
                    "This key has reached its limit. It resets at {when}, or a workspace owner can raise it."
                )
            }
            Self::ApproveKey => f.write_str(
                "Approve this key for this network from the email or in the console. Then try again.",
            ),
            Self::TryAgain => f.write_str("Try again in a moment"),
        }
    }
}

/// What to wait for after a page was opened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WaitFor {
    Plan,
    /// More money than there was before.
    MoneyAbove(Dollars),
}

impl WaitFor {
    pub(crate) fn is_over(self, now: &Standing) -> bool {
        match self {
            Self::Plan => !now.key.is_free,
            Self::MoneyAbove(before) => now.credits.is_some_and(|credits| credits.balance > before),
        }
    }
}
