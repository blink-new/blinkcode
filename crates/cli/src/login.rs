//! `blinkcode login`

use std::{
    ffi::OsString,
    io::{self, IsTerminal, Read},
};

use blinkcode_account::{
    Account, AccountError, Place, Profiles, SignInKind, SignedIn, clean_pasted_key, open_browser,
};

use crate::{
    account::{self, Failure, Here},
    blink_key::{self, Winner},
    exit::Exit,
    first, out, provider_key,
    secret_field::{Input, SecretField},
};

#[derive(Default, clap::Args)]
pub struct Arguments {
    /// Save the key of another provider, such as `openai`, instead of signing in to Blink
    #[arg(value_name = "PROVIDER", conflicts_with_all = ["ai_only", "profile", "no_browser"])]
    provider: Option<String>,
    /// Whatever stands behind the name of the provider: a key, or the file it is in.
    #[arg(hide = true, conflicts_with_all = ["ai_only", "profile", "no_browser"])]
    misplaced: Option<OsString>,
    /// Save the provider key in a file only you can read, for a computer without a keychain
    #[arg(long, alias = "in-file", requires = "provider")]
    save_in_file: bool,
    /// Create an AI-only key and set its monthly limit in your browser
    #[arg(long)]
    ai_only: bool,
    /// Suggest a monthly limit in dollars
    #[arg(long, value_name = "DOLLARS", requires = "ai_only")]
    limit: Option<u32>,
    /// Save this sign-in under a separate name
    #[arg(long, value_name = "NAME")]
    profile: Option<String>,
    /// Read a key from standard input instead: `printenv KEY | blinkcode login --with-key`
    #[arg(long, conflicts_with = "ai_only")]
    with_key: bool,
    /// Print the sign-in URL without opening a browser
    #[arg(long, conflicts_with = "with_key")]
    no_browser: bool,
}

pub fn run(arguments: Arguments) -> Exit {
    account::run(|here| login(here, arguments))
}

/// The same from inside a session, to renew the sign-in that it runs on.
pub async fn again(profile: Option<String>, ai_only: bool) -> Result<Exit, Failure> {
    login(Here::find()?, Arguments { profile, ai_only, ..Arguments::default() }).await
}

async fn login(here: Here, arguments: Arguments) -> Result<Exit, Failure> {
    if let Some(provider) = &arguments.provider {
        if first::is_a_key(provider) {
            return Err(provider_key::in_a_command("blinkcode"));
        }
        if let Some(given) = &arguments.misplaced {
            return Err(provider_key::misplaced(provider, given, arguments.save_in_file));
        }
        return provider_key::save(&here, provider, arguments.with_key, arguments.save_in_file).await;
    }
    if let Some(name) = &arguments.profile {
        // Asked first: a new key must not be lost because its name can't be used.
        Profiles::check_name(name)?;
        if arguments.ai_only && name == Profiles::DEFAULT {
            return Err(AccountError::NotForTheSharedProfile.into());
        }
    }
    let done = if arguments.with_key {
        Some(from_input(&here.account).await?)
    } else {
        in_browser(&here, &arguments).await?
    };
    let Some(done) = done else {
        out::error("Canceled. Nothing changed.");
        return Ok(Exit::Failed);
    };
    save(&here, &arguments, &done)?;
    Ok(Exit::Done)
}

/// In the browser, at the first start. `None` when the person cancelled.
pub async fn at_the_start(here: &Here) -> Result<Option<SignedIn>, Failure> {
    let done = in_browser(here, &Arguments::default()).await?;
    done.map(|done| keep(here, &done).map(|()| done)).transpose()
}

/// Saves it as the usual sign-in, and says nothing.
pub fn keep(here: &Here, done: &SignedIn) -> Result<(), Failure> {
    may_pay(here, done)?;
    here.profiles.save(&done.profile(None))?;
    here.active.set(None)?;
    blink_key::signed_in(&here.config);
    Ok(())
}

/// A new key that runs AI and nothing else, saved nowhere. `None` when the person cancelled.
pub async fn key_for_automation(
    here: &Here,
    limit: Option<u32>,
    no_browser: bool,
) -> Result<Option<SignedIn>, Failure> {
    let arguments = Arguments {
        provider: None,
        misplaced: None,
        save_in_file: false,
        ai_only: true,
        limit,
        profile: None,
        with_key: false,
        no_browser,
    };
    let done = in_browser(here, &arguments).await?;
    if let Some(done) = &done {
        may_pay(here, done)?;
    }
    Ok(done)
}

