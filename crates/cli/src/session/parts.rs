//! Fits the crates of the program to what the engine asks for.

use std::collections::BTreeMap;

use blinkcode_config::ModelSettings;
use blinkcode_engine::{ModelCatalog, ModelInfo, Price, SessionLog};
use blinkcode_models::Client;
use blinkcode_protocol::{Event, EventBody, model::Effort};
use blinkcode_store::SessionWriter;

use crate::debug_log;

/// What the provider, the model's profile and the person say about each model.
pub struct Models {
    pub client: Client,
    pub settings: BTreeMap<String, ModelSettings>,
    /// Names of the person's own, and what the provider calls those models.
    pub names: BTreeMap<String, String>,
}

impl ModelCatalog for Models {
    fn find(&self, name: &str) -> Result<String, String> {
        // `/model work:quick` in a session with `work`.
        let here = name.strip_prefix(&self.client.endpoint().id).and_then(|rest| rest.strip_prefix(':'));
        let name = here.unwrap_or(name);
        Ok(self.names.get(name).cloned().unwrap_or_else(|| self.client.full_name(name)))
    }

    fn effort(&self, model: &str, chosen: Option<Effort>) -> Option<Effort> {
        self.client.effort(model, chosen).level()
    }

    fn info(&self, model: &str) -> ModelInfo {
        let known = self.client.model(model);
        let own = self.settings.get(model);
        let wanted = own.and_then(|own| own.max_output_tokens).or(self
            .client
            .profile(model)
            .output_tokens
            .map(u64::from));
        let most = match (wanted, known.max_output) {
            (Some(wanted), Some(most)) => Some(wanted.min(most)),
            (wanted, most) => wanted.or(most),
        };
        ModelInfo {
            context_window: own.and_then(|own| own.context_window).unwrap_or(known.window().0),
            max_output_tokens: most.map(|most| u32::try_from(most).unwrap_or(u32::MAX)),
            price: known.prices.as_ref().map(|prices| Price {
                input: prices.base.input,
                cached_input: prices.base.cache_read.unwrap_or(prices.base.input),
                output: prices.base.output,
            }),
            compact_at: own.and_then(|own| own.compact_at).or(self.client.profile(model).compact_at),
        }
    }
}

/// The session file.
pub struct Log(pub SessionWriter);

impl SessionLog for Log {
    fn append(&self, agent_id: Option<&str>, body: EventBody) -> Event {
        let event = match self.0.append(agent_id, body.clone()) {
            Ok(appended) => appended.event,
            // This session takes nothing more. `unsaved` says so before the next paid call.
            Err(_) => Event { seq: self.0.last_seq(), at: 0, agent_id: agent_id.map(str::to_owned), body },
        };
        debug_log::event(&event);
        event
    }

    fn unsaved(&self) -> Option<String> {
        self.0.unsaved().map(|problem| problem.reason)
    }
}
