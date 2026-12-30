//! The first start on a computer: signing in comes first, and nothing else is asked.

use std::io::{IsTerminal, stderr, stdin};

use blinkcode_account::{ActiveProfile, Environment, KeyRequest, NoKey, Profiles, choose_key};
use blinkcode_config::Config;

use crate::{exit::Exit, headless::args::RunArgs, login, out};

/// Signs in when nobody is. Gives the exit code when that came to nothing.
pub fn sign_in(args: &RunArgs, config: &Config) -> Option<Exit> {
    let can_type = stdin().is_terminal() && stderr().is_terminal();
    if !can_type || !needs_blink(args, config) || !is_signed_out(args, config) {
        return None;
    }
    out::note("Welcome to Blink Code. Sign in to begin.\n");
    match login::run(login::Arguments::default()) {
        Exit::Done => None,
        _ => Some(Exit::SignIn),
    }
}

/// `provider:model` brings a key of its own. Names at the Blink gateway have a slash before any
/// colon.
fn needs_blink(args: &RunArgs, config: &Config) -> bool {
    let model = args.model.as_ref().or(config.settings().model.as_ref());
    !model.and_then(|model| model.split_once(':')).is_some_and(|(provider, _)| !provider.contains('/'))
}

fn is_signed_out(args: &RunArgs, config: &Config) -> bool {
    let active = ActiveProfile::at(config.paths().data.join("profile")).get().ok().flatten();
    let request = KeyRequest { key: None, profile: args.profile.clone(), active };
    // Anything else that is wrong is said with the session, in words that fit it.
    Profiles::of_this_person().is_ok_and(|profiles| {
        matches!(choose_key(&request, &Environment::of_this_process(), &profiles), Err(NoKey::SignedOut))
    })
}
