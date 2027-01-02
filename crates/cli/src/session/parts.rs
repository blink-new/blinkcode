//! Fits the crates of the program to what the engine asks for.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::Duration,
};

use blinkcode_config::Config;
use blinkcode_engine::{Claim, ModelCatalog, ModelInfo, Price, SessionLog};
use blinkcode_models::{Catalog, Client, EditForm, Providers};
use blinkcode_protocol::{Cost, Event, EventBody, Role, model::Effort};
use blinkcode_store::SessionWriter;
use tokio::time::timeout;

use super::{BLINK, Live, other_provider, own_models, who_pays::WhoPays};
use crate::{debug_log, mistakes};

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
    /// The providers whose prices were looked for because a limit needed them. Once is enough for a session.
    pub looked: tokio::sync::Mutex<BTreeSet<String>>,
    pub who_pays: Arc<WhoPays>,
    /// The one of Blink that stands in, in a session that began with another provider.
    pub stands_in_at_blink: Arc<OnceLock<Client>>,
    /// The one the person named for small work, or `None` when it can't be used. Empty when they named none.
    pub small: Arc<OnceLock<Option<String>>>,
}

impl Models {
    /// Whether the account pays for this model. One that stands in goes by `provider:model`, and its provider may be
    /// known to nobody here.
    fn is_at_blink(&self, model: &str) -> bool {
        let named = model.split_once(':').map(|(provider, _)| provider);
        let is_provider = |name: &&str| *name == BLINK || other_provider(&self.live.now(), name).is_some();
        match named.filter(is_provider) {
            Some(provider) => provider == BLINK,
            None => self.providers.of(model).0 == BLINK,
        }
    }
}

/// The gateway has said which models there are, and this is none of them.
fn is_not_listed(catalog: &Catalog, model: &str) -> bool {
    catalog.age().is_some() && !catalog.list().iter().any(|known| known.id == model)
}

/// The provider of this session may have a model with this name. Of the gateway we know them all, unless nobody has
/// looked yet, and of others only those it has named.
pub fn may_be_there(client: &Client, model: &str) -> bool {
    let catalog = client.catalog();
    if client.endpoint().id == BLINK {
        return !is_not_listed(catalog, model);
    }
    catalog.list().iter().any(|known| known.id == model)
}

/// A name that isn't on the list may be a model that came out since, so the list is fetched once more before
/// [`Models::find`] refuses it. Without an answer the old one decides.
pub async fn look_for_new(client: &Client, model: &str) {
    if client.endpoint().id == BLINK && is_not_listed(client.catalog(), &client.full_name(model)) {
        look_for(client, &client.full_name(model)).await;
    }
}

/// Fetch the list of any provider, unless it has this model already.
pub async fn look_for(client: &Client, model: &str) {
    if !client.catalog().list().iter().any(|known| known.id == model) {
        timeout(LONGEST_FETCH, client.refresh_models()).await.ok();
    }
}

/// When the gateway has no such model: a word about the nearest one, or nothing.
pub fn not_there(client: &Client, model: &str) -> Option<String> {
    let near = || nearest(client.catalog(), model).map(|near| format!("Did you mean {near}? "));
    is_not_listed(client.catalog(), model).then(|| near().unwrap_or_default())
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

/// The full name of a model that this session may go on with, or why it may not.
pub fn allowed(config: &Config, providers: &Providers, name: &str) -> Result<String, String> {
    if let Some((provider, model)) = name.split_once(':')
        && providers.get(provider).is_none()
        && (provider == BLINK || other_provider(config, provider).is_some())
    {
        config.policy().model(provider, model).map_err(|refused| format!("{refused}."))?;
        return Err(format!("{provider} was not used in this session yet. /model {name} gets it ready."));
    }
    let (provider, client, model) = providers.of(name);
    let model = client.full_name(model);
    config.policy().model(&provider, client.name_there(&model)).map_err(|refused| format!("{refused}."))?;
    if let Some(problem) = client.retention_problem(&model) {
        return Err(problem);
    }
    let is_own = || own_models::settings(config, &provider).contains_key(&model);
    if provider == BLINK
        && let Some(near) = not_there(&client, &model)
        && !is_own()
    {
        return Err(format!("There is no model {model}. {near}").trim_end().to_owned());
    }
    Ok(providers.name(&provider, &model))
}

/// So long a budget waits for prices that are still on their way.
const LONGEST_LOOK: Duration = Duration::from_secs(10);

#[async_trait::async_trait]
impl ModelCatalog for Models {
    async fn look_for_price(&self, model: &str) {
        let (provider, client, _) = self.providers.of(model);
        // Whoever comes meanwhile waits for the same answer.
        let mut looked = self.looked.lock().await;
        if !looked.contains(&provider) {
            // Without an answer the budget is refused, with the reason.
            timeout(LONGEST_LOOK, client.refresh_models()).await.ok();
            looked.insert(provider);
        }
    }

    async fn look_who_pays(&self, model: &str, has_limit: bool) {
        if !self.is_at_blink(model) || !has_limit && self.live.now().spending_limits().is_empty() {
            return;
        }
        // Never a client of somebody else: its key would go to Blink.
        if let Some(client) = self.providers.get(BLINK).or_else(|| self.stands_in_at_blink.get().cloned()) {
            self.who_pays.look(&client).await;
        }
    }

    fn claim(&self, model: &str, usd: f64) -> Claim {
        if self.is_at_blink(model) { self.who_pays.claim(usd) } else { Claim::default() }
    }

    fn credits_for_a_dollar(&self, model: &str) -> Option<f64> {
        self.who_pays.credits_for_a_dollar().filter(|_| self.is_at_blink(model))
    }

    fn learn_cost(&self, model: &str, cost: &Cost, at_price: Option<f64>) {
        if self.is_at_blink(model) {
            self.who_pays.learn(cost, at_price);
        }
    }

    fn learn_window(&self, model: &str, window: u64) {
        let mut learned = self.learned.lock().unwrap_or_else(PoisonError::into_inner);
        learned.insert(model.to_owned(), window);
    }

    fn small_beside(&self, model: &str) -> Option<String> {
        let config = self.live.now();
        let small = match self.small.get() {
            Some(named) => named.clone()?,
            None => {
                let (provider, client, there) = self.providers.of(model);
                self.providers.name(&provider, &client.small_beside(&client.full_name(there))?)
            }
        };
        if self.is_at_blink(&small) && self.who_pays.is_empty() {
            return None;
        }
        // The company may have changed what it allows.
        allowed(&config, &self.providers, &small).ok()
    }

    fn find(&self, name: &str) -> Result<String, String> {
        if let Some(why) = self.providers.take_refusal(name) {
            return Err(why);
        }
        allowed(&self.live.now(), &self.providers, name)
    }

    fn fits(&self, model: &str, tool: &str) -> bool {
        let (_, client, model) = self.providers.of(model);
        fits(&client, model, tool)
    }

    fn dearest(&self, model: &str, input: u64) -> Option<Price> {
        let (_, client, model) = self.providers.of(model);
        client.dearest(model, input)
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
        if matches!(&event.body, EventBody::MessageAdded { message } if message.role == Role::Assistant) {
            mistakes::break_for_a_test("work");
        }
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
