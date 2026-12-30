//! One provider on its way into the settings, step by step: its key, a look at its address, the
//! choice of a model, and saving. Until the last step nothing is changed. The command and the
//! screen take the same steps; only their questions differ.

use std::sync::Arc;

use blinkcode_config::{Config, Edit, Level};
use blinkcode_models::{Endpoint, ModelInfo, look::Trouble};
use blinkcode_protocol::Secret;
use serde_json::json;

use super::{
    key::{Found, Holder, Source},
    look,
    plan::Plan,
};
use crate::{
    account::{Failure, Here},
    exit::Exit,
    session::other_provider,
};

pub struct Attempt {
    here: Arc<Here>,
    pub plan: Plan,
    pub endpoint: Endpoint,
    pub key: Option<Found>,
    /// What the address says it has. Empty before the look, or when it gives no list.
    pub models: Vec<ModelInfo>,
}

impl Attempt {
    pub fn new(here: &Arc<Here>, plan: Plan) -> Result<Self, Failure> {
        if plan.id == "blink" {
            return Err(Failure::new(
                "That is Blink itself. To use it, sign in: blinkcode login",
                Exit::Usage,
            ));
        }
        here.config.policy().provider(&plan.id)?;
        let endpoint = endpoint(&here.config, &plan)?;
        Ok(Self { here: Arc::clone(here), plan, endpoint, key: None, models: Vec::new() })
    }

    fn holder(&self) -> Holder<'_> {
        Holder { here: &self.here, plan: &self.plan, endpoint: &self.endpoint }
    }

    /// Looks where a key could be already. `true` when one is needed and there is none.
    pub async fn wants_key(&mut self) -> Result<bool, Failure> {
        self.key = self.holder().find().await?;
        Ok(self.key.is_none() && self.holder().needs_one())
    }

    /// A key somebody just gave. It is saved with everything else.
    pub fn take_key(&mut self, secret: Secret) -> Result<(), Failure> {
        self.key = Some(self.holder().new_one(secret)?);
        Ok(())
    }

    /// Whether a key was given that is saved nowhere yet.
    pub fn has_new_key(&self) -> bool {
        self.key.as_ref().is_some_and(|key| key.source == Source::New)
    }

    /// Asks the address what it is, and corrects the entry by its answer.
    pub async fn look(&mut self) -> Result<(), Trouble> {
        let seen = look::ask(&self.here, &self.endpoint, self.key.as_ref().map(|key| &key.secret)).await?;
        let plan = &mut self.plan;
        plan.has_key = self.key.is_some();
        look::correct(plan, &self.endpoint, &seen);
        self.models = seen.models;
        // What the address says about its models needs no line in the settings.
        if !self.models.is_empty() {
            plan.entry.remove("models");
            let unlisted = plan.models.iter().filter(|id| !look::has(&self.models, id));
            let words = "is not in its list of models, so it was left out.";
            plan.notes.extend(unlisted.map(|id| format!("{id} {words}")));
            plan.models = self.models.iter().map(|model| model.id.clone()).collect();
        }
        Ok(())
    }

    /// A model for new sessions. One the address doesn't list is taken only when it lists none.
    pub fn choose(&mut self, model: &str) -> Result<(), Failure> {
        if look::has(&self.models, model) {
            return Ok(());
        }
        if !self.models.is_empty() {
            let words =
                format!("{} has no model named {model}. Its models: blinkcode models", self.plan.title);
            return Err(Failure::new(words, Exit::Usage));
        }
        self.plan.models.retain(|known| known != model);
        self.plan.models.insert(0, model.to_owned());
        self.plan.entry.insert("models".into(), json!(self.plan.models));
        Ok(())
    }

    /// Saves a new key, the entry, and the model for new sessions, or nothing of it.
    pub async fn save(&mut self, model: Option<&str>, in_file: bool) -> Result<(), Failure> {
        let was_there = self.here.config.settings().providers.contains_key(&self.plan.id);
        let new = self.key.as_ref().filter(|key| key.source == Source::New).map(|key| key.secret.clone());
        if let Some(secret) = &new {
            self.holder().save(secret, in_file).await?;
        }
        if let Err(failure) = self.write(model) {
            if new.is_some() && !was_there {
                self.holder().forget().await;
            }
            return Err(failure);
        }
        if let (Some(key), true) = (&mut self.key, new.is_some()) {
            key.source = Source::Saved(if in_file { "file" } else { "keychain" }.into());
        }
        Ok(())
    }

    fn write(&self, model: Option<&str>) -> Result<(), Failure> {
        let config = &self.here.config;
        if !self.plan.entry.is_empty() {
            let tried = config.for_session(&self.plan.edits())?;
            if let Some(own) = tried.settings().providers.get(&self.plan.id) {
                config.save_provider(&self.plan.id, own)?;
            }
        }
        if let Some(model) = model {
            let model = json!(format!("{}:{model}", self.plan.id));
            config.write(Level::User, &[Edit::Set(vec!["model".into()], model)])?;
        }
        Ok(())
    }
}

/// The address with everything the settings would say about it.
pub fn endpoint(config: &Config, plan: &Plan) -> Result<Endpoint, Failure> {
    let tried = config.for_session(&plan.edits())?;
    other_provider(&tried, &plan.id)
        .ok_or_else(|| Failure::new(format!("{} has no address.", plan.title), Exit::Usage))
}
