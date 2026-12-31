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

use super::{Failure, Notes, company, other_provider, own_models, own_providers, usage};
use crate::{exit::Exit, first, headless::args::RunArgs, provider_key};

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
    if let Some((name, _)) = named.split_once(':')
        && let Some(why) = own_providers::complaint(config, name)
    {
        return Err(usage(why));
    }
    // Before any command runs, also when this session needs none of these keys.
    if let (_, Some(trouble)) = provider_key::saved(&environment, config.paths()) {
        notes.set_up(trouble);
    }
    if let Some((name, model)) = named.split_once(':')
        && let Some(mut endpoint) = other_provider(config, name)
    {
        let options = own_models::options(cli, config, name);
        config.policy().provider(name).map_err(usage)?;
        let own = config.settings().providers.get(name).and_then(|own| own.models.get(model));
        let there = own.and_then(|own| own.id.as_deref()).unwrap_or(model);
        company::keeps_nothing(config, &endpoint, there).map_err(usage)?;
        let (key, key_source) = key_of(config, &environment, &endpoint, notes).await?;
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
    let chosen = match choose_key(&request, &environment, &profiles) {
        Ok(chosen) => chosen,
        Err(NoKey::SignedOut) => {
            return Err(Failure { exit: Exit::SignIn, message: first::for_a_script(config).await });
        }
        Err(error) => {
            let exit = if matches!(error, NoKey::File(_)) { Exit::Usage } else { Exit::SignIn };
            return Err(Failure { exit, message: error.to_string() });
        }
    };
    if !chosen.passed_over.is_empty() {
        notes.set_up(chosen.explain());
    }
    config.policy().workspace(chosen.workspace_id.as_deref().unwrap_or("of this key")).map_err(usage)?;
    let mut endpoint = Endpoint::blink().with_key(chosen.key.clone());
    let address = hosts.ai("").to_string().trim_end_matches('/').to_owned();
    if address != endpoint.base_url {
        // Whatever stands there may not unpack.
        endpoint.dialect.gzip_up_to = None;
        endpoint.base_url = address;
    }
    endpoint.account = chosen.workspace_id;
    let origin = hosts.ai("").origin().ascii_serialization();
    let client = Client::new(endpoint, net.clone(), own_models::options(cli, config, "blink"));
    // After another sign-in the search is on its account, too.
    let payer = client.clone();
    let search = BlinkSearch::new(net.clone(), &origin, move || payer.signed_in_key());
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
    if let Some(key) = provider_key::of_this_run(&endpoint.id) {
        return Ok((Some(key), "what you pasted".into()));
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
        notes.set_up(text.clone());
    }
    Ok((Some(key.secret().clone()), key.source))
}
