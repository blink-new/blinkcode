//! What every command about the account starts with, and how it runs.

use std::future::Future;

use blinkcode_account::{
    Account, ActiveProfile, Environment, Hosts, KeyRequest, NoKey, Profiles, choose_key,
};
use blinkcode_config::{Config, Options, Paths};
use blinkcode_net::{Net, Settings};

use crate::{exit::Exit, out};

/// A failure with its words already chosen.
pub struct Failure {
    pub words: String,
    pub exit: Exit,
}

impl Failure {
    pub fn new(words: impl Into<String>, exit: Exit) -> Self {
        Self { words: words.into(), exit }
    }
}

impl<E: std::error::Error> From<E> for Failure {
    fn from(error: E) -> Self {
        Self::new(error.to_string(), Exit::Failed)
    }
}

pub struct Here {
    pub environment: Environment,
    pub profiles: Profiles,
    pub active: ActiveProfile,
    pub account: Account,
    pub config: Config,
}

impl Here {
    pub fn find() -> Result<Self, Failure> {
        let environment = Environment::of_this_process();
        let paths = Paths::from_env()?;
        let active = ActiveProfile::at(paths.data.join("profile"));
        let config = Config::load(Options::new(paths, std::env::current_dir()?))?;
        let hosts = Hosts::from_environment(&environment)?;
        Ok(Self {
            profiles: Profiles::of_this_person()?,
            active,
            account: Account::new(Net::new(Settings::from_env()), hosts),
            config,
            environment,
        })
    }

    /// Nobody is signed in to Blink, and no key of it is set.
    pub fn is_signed_out(&self) -> bool {
        let request = KeyRequest { active: self.active.get().ok().flatten(), ..KeyRequest::default() };
        matches!(choose_key(&request, &self.environment, &self.profiles), Err(NoKey::SignedOut))
    }
}

/// Runs a command that waits for the network, and says why when it fails.
pub fn run<F: Future<Output = Result<Exit, Failure>>>(command: impl FnOnce(Here) -> F) -> Exit {
    run_with(Here::find, command)
}

/// The same for a command that starts with something else.
pub fn run_with<T, F: Future<Output = Result<Exit, Failure>>>(
    find: impl FnOnce() -> Result<T, Failure>,
    command: impl FnOnce(T) -> F,
) -> Exit {
    let result = find().and_then(|found| {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        let result = runtime.block_on(command(found));
        // Something that hangs, such as a slow name server, must not hold up the end.
        runtime.shutdown_background();
        result
    });
    result.unwrap_or_else(|failure| {
        out::error(&failure.words);
        failure.exit
    })
}
