//! Another provider in the middle of a session.

use std::sync::{Arc, Mutex, PoisonError};

use blinkcode_models::Providers;
use blinkcode_protocol::{Command, Masker};

use super::{
    BLINK, Live, Notes, connect, other_provider,
    parts::{allowed, look_for_new, may_be_there},
    payer::Payer,
    who_pays::WhoPays,
};
use crate::headless::args::RunArgs;

/// Gets a provider ready before the engine hears of its model, so that nothing there waits for a
/// keychain and no request is sent without a key.
#[derive(Clone)]
pub struct Switch {
    pub cli: Arc<RunArgs>,
    pub live: Arc<Live>,
    pub providers: Providers,
    /// The client of the new provider tells it the new key.
    pub masker: Masker,
    /// The provider of the model that was chosen last. `None` while it is the first.
    pub now: Arc<Mutex<Option<String>>>,
    /// Who pays, when Blink came later than the session.
    pub payer: Arc<Mutex<Option<Payer>>>,
    pub who_pays: Arc<WhoPays>,
}

impl Switch {
    /// Whether the model of this session is one of Blink.
    pub fn is_on_blink(&self) -> bool {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        now.as_deref().unwrap_or(self.providers.first()) == BLINK
    }

    /// The provider of the model of now, as a person knows it.
    pub fn title(&self) -> String {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let client = self.providers.get(now.as_deref().unwrap_or(self.providers.first()));
        client.map(|client| client.endpoint().title().to_owned()).unwrap_or_default()
    }

    /// Who pays since the last change, for whoever has to end that at a sign-out. Gives it once.
    pub fn new_payer(&self) -> Option<Payer> {
        self.payer.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// The command as the engine should get it. Every command goes through here; only a change to a
    /// model of another provider takes time. When that can't be, the engine says why, as for any model.
    pub async fn ready(&self, command: Command) -> Command {
        let Command::SetModel { model: named } = &command else { return command };
        match self.name_of(named).await {
            Ok(model) => {
                let (_, client, there) = self.providers.of(&model);
                look_for_new(&client, there).await;
                *self.now.lock().unwrap_or_else(PoisonError::into_inner) = Some(self.providers.of(&model).0);
                Command::SetModel { model }
            }
            Err(why) => {
                self.providers.refuse(named, why);
                command
            }
        }
    }

    /// The same for a model that was chosen in another session: its name in this one, or why it can't be here.
    pub async fn take_along(&self, named: &str) -> Result<String, String> {
        let model = self.name_of(named).await?;
        let (provider, client, there) = self.providers.of(&model);
        look_for_new(&client, there).await;
        let model = allowed(&self.live.now(), &self.providers, &model)?;
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = Some(provider);
        Ok(model)
    }

    /// Whether a model of an earlier session can be one of this. The first provider may be another one by now. A name with
    /// a provider that is set up here says itself where it is from.
    pub fn may_have(&self, model: &str) -> bool {
        let provider = model.split_once(':').map(|(provider, _)| provider);
        let is_known = |name| name == BLINK || other_provider(&self.live.now(), name).is_some();
        let (_, client, there) = self.providers.of(model);
        provider.is_some_and(is_known) || may_be_there(&client, there)
    }

    /// The name of a model for the engine, whose provider is ready from now on. Settings and key are
    /// read again each time: the provider may have been set up a second ago.
    pub async fn name_of(&self, named: &str) -> Result<String, String> {
        let Some((provider, _)) = named.split_once(':') else { return Ok(named.to_owned()) };
        let config = self.live.now();
        if self.live.is_broken() {
            return Err("Your company's settings can't be read right now.".into());
        }
        let is_known = provider == BLINK || other_provider(&config, provider).is_some();
        // A colon can belong to the name of a model, as with Ollama.
        if !is_known || provider == self.providers.first() {
            return Ok(named.to_owned());
        }
        let notes = Notes { masker: self.masker.clone(), ..Notes::new(true) };
        notes.live.is(&self.live);
        let connected = connect(&self.cli, &config, named, &notes).await;
        let new = connected.map_err(|failure| failure.message)?;
        let there = new.client.name_there(&new.model);
        config.policy().model(&new.name, there).map_err(|refused| format!("{refused}."))?;
        // Without a list the window and the price would be guesses.
        if new.client.model(&new.model).context_window.is_none() {
            new.client.refresh_models().await.ok();
        }
        if new.name == BLINK {
            let payer = Payer::of(
                &new.client,
                &[],
                &new.net,
                &config,
                self.cli.profile.as_deref(),
                &notes.live,
                &self.who_pays,
            );
            *self.payer.lock().unwrap_or_else(PoisonError::into_inner) =
                payer.map_err(|failure| failure.message)?;
        }
        let model = self.providers.name(&new.name, &new.model);
        self.providers.add(new.name, new.client);
        Ok(model)
    }
}
