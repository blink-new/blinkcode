//! Several providers in one session.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError, RwLock},
};

use blinkcode_api::{ModelClient, ModelError, ModelStream, WaitsFor};
use blinkcode_protocol::{ModelEvent, ModelRequest};
use futures_util::StreamExt;

use crate::{Client, client::Refused};

/// The providers a session can ask, each with a client and a key of its own.
///
/// A model of the first provider goes by the name it has there, one of another by
/// `provider:model`. Everybody else takes that name as it is and never apart. Cheap to clone;
/// clones share what is added.
///
/// What is private to a provider stays with it: each client leaves out the thoughts another one
/// signed, and sends its key to its own address only.
#[derive(Clone)]
pub struct Providers(Arc<Inner>);

struct Inner {
    first: String,
    client: Client,
    others: RwLock<BTreeMap<String, Client>>,
    refusals: Mutex<BTreeMap<String, String>>,
}

impl Providers {
    pub fn new(first: impl Into<String>, client: Client) -> Self {
        Self(Arc::new(Inner {
            first: first.into(),
            client,
            others: RwLock::default(),
            refusals: Mutex::default(),
        }))
    }

    /// The provider the session began with.
    pub fn first(&self) -> &str {
        &self.0.first
    }

    pub fn get(&self, provider: &str) -> Option<Client> {
        if provider == self.0.first {
            return Some(self.0.client.clone());
        }
        self.0.others.read().unwrap_or_else(PoisonError::into_inner).get(provider).cloned()
    }

    /// From now on models of this provider can be asked too. One that was added before is replaced,
    /// the first one is not.
    pub fn add(&self, provider: impl Into<String>, client: Client) {
        self.0.others.write().unwrap_or_else(PoisonError::into_inner).insert(provider.into(), client);
    }

    /// Why the provider of this model could not be made ready, for whoever asks for the model next.
    pub fn refuse(&self, name: &str, why: String) {
        self.0.refusals.lock().unwrap_or_else(PoisonError::into_inner).insert(name.to_owned(), why);
    }

    /// Gives it once: the next try may go better.
    pub fn take_refusal(&self, name: &str) -> Option<String> {
        self.0.refusals.lock().unwrap_or_else(PoisonError::into_inner).remove(name)
    }

    /// What a model of this provider is called in the session.
    pub fn name(&self, provider: &str, model: &str) -> String {
        if provider == self.0.first { model.to_owned() } else { format!("{provider}:{model}") }
    }

    /// Whose model this is, and what it is called there. A name with a colon in it that belongs to
    /// nobody here is a model of the first one: Ollama has such names.
    pub fn of<'a>(&self, name: &'a str) -> (String, Client, &'a str) {
        if let Some((provider, model)) = name.split_once(':')
            && provider != self.0.first
            && let Some(client) = self.get(provider)
        {
            return (provider.to_owned(), client, model);
        }
        let name = name.strip_prefix(&self.0.first).and_then(|rest| rest.strip_prefix(':')).unwrap_or(name);
        (self.0.first.clone(), self.0.client.clone(), name)
    }

    pub(crate) async fn open(&self, request: ModelRequest) -> Result<ModelStream, Refused> {
        let (provider, client, model) = self.of(&request.model);
        if provider == self.0.first && model == request.model {
            return client.open(request).await;
        }
        let (there, asked) = (model.to_owned(), request.model.clone());
        let stream = client.open(ModelRequest { model: there.clone(), ..request }).await?;
        // Whoever asked knows it by the longer name. Another one that answers keeps its own.
        Ok(Box::pin(stream.map(move |item| match item {
            Ok(ModelEvent::Start { model: Some(model), id }) if model == there => {
                Ok(ModelEvent::Start { model: Some(asked.clone()), id })
            }
            item => item,
        })))
    }
}

#[async_trait::async_trait]
impl ModelClient for Providers {
    async fn stream(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        self.open(request).await.map_err(|refused| refused.error)
    }

    fn provider_of(&self, model: &str) -> Option<String> {
        Some(self.of(model).0)
    }

    fn waits_for(&self, model: &str) -> Option<WaitsFor> {
        let (_, client, model) = self.of(model);
        client.waits_for(model)
    }
}
