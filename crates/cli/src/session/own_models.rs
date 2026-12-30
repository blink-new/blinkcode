//! What the settings say about single models, in the form the models crate takes.

use std::{collections::BTreeMap, sync::Arc};

use blinkcode_config::{Config, ModelSettings};
use blinkcode_models::{ClientOptions, Own, Prices, Rates};

use super::Notes;

pub fn options(config: &Config, notes: &Notes) -> ClientOptions {
    let settings = config.settings();
    let own: BTreeMap<String, Own> =
        settings.models.iter().map(|(name, model)| (name.clone(), own(name, model, notes))).collect();
    ClientOptions {
        cache_folder: Some(config.paths().data.join("cache")),
        effort: settings.effort,
        own: Arc::new(own),
        ..ClientOptions::default()
    }
}

fn own(name: &str, model: &ModelSettings, notes: &Notes) -> Own {
    let price = &model.price;
    let prices = match (price.input, price.output) {
        (Some(input), Some(output)) => Some(Prices {
            base: Rates { input, output, cache_read: price.cached_input, cache_write: price.cache_write },
            tiers: Vec::new(),
        }),
        (None, None) if price.cached_input.is_none() && price.cache_write.is_none() => None,
        _ => {
            notes.add(format!(
                "The price of {name} in the settings needs both `input` and `output`, so it is not used."
            ));
            None
        }
    };
    Own {
        effort: model.effort,
        context_window: model.context_window,
        temperature: model.temperature.map(|temperature| temperature as f32),
        prices,
        fields: model.extra_fields.clone().into_iter().collect(),
    }
}
