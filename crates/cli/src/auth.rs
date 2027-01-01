//! `blinkcode auth`: who is signed in, and switching between sign-ins.

use blinkcode_account::{
    AccountError, ChosenKey, Environment, Hosts, KeyRequest, KeySource, NextStep, NoKey, Profiles, Standing,
    choose_key,
};
use serde_json::{Value, json};

use crate::{
    account::{self, Failure, Here},
    blink_key::{self, Winner},
    exit::Exit,
    login, logout, out, whose_key,
    without_blink::{self, Other},
};

#[derive(clap::Args)]
pub struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Show the active key, why it's in use, your plan and your AI balance
    Status {
        /// For scripts: one JSON object
        #[arg(long)]
        json: bool,
        /// Ask about another saved sign-in
        #[arg(long, value_name = "NAME")]
        profile: Option<String>,
    },
    /// List saved sign-ins
    List,
    /// Switch to another saved sign-in
    Switch {
        /// A name from `blinkcode auth list`
        name: String,
    },
    /// Create a key for automation, such as CI. Blink Code prints it once and doesn't save it.
    Token {
        /// Suggest a monthly limit in dollars
        #[arg(long, value_name = "DOLLARS")]
        limit: Option<u32>,
        /// Print the sign-in URL without opening a browser
        #[arg(long)]
        no_browser: bool,
    },
    /// The same as `blinkcode login`
    Login(login::Arguments),
    /// The same as `blinkcode logout`
    Logout(logout::Arguments),
}

pub fn run(arguments: Arguments) -> Exit {
    match arguments.command {
        Command::Status { json, profile } => account::run(|here| status(here, json, profile)),
        Command::List => account::run(|here| async move { list(&here) }),
        Command::Switch { name } => account::run(|here| async move { switch(&here, &name) }),
        Command::Token { limit, no_browser } => account::run(|here| token(here, limit, no_browser)),
        Command::Login(arguments) => login::run(arguments),
        Command::Logout(arguments) => logout::run(arguments),
    }
}

async fn status(here: Here, json: bool, profile: Option<String>) -> Result<Exit, Failure> {
    let chosen = match blink_key::key(&here.config, profile.as_deref()).await {
        Ok(chosen) => chosen,
        Err(reason) => {
            if matches!(reason, NoKey::SignedOut)
                && let Some(other) = without_blink::find(&here.config, &here.environment).await
            {
                return other_status(&other?, json).await;
            }
            if json {
                out::line(&json!({"signed_in": false, "problem": reason.to_string()}).to_string());
            } else {
                out::error(&reason.to_string());
            }
            return Ok(Exit::SignIn);
        }
    };
    let standing = here.account.named_standing(&chosen.key).await;
    if json {
        out::line(&as_json(&here, &chosen, &standing).to_string());
    } else {
        for line in as_text(&here, &chosen, &standing) {
            out::line(&line);
        }
    }
    Ok(match &standing {
        Ok(_) => Exit::Done,
        Err(AccountError::Refused(refusal)) if refusal.status == 401 => Exit::SignIn,
        Err(_) => Exit::Failed,
    })
}

/// Nobody is signed in to Blink, and nobody has to be.
async fn other_status(other: &Other, json: bool) -> Result<Exit, Failure> {
    let checked = other.check().await;
    if json {
        out::line(&other.as_json(&checked).to_string());
    } else {
        out::line(&other.explain());
        other.key().iter().for_each(|key| out::line(&format!("Key: {key}")));
        out::line("Blink: not signed in");
        if let Err(problem) = &checked {
            out::error(&problem.words);
        }
    }
    Ok(match &checked {
        Ok(()) => Exit::Done,
        Err(problem) if problem.is_refused => Exit::SignIn,
        Err(_) => Exit::Failed,
    })
}

fn as_text(here: &Here, chosen: &ChosenKey, standing: &Result<Standing, AccountError>) -> Vec<String> {
    let hosts = here.account.hosts();
    let mut lines = vec![chosen.explain(), format!("Key: {}", chosen.key)];
    match standing {
        Ok(now) => {
            if let Some(workspace) = &now.workspace {
                lines.push(format!("Workspace: {}", workspace.name));
            }
            lines.push(format!("Plan: {}", now.key.plan.as_deref().unwrap_or("unknown")));
            if let Some(credits) = &now.credits {
                lines.push(format!("AI balance: {}, and {}", credits.balance, credits.plan_credits));
            }
            if let (Some(limit), Some(left)) = (now.key.limit, now.key.limit_remaining) {
                lines.push(format!("Key limit: {left} of {limit} left"));
            }
            lines.push(format!("Spent with this key this month: {}", now.key.spent_this_month));
            lines.extend(now.next_step(hosts).map(|step| step.to_string()).or_else(|| now.advice(hosts)));
        }
        Err(error) => {
            lines.push(error.to_string());
            lines.push(helps(error, hosts, chosen));
        }
    }
    lines
}

