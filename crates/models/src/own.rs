//! What a person or their company set, for one model or for all.

use blinkcode_protocol::model::Effort;
use serde_json::{Map, Value};

use crate::{Format, Prices};

/// Settings for one model. What is absent is up to the model's profile and its provider.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Own {
    /// What the provider calls it, where that differs.
    pub name: Option<String>,
    /// The form of requests to it, where its server has models of several makers.
    pub format: Option<Format>,
    /// One that is only tried first. Where the server refuses it, that of the endpoint is used.
    pub tries: Option<Format>,
    pub effort: Option<Effort>,
    pub context_window: Option<u64>,
    pub max_output: Option<u64>,
    /// The words for effort it takes.
    pub efforts: Option<Vec<String>>,
    pub images: Option<bool>,
    pub pdfs: Option<bool>,
    pub tools: Option<bool>,
    pub temperature: Option<f32>,
    /// They replace those of the list, and what the provider says a call cost: a contract can
    /// have other prices than either.
    pub prices: Option<Prices>,
    /// Fields of the request, each in place of ours with that name.
    pub fields: Map<String, Value>,
}

/// The conversation itself. Without it nothing here would work.
const OURS: [&str; 7] = ["model", "stream", "messages", "input", "instructions", "system", "tools"];

impl Own {
    /// Puts the fields into a request.
    pub(crate) fn add_to(&self, body: &mut Map<String, Value>) {
        let allowed = self.fields.iter().filter(|(name, _)| !OURS.contains(&name.as_str()));
        body.extend(allowed.map(|(name, value)| (name.clone(), value.clone())));
    }

    /// Those that can't be set, in words for the person.
    pub(crate) fn complaint(&self, model: &str) -> Option<String> {
        let names: Vec<&str> =
            self.fields.keys().map(String::as_str).filter(|name| OURS.contains(name)).collect();
        (!names.is_empty()).then(|| {
            format!(
                "The settings of {model} can't set {}: that is the conversation itself.",
                names.join(", ")
            )
        })
    }
}
