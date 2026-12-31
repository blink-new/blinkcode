//! Fits the crates of the program to what the engine asks for.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_config::{Config, ModelSettings};
use blinkcode_engine::{ModelCatalog, ModelInfo, Price, SessionLog};
use blinkcode_models::{Catalog, Client, Endpoint};
use blinkcode_protocol::{Command, Event, EventBody, model::Effort};
use blinkcode_store::SessionWriter;
use tokio::{sync::OnceCell, time::timeout};

use super::{Live, company, other_provider, own_models};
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

/// The gateway has said which models there are, and this is none of them.
fn is_not_listed(catalog: &Catalog, model: &str) -> bool {
    catalog.age().is_some() && !catalog.list().iter().any(|known| known.id == model)
}

/// The full name of a model that this session may go on with, or why it may not. `settings` are those of the models
/// of its provider.
fn allowed(
    config: &Config,
    client: &Client,
    of_session: &str,
    settings: &BTreeMap<String, ModelSettings>,
    name: &str,
) -> Result<String, String> {
    let (provider, model) = match name.split_once(':') {
        Some((provider, model)) if other_provider(config, provider).is_some() => (provider, model),
        _ => (of_session, name),
    };
    let model = client.full_name(model);
    let there = if provider == of_session { client.name_there(&model) } else { &model };
    config.policy().model(provider, there).map_err(|refused| format!("{refused}."))?;
    if provider != of_session {
        return Err(format!(
            "This session is with {of_session}. For {provider}, start another one with --model {name}."
        ));
    }
    let endpoint = other_provider(config, provider).unwrap_or_else(Endpoint::blink);
    company::keeps_nothing(config, &endpoint, there)?;
    let is_own = settings.contains_key(&model);
    if endpoint.id == "blink" && !is_own && is_not_listed(client.catalog(), &model) {
        let near = nearest(client.catalog(), &model);
        let near = near.map(|near| format!(" Did you mean {near}?")).unwrap_or_default();
        return Err(format!("There is no model {model}.{near}"));
    }
    Ok(model)
}

/// Why a new session can't go on with the model of the one before. `None` when it can.
pub fn refusal(config: &Config, client: &Client, provider: &str, model: &str) -> Option<String> {
    allowed(config, client, provider, &own_models::settings(config, provider), model).err()
}

/// The provider of this session may have a model with this name. Of the gateway we know them all, unless nobody has
/// looked yet, and of others only those it has named.
pub fn may_be_there(client: &Client, model: &str) -> bool {
    let catalog = client.catalog();
    if client.endpoint().id == "blink" {
        return !is_not_listed(catalog, model);
    }
    catalog.list().iter().any(|known| known.id == model)
}

/// A name that isn't on the list may be a model that came out since, so the list is fetched once more before
/// [`Models::find`] refuses it. Without an answer the old one decides.
pub async fn look_for_new(client: &Client, command: &Command) {
    let Command::SetModel { model } = command else { return };
    if client.endpoint().id == "blink" && is_not_listed(client.catalog(), &client.full_name(model)) {
        timeout(LONGEST_FETCH, client.refresh_models()).await.ok();
    }
}

/// Somebody waits for it.
const LONGEST_FETCH: Duration = Duration::from_secs(3);

/// The newest one with most of the words of a wrong name, else one that is spelled like it.
fn nearest(catalog: &Catalog, wrong: &str) -> Option<String> {
    let wrong = wrong.to_lowercase();
    let words: Vec<&str> =
        wrong.split(|letter: char| !letter.is_alphanumeric()).filter(|word| word.len() > 2).collect();
    let mut models = catalog.list();
    let is_other_form =
        |id: &str| id.contains(':') || id.starts_with('~') || id.ends_with("-batch") || id.ends_with("-fast");
    models.retain(|model| !is_other_form(&model.id));
    models.sort_by_key(|model| model.released);
    let shared = |id: &str| words.iter().filter(|word| id.contains(**word)).count();
    let most = models.iter().max_by_key(|model| shared(&model.id)).filter(|model| shared(&model.id) > 0);
    most.map(|model| model.id.clone()).or_else(|| catalog.similar(&wrong, 1).pop())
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
        allowed(&self.live.now(), &self.client, &self.provider, &self.settings, name)
    }

    fn dearest(&self, model: &str, input: u64) -> Option<Price> {
        let known = self.client.model(model);
        let rates = known.prices.as_ref()?.for_input(input);
        Some(Price {
            input: rates.cache_write.map_or(rates.input, |write| write.max(rates.input)),
            cached_input: rates.cache_read.unwrap_or(rates.input),
            output: rates.output,
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_name_finds_the_one_that_was_meant() {
        let catalog = Catalog::new("blink", None);
        for (wrong, meant) in [
            ("opus/status", "anthropic/claude-opus-5.6"),
            ("Opus", "anthropic/claude-opus-5.6"),
            ("claude-sonet-5.6", "anthropic/claude-sonnet-5.6"),
            ("zai/glm-5.3", "zai/glm-5.4"),
        ] {
            assert_eq!(nearest(&catalog, wrong).as_deref(), Some(meant), "{wrong}");
        }
        assert_eq!(nearest(&catalog, "x"), None);
        assert!(!is_not_listed(&catalog, "x/y"), "nobody has said yet which there are");
    }
}
