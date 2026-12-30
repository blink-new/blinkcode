//! `blinkcode logout`

use blinkcode_account::Profiles;

use crate::{
    account::{self, Failure, Here},
    exit::Exit,
    out, provider_key,
};

#[derive(clap::Args)]
pub struct Arguments {
    /// Forget the key of another provider, such as `openai`, instead
    #[arg(value_name = "PROVIDER", conflicts_with = "profile")]
    provider: Option<String>,
    /// The sign-in to forget, when it is not the one in use
    #[arg(long, value_name = "NAME")]
    profile: Option<String>,
}

pub fn run(arguments: Arguments) -> Exit {
    account::run(|here| async move {
        match &arguments.provider {
            Some(provider) => provider_key::forget(&here, provider).await,
            None => logout(&here, arguments),
        }
    })
}

fn logout(here: &Here, arguments: Arguments) -> Result<Exit, Failure> {
    let active = here.active.get()?;
    let name = arguments.profile.or(active.clone()).unwrap_or_else(|| Profiles::DEFAULT.into());
    let found = here.profiles.remove(&name)?;
    if active.as_ref() == Some(&name) {
        here.active.set(None)?;
    }
    if found {
        out::line(&format!("Signed out of \"{name}\" on this computer."));
        let page = here.account.hosts().keys_page();
        out::line(&format!("The key itself still works until you delete it: {page}"));
    } else {
        out::line(&format!("There was no sign-in named \"{name}\"."));
    }
    if active.as_ref() == Some(&name) && here.profiles.get(Profiles::DEFAULT)?.is_some() {
        out::note("Blink Code uses the sign-in \"default\" from now on.");
    }
    if here.environment.get("BLINK_API_KEY").is_some() {
        out::note("BLINK_API_KEY is still set, and its key is used.");
    }
    Ok(Exit::Done)
}
