//! What the settings say about single models, in the form the models crate takes.

use std::{collections::BTreeMap, sync::Arc};

use blinkcode_config::{Config, ModelSettings, Price};
use blinkcode_models::{ClientOptions, Own, Prices, Rates};

use super::Notes;
use crate::headless::args::RunArgs;

/// What of it can't be used, and why.
pub fn check(cli: &RunArgs, config: &Config, notes: &Notes) {
    let settings = config.settings();
    if let (Some(asked), Some(used)) = (&cli.model, &settings.model)
        && asked != used
    {
        notes.add(format!("--model {asked} is not used, because your company set {used}."));
    }
    for (name, model) in &settings.models {
        if model.price != Price::default() && prices(&model.price).is_none() {
            notes.add(format!(
                "The price of {name} in the settings needs both `input` and `output`, so it is not used."
            ));
        }
    }
}

pub fn options(cli: &RunArgs, config: &Config) -> ClientOptions {
    let settings = config.settings();
    let own: BTreeMap<String, Own> =
        settings.models.iter().map(|(name, model)| (name.clone(), own(model))).collect();
    ClientOptions {
        // A session that leaves nothing behind keeps no list of models either.
        cache_folder: (!cli.no_session_persistence).then(|| config.paths().data.join("cache")),
        effort: settings.effort,
        max_effort: settings.max_effort,
        zero_retention: settings.zero_retention,
        own: Arc::new(own),
        ..ClientOptions::default()
    }
}

fn own(model: &ModelSettings) -> Own {
    Own {
        effort: model.effort,
        name: model.name_at_provider.clone(),
        context_window: model.context_window,
        temperature: model.temperature.map(|temperature| temperature as f32),
        prices: prices(&model.price),
        fields: model.extra_fields.clone().into_iter().collect(),
        ..Own::default()
    }
}

fn prices(price: &Price) -> Option<Prices> {
    let base = Rates {
        input: price.input?,
        output: price.output?,
        cache_read: price.cached_input,
        cache_write: price.cache_write,
    };
    Some(Prices { base, tiers: Vec::new() })
}
