//! `blinkcode usage`: plan, balance, limits, and what was spent.

pub mod spent;

use blinkcode_account::{AccountError, KeyInfo, KeyRequest, Standing, choose_key};
use blinkcode_store::{SessionSummary, Store};
use serde_json::{Value, json};

use crate::{
    account::{self, Failure, Here},
    exit::Exit,
    out,
};

#[derive(clap::Args)]
pub struct Arguments {
    /// For scripts: one JSON object
    #[arg(long)]
    json: bool,
    /// What was spent on this computer in so many days, today included. Needs no network
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=3650))]
    days: Option<u32>,
    /// The same, grouped. Without --days it is about the last 7
    #[arg(long, value_enum, value_name = "GROUP")]
    by: Option<spent::By>,
}

pub fn run(arguments: &Arguments) -> Exit {
    if arguments.days.is_some() || arguments.by.is_some() {
        return spent::run(arguments.days.unwrap_or(7), arguments.by, arguments.json).unwrap_or_else(
            |failure| {
                out::error(&failure.words);
                failure.exit
            },
        );
    }
    account::run(|here| usage(here, arguments.json))
}

async fn usage(here: Here, json: bool) -> Result<Exit, Failure> {
    let last = last_session(&here);
    let request = KeyRequest { key: None, profile: None, active: here.active.get()? };
    let (standing, exit) = match choose_key(&request, &here.environment, &here.profiles) {
        Err(reason) => (Err(reason.to_string()), Exit::SignIn),
        Ok(chosen) => match here.account.standing(&chosen.key).await {
            Ok(standing) => (Ok(standing), Exit::Done),
            Err(error) => {
                let exit = match &error {
                    AccountError::Refused(refusal) if refusal.status == 401 => Exit::SignIn,
                    AccountError::Refused(_) => Exit::Failed,
                    _ => Exit::Unavailable,
                };
                (Err(error.to_string()), exit)
            }
        },
    };
    if json {
        out::line(&as_json(&standing, last.as_ref()).to_string());
        return Ok(exit);
    }
    match &standing {
        Ok(now) => {
            as_text(now).iter().for_each(|line| out::line(line));
            if let Some(step) = now.next_step(here.account.hosts()) {
                out::note(&step.to_string());
            } else if let Some(advice) = now.advice(here.account.hosts()) {
                out::note(&advice);
            }
        }
        Err(problem) => out::error(&format!("Your plan and balance can't be shown. {problem}")),
    }
    if let Some(last) = &last {
        let tokens = last.usage.input + last.usage.output;
        out::line(&format!("Last session here: ${:.2}, {tokens} tokens", last.usd));
    }
    Ok(exit)
}

/// This computer's own numbers, which need no network. Without them the rest is still worth
/// showing.
fn last_session(here: &Here) -> Option<SessionSummary> {
    let store = Store::open(&here.config.paths().data).ok()?;
    let project = store.project(&std::env::current_dir().ok()?).ok()?;
    store.latest_file(&project.id)
}

fn as_text(now: &Standing) -> Vec<String> {
    let key = &now.key;
    let mut lines = vec![format!("Plan: {}", key.plan.as_deref().unwrap_or("unknown"))];
    if let Some(credits) = &now.credits {
        lines.push(format!("AI balance: {}, and {}", credits.balance, credits.plan_credits));
    }
    if let (Some(limit), Some(left)) = (key.limit, key.limit_remaining) {
        let again = key.limit_resets_at.as_ref().map(|when| format!(", starts again at {when}"));
        lines.push(format!("Limit of this key: {left} left of {limit}{}", again.unwrap_or_default()));
    }
    let KeyInfo { spent_today, spent_this_week, spent_this_month, .. } = key;
    lines.push(format!(
        "Spent with this key: {spent_today} today, {spent_this_week} this week, {spent_this_month} this month"
    ));
    lines
}

fn as_json(standing: &Result<Standing, String>, last: Option<&SessionSummary>) -> Value {
    let mut all = match standing {
        Err(problem) => json!({"problem": problem}),
        Ok(Standing { key, credits, .. }) => json!({
            "plan": key.plan,
            "balance_usd": credits.map(|credits| credits.balance.0),
            "plan_credits": credits.map(|credits| credits.plan_credits.0),
            "limit_usd": key.limit.map(|limit| limit.0),
            "limit_remaining_usd": key.limit_remaining.map(|left| left.0),
            "limit_resets_at": key.limit_resets_at,
            "spent_today_usd": key.spent_today.0,
            "spent_this_week_usd": key.spent_this_week.0,
            "spent_this_month_usd": key.spent_this_month.0,
        }),
    };
    all["last_session"] = last
        .map(|last| {
            json!({
                "id": last.id.to_string(), "usd": last.usd,
                "input_tokens": last.usage.input, "output_tokens": last.usage.output,
            })
        })
        .into();
    all
}
