//! What the settings say about single models, in the form the models crate takes.

use std::{collections::BTreeMap, sync::Arc};

use blinkcode_account::{Environment, Hosts};
use blinkcode_config::{Config, Level, ModelSettings, Price};
use blinkcode_models::{ClientOptions, ModelInfo, Own, Prices, Rates, ZeroRetention};
use blinkcode_protocol::Effort;
use serde_json::Value;

use super::{Notes, own_providers};
use crate::headless::args::RunArgs;

/// What of it can't be used, and why.
pub fn check(cli: &RunArgs, config: &Config, notes: &Notes) {
    let settings = config.settings();
    if let (Some(asked), Some(used)) = (&cli.model, &settings.model)
        && asked != used
    {
        notes.speak_up(format!("Ignoring --model {asked} because your company set {used}"));
    }
    own_providers::problems(config).into_iter().for_each(|text| notes.set_up(text));
    let of_providers = settings.providers.iter().flat_map(|(provider, own)| {
        own.models.iter().map(move |(name, model)| {
            let path = ["providers", provider, "models", name, "price"];
            (format!("{provider}:{name}"), &model.price, counted(config, &path, &model.price))
        })
    });
    let single = settings.models.iter().map(|(name, model)| {
        (name.clone(), &model.price, counted(config, &["models", name, "price"], &model.price))
    });
    for (name, price, counted) in single.chain(of_providers) {
        if *price != counted {
            notes.set_up(format!(
                "Ignoring your price for {name}. Only your company can set prices when it limits spending."
            ));
        } else if *price != Price::default() && prices(price).is_none() {
            notes.set_up(format!("Ignoring the incomplete price for {name}. Set both `input` and `output`."));
        }
    }
}

/// Under a limit of the company only what the company itself wrote.
fn counted(config: &Config, path: &[&str], price: &Price) -> Price {
    if !config.has_companys_limit() {
        return price.clone();
    }
    let by_company = |key: &str, rate: Option<f64>| {
        let origin = config.origin_at(&[path, &[key]].concat());
        rate.filter(|_| origin.is_some_and(|origin| origin.level == Level::Company))
    };
    Price {
        input: by_company("input", price.input),
        output: by_company("output", price.output),
        cached_input: by_company("cachedInput", price.cached_input),
        cache_write: by_company("cacheWrite", price.cache_write),
    }
}

/// The settings of the models of one provider, by the names they have here. What stands under
/// `models` counts more than what the provider's own entry says.
pub fn settings(config: &Config, provider: &str) -> BTreeMap<String, ModelSettings> {
    let settings = config.settings();
    let mut all: BTreeMap<String, ModelSettings> = BTreeMap::new();
    for (name, model) in settings.providers.get(provider).into_iter().flat_map(|own| &own.models) {
        let known = ModelSettings {
            context_window: model.context_window,
            max_output_tokens: model.max_output_tokens,
            price: counted(config, &["providers", provider, "models", name, "price"], &model.price),
            extra_fields: model.extra_fields.clone(),
            ..ModelSettings::default()
        };
        all.insert(name.clone(), known);
    }
    for (name, model) in &settings.models {
        let price = counted(config, &["models", name, "price"], &model.price);
        let name = name.strip_prefix(provider).and_then(|rest| rest.strip_prefix(':')).unwrap_or(name);
        let known = all.entry(name.to_owned()).or_default();
        let mut extra_fields = std::mem::take(&mut known.extra_fields);
        extra_fields.extend(model.extra_fields.clone());
        *known = ModelSettings {
            context_window: model.context_window.or(known.context_window),
            max_output_tokens: model.max_output_tokens.or(known.max_output_tokens),
            price: if price == Price::default() { known.price.clone() } else { price },
            extra_fields,
            ..model.clone()
        };
    }
    all
}

pub fn options(cli: &RunArgs, config: &Config, provider: &str) -> ClientOptions {
    let mut own: BTreeMap<String, Own> =
        settings(config, provider).iter().map(|(name, model)| (name.clone(), own(model))).collect();
    let settings = config.settings();
    for (name, model) in settings.providers.get(provider).into_iter().flat_map(|own| &own.models) {
        let own = own.entry(name.clone()).or_default();
        own.name.clone_from(&model.id);
        own.format = model.protocol.map(own_providers::format);
        own.tries = model.try_protocol.map(own_providers::format);
        own.max_output = model.max_output_tokens;
        own.efforts = model.efforts.as_ref().map(|all| all.iter().map(word).collect());
        (own.images, own.pdfs, own.tools) = (model.images, model.pdfs, model.tools);
    }
    ClientOptions {
        // A session that leaves nothing behind keeps no list of models either.
        cache_folder: (!cli.no_session_persistence).then(|| config.paths().data.join("cache")),
        effort: settings.effort,
        max_effort: settings.max_effort,
        zero_retention: zero_retention(config),
        own: Arc::new(own),
        ..ClientOptions::default()
    }
}

pub fn zero_retention(config: &Config) -> ZeroRetention {
    match (config.policy().zero_data_retention_only(), config.settings().zero_retention) {
        (true, _) => ZeroRetention::Required,
        (false, true) => ZeroRetention::Wanted,
        (false, false) => ZeroRetention::Off,
    }
}

/// Whether a model of Blink may be shown before anybody was asked.
pub fn may_be_shown(config: &Config, model: &ModelInfo) -> bool {
    Hosts::from_environment(&Environment::of_this_process()).is_ok_and(|hosts| {
        let endpoint = own_providers::blink(config, &hosts);
        zero_retention(config).problem(&endpoint, (&model.id, &model.id), model.keeps_nothing).is_none()
    })
}

fn own(model: &ModelSettings) -> Own {
    Own {
        effort: model.effort,
        context_window: model.context_window,
        temperature: model.temperature.map(|temperature| temperature as f32),
        prices: prices(&model.price),
        fields: model.extra_fields.clone().into_iter().collect(),
        ..Own::default()
    }
}

/// As providers write it.
fn word(effort: &Effort) -> String {
    match serde_json::to_value(effort) {
        Ok(Value::String(word)) if word != "off" => word,
        _ => "none".into(),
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
