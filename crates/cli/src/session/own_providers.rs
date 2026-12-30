//! The places a person gets models from besides Blink, as their settings describe them.

use std::collections::BTreeMap;

use blinkcode_config::{Config, Protocol, Provider};
use blinkcode_models::{Endpoint, Format, Key};

/// The conversation itself, which no setting replaces.
const OURS: [&str; 7] = ["model", "stream", "messages", "input", "instructions", "system", "tools"];

pub fn other_provider(config: &Config, name: &str) -> Option<Endpoint> {
    let own = config.settings().providers.get(name);
    let mut endpoint = match (Endpoint::preset(name), own.and_then(|own| own.base_url.as_ref())) {
        (Some(preset), None) => preset,
        (Some(preset), Some(url)) => preset.moved_to(url),
        (None, Some(url)) if own.is_some_and(|own| own.protocol == Some(Protocol::Messages)) => {
            Endpoint::anthropic_compatible(name, url)
        }
        (None, Some(url)) => Endpoint::openai_compatible(name, url),
        (None, None) => return None,
    };
    if let Some(own) = own {
        adjust(&mut endpoint, own);
    }
    Some(endpoint)
}

fn adjust(endpoint: &mut Endpoint, own: &Provider) {
    if let Some(protocol) = own.protocol {
        endpoint.formats = vec![match protocol {
            Protocol::Chat => Format::Chat,
            Protocol::Responses => Format::Responses,
            Protocol::Messages => Format::Messages,
        }];
    }
    if let Some(name) = &own.name {
        endpoint.name.clone_from(name);
    }
    if let Some(variable) = &own.api_key_env {
        endpoint.key = Key::Env(vec![variable.clone()]);
    }
    if let Some(name) = &own.key_header {
        // In this one a key always stands behind `Bearer`.
        endpoint.key_header = (!name.eq_ignore_ascii_case("authorization")).then(|| name.clone());
    }
    endpoint.query.extend(own.query.clone());
    endpoint.headers.extend(own.headers.clone());
    let fields = own.extra_fields.iter().filter(|(name, _)| !OURS.contains(&name.as_str()));
    endpoint.dialect.body.extend(fields.map(|(name, value)| (name.clone(), value.clone())));
    if own.list_models == Some(false) {
        endpoint.models_url = Some(String::new());
    }
    if let Some(line) = &own.headers_helper {
        endpoint.headers_command = super::shell(line);
    }
    endpoint.idle_seconds = own.idle_timeout_ms.map_or(endpoint.idle_seconds, |ms| ms.div_ceil(1_000));
    endpoint.parallel = own.parallel.and_then(|most| usize::try_from(most).ok());
    if let Some(wait) = own.start_timeout_ms {
        endpoint.first_byte_seconds = wait.div_ceil(1000).max(1);
    }
}

/// Why a provider of the settings can't be used at all.
pub fn complaint(config: &Config, name: &str) -> Option<String> {
    let is_there = config.settings().providers.contains_key(name);
    (is_there && other_provider(config, name).is_none()).then(|| {
        format!("The provider `{name}` in the settings has no `baseUrl`, so nobody knows where it is.")
    })
}

/// What a person calls the models of a provider, and what the provider calls them.
pub fn names(config: &Config, provider: &str) -> BTreeMap<String, String> {
    let own = config.settings().providers.get(provider);
    let models = own.into_iter().flat_map(|own| &own.models);
    models.filter_map(|(name, model)| Some((name.clone(), model.id.clone()?))).collect()
}

pub fn at_provider(config: &Config, provider: &str, model: &str) -> String {
    names(config, provider).remove(model).unwrap_or_else(|| model.to_owned())
}

/// What a person wrote about their providers and this version doesn't do, one line each.
pub fn problems(config: &Config) -> Vec<String> {
    let mut found = Vec::new();
    for (name, own) in &config.settings().providers {
        found.extend(complaint(config, name));
        let models: Vec<_> = own.models.values().collect();
        let not_yet = [
            ("compatibility", !own.compatibility.is_empty()),
            ("models.name", models.iter().any(|model| model.name.is_some())),
            ("models.efforts", models.iter().any(|model| model.efforts.is_some())),
            ("models.images", models.iter().any(|model| model.images.is_some())),
            ("models.pdfs", models.iter().any(|model| model.pdfs.is_some())),
            ("models.tools", models.iter().any(|model| model.tools.is_some())),
        ];
        let not_yet: Vec<_> = not_yet.iter().filter(|(_, is_set)| *is_set).map(|(key, _)| *key).collect();
        if !not_yet.is_empty() {
            found.push(format!(
                "This version doesn't use these settings of the provider `{name}` yet: {}.",
                not_yet.join(", ")
            ));
        }
        let ours: Vec<_> = own.extra_fields.keys().filter(|field| OURS.contains(&field.as_str())).collect();
        if !ours.is_empty() {
            let ours: Vec<_> = ours.into_iter().map(String::as_str).collect();
            found.push(format!(
                "The settings of the provider `{name}` can't set {}: that is the conversation itself.",
                ours.join(", ")
            ));
        }
    }
    found
}