/// Whose key it is and the one command that helps, when the key is what the service refuses.
pub fn what_helps(
    error: &AccountError,
    hosts: &Hosts,
    (source, workspace): (&KeySource, Option<&str>),
) -> String {
    match error.next_step(hosts, workspace) {
        Some(step) if step != NextStep::SignIn => step.to_string(),
        None if !matches!(error, AccountError::Refused(refusal) if matches!(refusal.status, 401 | 403)) => {
            NextStep::TryAgain.to_string()
        }
        _ => format!("This is {}. {}", whose_key::place(source), whose_key::help(source)),
    }
}

pub fn helps(error: &AccountError, hosts: &Hosts, chosen: &ChosenKey) -> String {
    what_helps(error, hosts, (&chosen.source, chosen.workspace_id.as_deref()))
}

fn as_json(here: &Here, chosen: &ChosenKey, standing: &Result<Standing, AccountError>) -> Value {
    let hosts = here.account.hosts();
    let (source, profile) = match &chosen.source {
        KeySource::CommandLine => ("command_line", None),
        KeySource::Variable => ("BLINK_API_KEY", None),
        KeySource::Helper => ("apiKeyHelper", None),
        KeySource::Profile(name) => ("profile", Some(name)),
    };
    let mut all = json!({
        "signed_in": standing.is_ok(), "source": source, "profile": profile, "key": chosen.key.to_string(),
        "explanation": chosen.explain(),
    });
    match standing {
        Ok(now) => {
            all["workspace"] = now.workspace.as_ref().map(|w| json!({"id": w.id, "name": w.name})).into();
            all["plan"] = now.key.plan.clone().into();
            all["balance_usd"] = now.credits.map(|credits| credits.balance.0).into();
            all["plan_credits"] = now.credits.map(|credits| credits.plan_credits.0).into();
            all["limit_usd"] = now.key.limit.map(|limit| limit.0).into();
            all["limit_remaining_usd"] = now.key.limit_remaining.map(|left| left.0).into();
            all["spent_this_month_usd"] = now.key.spent_this_month.0.into();
            all["next_step"] = now.next_step(hosts).map(|step| step.to_string()).into();
        }
        Err(error) => {
            all["problem"] = error.to_string().into();
            all["next_step"] = helps(error, hosts, chosen).into();
        }
    }
    all
}

/// The key alone goes to standard output: `blinkcode auth token | gh secret set BLINK_API_KEY`.
async fn token(here: Here, limit: Option<u32>, no_browser: bool) -> Result<Exit, Failure> {
    let Some(done) = login::key_for_automation(&here, limit, no_browser).await? else {
        out::error("Canceled. If the page already created a key, delete it there.");
        return Ok(Exit::Failed);
    };
    out::line(done.key.expose());
    out::note(&format!(
        "This AI-only key won't be shown again or saved here.\n\
         Set it as BLINK_API_KEY in your program. Delete it at {}.",
        here.account.hosts().keys_page()
    ));
    Ok(Exit::Done)
}

fn list(here: &Here) -> Result<Exit, Failure> {
    let active = here.active.get()?.unwrap_or_else(|| Profiles::DEFAULT.into());
    let saved = here.profiles.list()?;
    if saved.is_empty() {
        out::error(&NoKey::SignedOut.to_string());
        return Ok(Exit::SignIn);
    }
    for profile in saved {
        let mark = if profile.name == active { "*" } else { " " };
        let workspace = profile.workspace_id.as_deref().unwrap_or("unknown workspace");
        out::line(&format!("{mark} {}  {}  {workspace}", profile.name, profile.key));
    }
    if let Some(winner) = Winner::of(&here.config) {
        out::note(&format!("{} is set and wins over all of them.", winner.name));
    }
    Ok(Exit::Done)
}

fn switch(here: &Here, name: &str) -> Result<Exit, Failure> {
    let request = KeyRequest { profile: Some(name.into()), ..KeyRequest::default() };
    // Without the variables and the settings: the question is whether this name has a key we can use.
    let chosen = choose_key(&request, &Environment::default(), &here.profiles)?;
    here.active.set(Some(name).filter(|name| *name != Profiles::DEFAULT))?;
    out::line(&format!(
        "New sessions use \"{name}\" ({}). Open sessions keep their current sign-in.",
        chosen.key
    ));
    if let Some(winner) = Winner::of(&here.config) {
        out::note(&format!("{} is set and still wins.{}", winner.name, winner.way("use this sign-in")));
    }
    Ok(Exit::Done)
}
