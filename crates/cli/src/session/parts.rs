//! Fits the crates of the program to what the engine asks for.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_config::ModelSettings;
use blinkcode_engine::{ModelCatalog, ModelInfo, Price, SessionLog};
use blinkcode_models::{Client, Endpoint};
use blinkcode_protocol::{Event, EventBody, model::Effort};
use blinkcode_store::SessionWriter;
use tokio::{sync::OnceCell, time::timeout};

use super::{Live, company, other_provider};
use crate::debug_log;

/// What the provider, the model's profile and the person say about each model.
pub struct Models {
    pub client: Client,
    pub settings: BTreeMap<String, ModelSettings>,
    /// Windows that turned out to be smaller than the provider or the person says.
    pub learned: Mutex<BTreeMap<String, u64>>,
    /// Somebody said for all models how full the context gets, which counts more than a profile.
    pub has_own_share: bool,
    /// What the company allows.
    pub live: Arc<Live>,
    /// The provider of this session. It stays the same until the end.
    pub provider: String,
    /// Prices were looked for because a limit needed them. Once is enough for a session.
    pub looked: OnceCell<()>,
}

/// So long a budget waits for prices that are still on their way.
const LONGEST_LOOK: Duration = Duration::from_secs(10);

#[async_trait::async_trait]
impl ModelCatalog for Models {
    async fn look_for_prices(&self) {
        let look = || async {
            // Without an answer the budget is refused, with the reason.
            timeout(LONGEST_LOOK, self.client.refresh_models()).await.ok();
        };
        self.looked.get_or_init(look).await;
    }

    fn learn_window(&self, model: &str, window: u64) {
        let mut learned = self.learned.lock().unwrap_or_else(PoisonError::into_inner);
        learned.insert(model.to_owned(), window);
    }

    fn find(&self, name: &str) -> Result<String, String> {
        let config = self.live.now();
        let (provider, model) = match name.split_once(':') {
            Some((provider, model)) if other_provider(&config, provider).is_some() => (provider, model),
            _ => (self.provider.as_str(), name),
        };
        let model = self.client.full_name(model);
        let there = if provider == self.provider { self.client.name_there(&model) } else { &model };
        config.policy().model(provider, there).map_err(|refused| format!("{refused}."))?;
        if provider != self.provider {
            return Err(format!(
                "This session is with {}. For {provider}, start another one with --model {name}.",
                self.provider
            ));
        }
        let endpoint = other_provider(&config, provider).unwrap_or_else(Endpoint::blink);
        company::keeps_nothing(&config, &endpoint, there)?;
        Ok(model)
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
            compact_at: own.and_then(|own| own.compact_at).or(self
                .client
                .profile(model)
                .compact_at
                .filter(|_| !self.has_own_share)),
            remind_to_check: own
                .and_then(|own| own.remind_to_check)
                .unwrap_or(self.client.profile(model).remind_to_check),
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
