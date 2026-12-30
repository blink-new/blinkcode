//! Fits the crates of the program to what the engine asks for.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use blinkcode_config::ModelSettings;
use blinkcode_engine::{ModelCatalog, ModelInfo, Price, SessionLog};
use blinkcode_models::Client;
use blinkcode_protocol::{Event, EventBody};
use blinkcode_store::SessionWriter;

use crate::debug_log;

/// What the provider, the model's profile and the person say about each model.
pub struct Models {
    pub client: Client,
    pub settings: BTreeMap<String, ModelSettings>,
    /// Windows that turned out to be smaller than the provider or the person says.
    pub learned: Mutex<BTreeMap<String, u64>>,
}

impl ModelCatalog for Models {
    fn learn_window(&self, model: &str, window: u64) {
        let mut learned = self.learned.lock().unwrap_or_else(PoisonError::into_inner);
        learned.insert(model.to_owned(), window);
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
        let window = own.and_then(|own| own.context_window).unwrap_or(known.window().0);
        let learned = self.learned.lock().unwrap_or_else(PoisonError::into_inner).get(model).copied();
        ModelInfo {
            context_window: window.min(learned.unwrap_or(u64::MAX)),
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

    fn keep(&self, text: &str) -> Option<PathBuf> {
        // Without a file the conversation says so.
        self.0.keep_text(text).ok()
    }

    fn unsaved(&self) -> Option<String> {
        self.0.unsaved().map(|problem| problem.reason)
    }
}
