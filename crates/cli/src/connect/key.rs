//! The key for a provider that is being connected: where it is, or asking for it.

use blinkcode_account::{ProviderKeyError, ProviderKeySource, usual_variable};
use blinkcode_models::Endpoint;
use blinkcode_protocol::Secret;
use url::Url;

use super::{plan::Plan, read::Key};
use crate::{
    account::{Failure, Here},
    exit::Exit,
    out, provider_key,
};

pub struct Found {
    pub secret: Secret,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Variable(String),
    /// `keychain` or `file`.
    Saved(String),
    /// Just given, and saved nowhere yet.
    New,
}

impl Source {
    pub fn words(&self) -> String {
        match self {
            Self::Variable(name) => name.clone(),
            Self::Saved(place) if place == "keychain" => "the system keychain".into(),
            Self::Saved(_) => "a private file".into(),
            Self::New => "what you gave".into(),
        }
    }
}

pub struct Holder<'a> {
    pub here: &'a Here,
    pub plan: &'a Plan,
    pub endpoint: &'a Endpoint,
}

impl Holder<'_> {
    /// Where a key is already: in what was given, in a variable, or saved for this address.
    pub async fn find(&self) -> Result<Option<Found>, Failure> {
        if let Key::Given(secret) = &self.plan.key {
            // `curl` on a command line gets the value: the shell has filled in the variable.
            return Ok(Some(match self.variable_with(secret) {
                Some(name) => Found { secret: secret.clone(), source: Source::Variable(name) },
                None => self.new_one(secret.clone())?,
            }));
        }
        let named = match (&self.plan.key, &self.endpoint.key) {
            (Key::Variable(name), _) => vec![name.clone()],
            (_, blinkcode_models::Key::Env(names)) => names.clone(),
            _ => vec![usual_variable(&self.plan.id)],
        };
        for name in &named {
            if let Some(value) = self.here.environment.get(name).filter(|value| !value.trim().is_empty()) {
                let source = Source::Variable(name.clone());
                return Ok(Some(Found { secret: self.checked(Secret::new(value.trim()))?, source }));
            }
        }
        let (keys, _) = provider_key::saved(&self.here.environment, self.here.config.paths());
        match keys.get(&self.plan.id, &ProviderKeySource::Keychain, &self.home()?).await {
            Ok(key) => {
                Ok(Some(Found { secret: key.secret().clone(), source: Source::Saved(key.source.clone()) }))
            }
            Err(error @ ProviderKeyError::BlinkKey(_)) => Err(error.into()),
            Err(_) => Ok(None),
        }
    }

    /// Whether it is known without asking that nothing goes without one.
    pub fn needs_one(&self) -> bool {
        match (&self.plan.key, &self.endpoint.key) {
            (Key::Needed | Key::Variable(_), _) => !self.endpoint.is_local(),
            (_, blinkcode_models::Key::Env(_)) => !self.endpoint.is_local(),
            _ => false,
        }
    }

    pub async fn save(&self, secret: &Secret, in_file: bool) -> Result<(), Failure> {
        let otherwise = "To keep it in a private file, run the same again with --in-file.";
        provider_key::keep(self.here, &self.plan.id, secret, in_file, Some(&self.home()?), otherwise).await
    }

    /// Whether a key is saved for it, also one for another address.
    pub async fn is_saved(&self) -> bool {
        let (keys, _) = provider_key::saved(&self.here.environment, self.here.config.paths());
        let Ok(home) = self.home() else { return false };
        let source = &ProviderKeySource::Keychain;
        matches!(
            keys.get(&self.plan.id, source, &home).await,
            Ok(_) | Err(ProviderKeyError::OtherAddress { .. } | ProviderKeyError::BlinkKey(_))
        )
    }

    pub async fn forget(&self) {
        let (keys, _) = provider_key::saved(&self.here.environment, self.here.config.paths());
        // What can't be taken back was never kept.
        let _ = keys.forget(&self.plan.id).await;
    }

    pub fn new_one(&self, secret: Secret) -> Result<Found, Failure> {
        Ok(Found { secret: self.checked(secret)?, source: Source::New })
    }

    /// A Blink key opens a whole workspace. It goes to nobody else.
    fn checked(&self, secret: Secret) -> Result<Secret, Failure> {
        if secret.expose().starts_with("blnk_") {
            return Err(ProviderKeyError::BlinkKey(self.plan.title.clone()).into());
        }
        Ok(secret)
    }

    fn variable_with(&self, secret: &Secret) -> Option<String> {
        let own = match &self.endpoint.key {
            blinkcode_models::Key::Env(names) => names.clone(),
            _ => vec![usual_variable(&self.plan.id)],
        };
        own.into_iter().find(|name| self.here.environment.get(name).map(str::trim) == Some(secret.expose()))
    }

    fn home(&self) -> Result<Url, Failure> {
        let variable = |name: &str| self.here.environment.get(name).map(str::to_owned);
        let address = self.endpoint.resolve(&self.endpoint.base_url, "", variable);
        let address = address.map_err(|name| {
            out::note(&format!("The address of {} has {name} in it.", self.plan.title));
            Failure::new(format!("Set {name} first."), Exit::Usage)
        })?;
        Ok(address.parse()?)
    }
}
