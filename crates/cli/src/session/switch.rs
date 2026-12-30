//! Another provider in the middle of a session.

use std::sync::{Arc, Mutex};

use blinkcode_config::Config;
use blinkcode_models::Providers;
use blinkcode_protocol::{Command, Masker};

use super::{BLINK, Notes, connect, other_provider};
use crate::{exit::Exit, headless::args::RunArgs};

/// Gets a provider ready before the engine hears of its model, so that nothing there waits for a
/// keychain and no request is sent without a key.
#[derive(Clone)]
pub struct Switch {
    pub cli: Arc<RunArgs>,
    /// As it was when the session began.
    pub config: Arc<Config>,
    pub providers: Providers,
    /// The client of the new provider tells it the new key.
    pub masker: Masker,
}

impl Switch {
    /// The command as the engine should get it, or why the model stays as it was. Every command
    /// goes through here; only a change to a model of another provider takes time. Settings and key
    /// are read again each time: the provider may have been set up a second ago.
    pub async fn ready(&self, command: Command) -> Result<Command, String> {
        let Command::SetModel { model: named } = &command else { return Ok(command) };
        let Some((provider, _)) = named.split_once(':') else { return Ok(command) };
        let stays = |why: &dyn std::fmt::Display| format!("The model stays as it was. {why}");
        let config = match self.config.reload() {
            Ok(Some(new)) => Arc::new(new),
            Ok(None) => Arc::clone(&self.config),
            Err(broken) => return Err(stays(&broken)),
        };
        let is_known = provider == BLINK || other_provider(&config, provider).is_some();
        // A colon can belong to the name of a model, as with Ollama.
        if !is_known || provider == self.providers.first() {
            return Ok(command);
        }
        let notes = Notes { attended: true, kept: Mutex::default(), masker: self.masker.clone() };
        let new = connect(&self.cli, &config, named, &notes).await.map_err(|failure| {
            let next = match failure.exit {
                Exit::SignIn => format!(" `blinkcode login {provider}` saves a key for it."),
                _ => String::new(),
            };
            stays(&format!("{}{next}", failure.message))
        })?;
        let there = new.client.name_there(&new.model);
        config.policy().model(&new.name, there).map_err(|refused| stays(&format!("{refused}.")))?;
        // Without a list the window and the price would be guesses.
        if new.client.model(&new.model).context_window.is_none() {
            new.client.refresh_models().await.ok();
        }
        let model = self.providers.name(&new.name, &new.model);
        self.providers.add(new.name, new.client);
        Ok(Command::SetModel { model })
    }
}
