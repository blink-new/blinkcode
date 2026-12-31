//! The models that answer when the first one can't.

use std::sync::Arc;

use blinkcode_config::Config;
use blinkcode_models::{Client, Fallback};
use blinkcode_protocol::{Masker, Secret};

use super::{Draft, Failure, Ground, Notes, connect, other_provider, payer::Payer, usage};
use crate::headless::args::RunArgs;

pub async fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let (provider, notes) = (&ground.provider, &ground.notes);
    let found = StandIns::find(ground.cli, &ground.config, notes, (&provider.name, &provider.client)).await;
    if provider.name == "blink" {
        let named = ground.cli.profile.as_deref();
        // Without it the session works as well, and only the help after a refused key is missing.
        draft.handles.payer =
            Payer::of(&provider.client, &found.clients, &provider.net, &ground.config, named).ok().flatten();
    }
    draft.parts.model = Arc::new(Fallback::new(provider.client.clone(), found.clients));
    draft.options.masker = Masker::new(provider.key.iter().cloned().chain(found.keys));
}

#[derive(Default)]
struct StandIns {
    /// Each with the name its provider knows the model by.
    pub clients: Vec<(Client, String)>,
    pub keys: Vec<Secret>,
}

impl StandIns {
    /// Those of the settings, in their order. One that can't be used here is left out and named:
    /// it must not keep anybody from working with the first.
    pub async fn find(
        cli: &RunArgs,
        config: &Config,
        notes: &Notes,
        (main, client): (&str, &Client),
    ) -> Self {
        let mut found = Self::default();
        for named in &config.settings().fallback_models {
            let elsewhere =
                named.split_once(':').is_some_and(|(name, _)| other_provider(config, name).is_some());
            if main == "blink" && !elsewhere {
                // The same account, so the same connections, and nothing is said twice.
                let named = client.full_name(named);
                match config.policy().model(main, client.name_there(&named)) {
                    Ok(()) => found.clients.push((client.clone(), named)),
                    Err(refusal) => notes.set_up(format!("{named} can't stand in: {refusal}")),
                }
                continue;
            }
            let usable = async {
                let provider = connect(cli, config, named, notes).await?;
                let there = provider.client.name_there(&provider.model);
                config.policy().model(&provider.name, there).map_err(usage)?;
                Ok::<_, Failure>(provider)
            };
            match usable.await {
                Ok(provider) => {
                    found.clients.push((provider.client, provider.model));
                    found.keys.extend(provider.key);
                }
                Err(failure) => notes.set_up(format!("{named} can't stand in: {}", failure.message)),
            }
        }
        found
    }
}
