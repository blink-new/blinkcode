//! Fits the crates of the program to what the engine asks for.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_engine::{ModelCatalog, ModelInfo, Price, SessionLog};
use blinkcode_models::{Client, EditForm, Providers};
use blinkcode_protocol::{Event, EventBody, model::Effort};
use blinkcode_store::SessionWriter;

use super::{BLINK, Live, other_provider, own_models};
use crate::debug_log;

/// What the providers, the model's profile and the person say about each model. Its name is the one
/// of [`Providers`].
pub struct Models {
    pub providers: Providers,
    /// Windows that turned out to be smaller than the provider or the person says.
    pub learned: Mutex<BTreeMap<String, u64>>,
    /// Somebody said for all models how full the context gets, which counts more than a profile.
    pub has_own_share: bool,
    /// What the company allows.
    pub live: Arc<Live>,
}

impl ModelCatalog for Models {
    fn learn_window(&self, model: &str, window: u64) {
        let mut learned = self.learned.lock().unwrap_or_else(PoisonError::into_inner);
        learned.insert(model.to_owned(), window);
    }

    fn find(&self, name: &str) -> Result<String, String> {
        if let Some(why) = self.providers.take_refusal(name) {
            return Err(why);
        }
        let config = self.live.now();
        if let Some((provider, model)) = name.split_once(':')
            && self.providers.get(provider).is_none()
            && (provider == BLINK || other_provider(&config, provider).is_some())
        {
            config.policy().model(provider, model).map_err(|refused| format!("{refused}."))?;
            return Err(format!("{provider} was not used in this session yet. /model {name} gets it ready."));
        }
        let (provider, client, model) = self.providers.of(name);
        let model = client.full_name(model);
        config
            .policy()
            .model(&provider, client.name_there(&model))
            .map_err(|refused| format!("{refused}."))?;
        if let Some(problem) = client.retention_problem(&model) {
            return Err(problem);
        }
        Ok(self.providers.name(&provider, &model))
    }

    fn fits(&self, model: &str, tool: &str) -> bool {
        let (_, client, model) = self.providers.of(model);
        fits(&client, model, tool)
    }

    fn effort(&self, model: &str, chosen: Option<Effort>) -> Option<Effort> {
        let (_, client, model) = self.providers.of(model);
        client.effort(model, chosen).level()
    }

    fn info(&self, model: &str) -> ModelInfo {
        let (provider, client, model) = self.providers.of(model);
        let known = client.model(model);
        let settings = own_models::settings(&self.live.now(), &provider);
        let own = settings.get(model);
        let profile = client.profile(model);
        let wanted = own.and_then(|own| own.max_output_tokens).or(profile.output_tokens.map(u64::from));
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
            compact_at: own
                .and_then(|own| own.compact_at)
                .or(profile.compact_at.filter(|_| !self.has_own_share)),
            remind_to_check: own.and_then(|own| own.remind_to_check).unwrap_or(profile.remind_to_check),
        }
    }
}

/// GPT models are trained on patches, the others replace a piece of text. Both ways at once only
/// invite mistakes.
pub fn fits(client: &Client, model: &str, tool: &str) -> bool {
    let is_for_others = match client.profile(model).edit {
        EditForm::Patch => ["Edit", "Write"].contains(&tool),
        EditForm::Replace => tool == "apply_patch",
    };
    !is_for_others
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

    fn conversation_of(&self, agent_id: &str) -> Option<Vec<blinkcode_protocol::Message>> {
        let replay = self.0.reader().and_then(|reader| reader.replay(Some(agent_id))).ok()?;
        let summary = replay.summary.map(blinkcode_protocol::Message::user);
        let messages: Vec<_> = summary.into_iter().chain(replay.messages).collect();
        (!messages.is_empty()).then_some(messages)
    }

    fn keep(&self, text: &str) -> Option<PathBuf> {
        // Without a file the conversation says so.
        self.0.keep_text(text).ok()
    }

    fn unsaved(&self) -> Option<String> {
        self.0.unsaved().map(|problem| problem.reason)
    }
}