/// A company that names its workspaces means: no others, also none we can't name.
fn may_pay(here: &Here, done: &SignedIn) -> Result<(), Failure> {
    here.config.policy().workspace(done.workspace_id.as_deref().unwrap_or("of this key"))?;
    Ok(())
}

async fn from_input(account: &Account) -> Result<SignedIn, Failure> {
    if io::stdin().is_terminal() {
        let words = "--with-key reads the key from a pipe. To paste one, run `blinkcode login`.";
        return Err(Failure::new(words, Exit::Usage));
    }
    let mut text = String::new();
    io::stdin().take(64 * 1024).read_to_string(&mut text)?;
    Ok(account.sign_in_with_key(&clean_pasted_key(&text)?).await?)
}

/// `None` when the person cancelled.
async fn in_browser(here: &Here, arguments: &Arguments) -> Result<Option<SignedIn>, Failure> {
    let kind = if arguments.ai_only {
        SignInKind::AiOnly { monthly_limit: arguments.limit, life: None }
    } else {
        SignInKind::Workspace
    };
    let place = Place::detect(&here.environment);
    let sign_in = here.account.sign_in(kind, place.patience()).await?;
    out::note(&format!("Open this address to sign in:\n\n{}\n", sign_in.address()));
    let opened =
        place == Place::Here && !arguments.no_browser && open_browser(sign_in.address(), &here.environment);
    let can_type = io::stdin().is_terminal() && io::stderr().is_terminal();
    let words = match (opened, can_type) {
        (true, true) => "Your browser should open now. You can also paste a Blink key (blnk_ak_…).",
        (true, false) => "Your browser should open now.",
        (false, true) => {
            "If the browser is on another computer, its last page will not load. That is fine: copy the \
             address of that page and paste it here. You can also paste a Blink key (blnk_ak_…)."
        }
        (false, false) => "Waiting for the browser.",
    };
    if !can_type {
        out::note(words);
        return Ok(Some(sign_in.finish().await?));
    }

    let paste = sign_in.paste();
    let mut field = SecretField::open(words)?;
    let finish = sign_in.finish();
    tokio::pin!(finish);
    loop {
        tokio::select! {
            done = &mut finish => return Ok(Some(done?)),
            input = field.next() => match input {
                Input::Text(text) => {
                    if let Err(problem) = paste.submit(&text).await {
                        field.say(&problem.to_string());
                    }
                }
                Input::Cancel => return Ok(None),
            },
        }
    }
}

fn save(here: &Here, arguments: &Arguments, done: &SignedIn) -> Result<(), Failure> {
    may_pay(here, done)?;
    let profile = done.profile(arguments.profile.as_deref());
    here.profiles.save(&profile)?;
    here.active.set(Some(profile.name.as_str()).filter(|name| *name != Profiles::DEFAULT))?;
    blink_key::signed_in(&here.config);

    let to = done.workspace_name.as_deref().unwrap_or("your workspace");
    let who = done.email.as_deref().map(|email| format!(" as {email}")).unwrap_or_default();
    out::line(&format!("Signed in to {to}{who}.{}", what_pays(done)));
    if profile.name != Profiles::DEFAULT {
        out::line(&format!("Blink Code uses this sign-in, \"{}\", from now on.", profile.name));
    }
    if let Some(winner) = Winner::of(&here.config) {
        out::note(&format!(
            "{} is set and wins over this sign-in.{}",
            winner.name,
            winner.way("use the new one")
        ));
    }
    match &done.standing {
        Ok(standing) => {
            if let Some(step) = standing.next_step(here.account.hosts()) {
                out::note(&step.to_string());
            }
        }
        Err(error) => out::note(&format!("Couldn't check your plan: {error}")),
    }
    Ok(())
}

/// The numbers are in `blinkcode usage`.
fn what_pays(done: &SignedIn) -> &'static str {
    match done.standing.as_ref().ok().and_then(|standing| standing.credits) {
        Some(credits) if credits.balance.0 > 0.0 => " Your AI balance pays.",
        Some(credits) if credits.can_pay() => " Your plan credits pay.",
        _ => "",
    }
}
