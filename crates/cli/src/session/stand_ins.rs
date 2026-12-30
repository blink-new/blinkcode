//! The models that answer when the first one can't.

use blinkcode_config::Config;
use blinkcode_models::Client;
use blinkcode_protocol::Secret;

use super::{Failure, Notes, connect, other_provider, usage};
use crate::headless::args::RunArgs;

#[derive(Default)]
pub struct StandIns {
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
                    Err(refusal) => notes.add(format!("{named} can't stand in: {refusal}")),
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
                Err(failure) => notes.add(format!("{named} can't stand in: {}", failure.message)),
            }
        }
        found
    }
}
