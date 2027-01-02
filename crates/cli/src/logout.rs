//! `blinkcode logout`

use blinkcode_account::Profiles;

use crate::{
    account::{self, Failure, Here},
    blink_key::Winner,
    exit::Exit,
    out, provider_key,
    session::last_account,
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
    let said = forget(here, arguments.profile)?;
    said.done.iter().for_each(|line| out::line(line));
    said.notes.iter().for_each(|line| out::note(line));
    Ok(Exit::Done)
}

/// What to tell the person after a sign-in was forgotten.
#[derive(Default)]
pub struct Said {
    pub done: Vec<String>,
    pub notes: Vec<String>,
}

/// Takes a sign-in off this computer: the one in use, or the named one.
pub fn forget(here: &Here, profile: Option<String>) -> Result<Said, Failure> {
    let mut said = Said::default();
    let active = here.active.get()?;
    let name = profile.or(active.clone()).unwrap_or_else(|| Profiles::DEFAULT.into());
    if let Some(workspace) = here.profiles.get(&name)?.and_then(|profile| profile.workspace_id) {
        last_account::forget(&workspace);
    }
    let found = here.profiles.remove(&name)?;
    if active.as_ref() == Some(&name) {
        here.active.set(None)?;
    }
    if found {
        said.done.push(format!("Signed out of \"{name}\" on this computer."));
        let page = here.account.hosts().keys_page();
        said.done.push(format!("The key itself still works until you delete it: {page}"));
    } else {
        said.done.push(format!("There was no sign-in named \"{name}\"."));
    }
    if active.as_ref() == Some(&name) && here.profiles.get(Profiles::DEFAULT)?.is_some() {
        said.notes.push("Blink Code uses the sign-in \"default\" from now on.".into());
    }
    if let Some(winner) = Winner::of(&here.config) {
        said.notes.push(format!("{} is still set, and its key is used.", winner.name));
    }
    Ok(said)
}
