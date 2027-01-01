//! What answers when nobody is signed in to Blink: a model of another provider, with a key of one's own.

use blinkcode_account::Environment;
use blinkcode_config::Config;
use blinkcode_models::Endpoint;
use serde_json::{Value, json};

use crate::{
    account::Failure,
    provider_check::{Problem, models_with},
    provider_key::{self, Found},
    session::other_provider,
};

pub struct Other {
    endpoint: Endpoint,
    /// `provider:model`, when one is chosen already.
    model: Option<String>,
    found: Found,
}

/// `None` when only a sign-in helps. The failure says why the chosen model can't answer.
pub async fn find(config: &Config, environment: &Environment) -> Option<Result<Other, Failure>> {
    if let Some(model) = &config.settings().model {
        // A Blink model has a slash before any colon.
        let (provider, _) = model.split_once(':').filter(|(provider, _)| !provider.contains('/'))?;
        let endpoint = other_provider(config, provider)?;
        // Whom a company forbids gets nothing, not even the question whether the key works.
        if let Err(refused) = config.policy().provider(provider) {
            return Some(Err(refused.into()));
        }
        let found = provider_key::of(config, environment, &endpoint).await;
        return Some(found.map(|found| Other { endpoint, model: Some(model.clone()), found }));
    }
    let (endpoint, found) = provider_key::all_saved(config).await.into_iter().next()?;
    Some(Ok(Other { endpoint, model: None, found }))
}

impl Other {
    pub fn explain(&self) -> String {
        let title = self.endpoint.title();
        match (&self.model, &self.found.key) {
            // Only looking at it would run a command of somebody's.
            (Some(model), None) if self.found.source == provider_key::HELPER => {
                format!("Your model {model} gets its key from the command in `apiKeyHelper`")
            }
            (Some(model), None) => format!("Your model {model} needs no key"),
            (Some(model), Some(_)) => {
                format!("Your model {model} runs on your {title} key, {}", self.found.place())
            }
            (None, _) => format!(
                "Your {title} key is {}. The next session chooses a model of {title}.",
                self.found.place()
            ),
        }
    }

    pub fn key(&self) -> Option<String> {
        self.found.key.as_ref().map(ToString::to_string)
    }

    pub fn title(&self) -> &str {
        self.endpoint.title()
    }

    /// Asks the provider whether the key works, which costs nothing. The words say what helps.
    pub async fn check(&self) -> Result<(), Problem> {
        let Some(key) = &self.found.key else { return Ok(()) };
        models_with(&self.endpoint, key).await.map(drop).map_err(|problem| {
            let id = &self.endpoint.id;
            let helps = match &*self.found.source {
                _ if !problem.is_refused => return problem,
                "keychain" | "file" => format!("Save another one: blinkcode login {id}"),
                variable => format!("Set another one in {variable}"),
            };
            Problem { words: format!("{}\n{helps}", problem.words), ..problem }
        })
    }

    pub fn as_json(&self, checked: &Result<(), Problem>) -> Value {
        json!({
            "signed_in": false, "provider": self.endpoint.id, "model": self.model, "source": self.found.source,
            "key": self.key(), "explanation": self.explain(),
            "problem": checked.as_ref().err().map(|problem| &problem.words),
        })
    }
}
