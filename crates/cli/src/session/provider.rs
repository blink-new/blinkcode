//! Who answers: the account or another provider, its key, and the client for its models.

use std::sync::Arc;

use blinkcode_account::{
    ActiveProfile, Environment, Hosts, KeyRequest, NoKey, Profiles, ProviderKeyError, ProviderKeySource,
    choose_key,
};
use blinkcode_config::Config;
use blinkcode_models::{Client, Endpoint, Key};
use blinkcode_net::Net;
use blinkcode_protocol::Secret;
use blinkcode_tools::{BlinkSearch, SearchProvider};

<<<<<<< HEAD
use super::{Failure, Notes, company, usage};
use crate::{exit::Exit, headless::args::RunArgs};
=======
use super::{Failure, Notes, own_models, usage};
use crate::{exit::Exit, headless::args::RunArgs, provider_key};
>>>>>>> ff7e731a

pub struct Provider {
    pub name: String,
    /// The name of the model at this provider.
    pub model: String,
    pub client: Client,
    pub key: Option<Secret>,
    pub key_source: String,
    pub net: Net,
    /// The search that belongs to the account.
    pub search: Vec<Arc<dyn SearchProvider>>,
}

/// `provider:model` names a provider of the settings or a built-in one. Everything else is a
/// model of the Blink gateway, whose names have a slash before any colon.
pub async fn connect(
    cli: &RunArgs,
    config: &Config,
    named: &str,
    notes: &Notes,
) -> Result<Provider, Failure> {
    let net = Net::new(blinkcode_net::Settings::from_env());
    let environment = Environment::of_this_process();
    // Before any command runs, also when this session needs none of these keys.
    if let (_, Some(trouble)) = provider_key::saved(&environment, config.paths()) {
        notes.add(trouble);
    }
    let options = own_models::options(cli, config);
    if let Some((name, model)) = named.split_once(':')
        && let Some(mut endpoint) = other_provider(config, name)
    {
        config.policy().provider(name).map_err(usage)?;
<<<<<<< HEAD
        company::keeps_nothing(config, &endpoint, model).map_err(usage)?;
        let (key, key_source) = provider_key(config, &environment, &endpoint, notes).await?;
=======
        let (key, key_source) = key_of(config, &environment, &endpoint, notes).await?;
>>>>>>> ff7e731a
        if let Some(key) = &key {
            endpoint = endpoint.with_key(key.clone());
        }
        let client = Client::new(endpoint, net.clone(), options);
        let (name, model) = (name.into(), model.into());
        return Ok(Provider { name, model, client, key, key_source, net, search: Vec::new() });
    }
    company::keeps_nothing(config, &Endpoint::blink(), named).map_err(usage)?;
    let hosts = Hosts::from_environment(&environment).map_err(usage)?;
    let profiles = Profiles::of_this_person().map_err(usage)?;
    let active = ActiveProfile::at(config.paths().data.join("profile")).get().map_err(usage)?;
    let request = KeyRequest { key: None, profile: cli.profile.clone(), active };
    let chosen = choose_key(&request, &environment, &profiles).map_err(|error| {
        let exit = if matches!(error, NoKey::File(_)) { Exit::Usage } else { Exit::SignIn };
        Failure { exit, message: error.to_string() }
    })?;
    if !chosen.passed_over.is_empty() {
        notes.add(chosen.explain());
    }
    config.policy().workspace(chosen.workspace_id.as_deref().unwrap_or("of this key")).map_err(usage)?;
    let mut endpoint = Endpoint::blink().with_key(chosen.key.clone());
    endpoint.base_url = hosts.ai("").to_string().trim_end_matches('/').to_owned();
    endpoint.account = chosen.workspace_id;
    let (origin, key) = (hosts.ai("").origin().ascii_serialization(), chosen.key.clone());
    let search = BlinkSearch::new(net.clone(), &origin, move || Some(key.clone()));
    let client = Client::new(endpoint, net.clone(), options);
    Ok(Provider {
        name: "blink".into(),
        model: client.full_name(named),
        client,
        key: Some(chosen.key),
        key_source: chosen.source.to_string(),
        net,
        search: vec![Arc::new(search)],
    })
}

/// The key of another provider and where it came from: a variable, else what was saved.
async fn key_of(
    config: &Config,
    environment: &Environment,
    endpoint: &Endpoint,
    notes: &Notes,
) -> Result<(Option<Secret>, String), Failure> {
    let none_needed = || Ok((None, "none needed".to_owned()));
    let variables = match &endpoint.key {
        Key::Env(variables) => variables.as_slice(),
        // An address of the person's own: it may want a key, and then they have saved one.
        Key::None if Endpoint::preset(&endpoint.id).is_none() => &[],
        _ => return none_needed(),
    };
    for name in variables {
        if let Some(key) = environment.get(name) {
            return Ok((Some(Secret::new(key)), name.clone()));
        }
    }
    let home = endpoint
        .base_url
        .parse()
        .map_err(|error| usage(format!("The address of {} can't be used: {error}", endpoint.title())))?;
    let (saved, _) = provider_key::saved(environment, config.paths());
    let key = match saved.get(&endpoint.id, &ProviderKeySource::Auto, &home).await {
        Ok(key) => key,
        Err(error) if variables.is_empty() && !matches!(error, ProviderKeyError::BlinkKey(_)) => {
            return none_needed();
        }
        Err(error) => return Err(Failure { exit: Exit::SignIn, message: error.to_string() }),
    };
    if let Some(text) = &key.note {
        notes.add(text.clone());
    }
    Ok((Some(key.secret().clone()), key.source))
}

/// A line of a person's settings, as their shell runs it.
fn shell(line: &str) -> Vec<String> {
    let start = if cfg!(windows) { ["cmd", "/C"] } else { ["sh", "-c"] };
    start.into_iter().chain([line]).map(str::to_owned).collect()
}

pub fn other_provider(config: &Config, name: &str) -> Option<Endpoint> {
    use blinkcode_config::Protocol;
    use blinkcode_models::Format;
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
        if let Some(protocol) = own.protocol {
            endpoint.formats = vec![match protocol {
                Protocol::Chat => Format::Chat,
                Protocol::Responses => Format::Responses,
                Protocol::Messages => Format::Messages,
            }];
        }
        if let Some(variable) = &own.api_key_env {
            endpoint.key = Key::Env(vec![variable.clone()]);
        }
        endpoint.headers.extend(own.headers.clone());
        if let Some(line) = &own.headers_helper {
            endpoint.headers_command = shell(line);
        }
        endpoint.idle_seconds = own.idle_timeout_ms.map_or(endpoint.idle_seconds, |ms| ms.div_ceil(1_000));
        endpoint.parallel = own.parallel.and_then(|most| usize::try_from(most).ok());
    }
    Some(endpoint)
}
