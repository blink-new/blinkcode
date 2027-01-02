//! Who answers: the account or another provider, its key, and the client for its models.

use std::sync::Arc;

use blinkcode_account::{Environment, Hosts, NoKey, Wanted};
use blinkcode_config::Config;
use blinkcode_models::Client;
use blinkcode_net::Net;
use blinkcode_tools::{BlinkSearch, SearchProvider};

use super::{BLINK, Failure, Notes, other_provider, own_models, own_providers, printed, usage};
use crate::{
    blink_key::{self, Chosen},
    exit::Exit,
    first,
    headless::args::RunArgs,
    provider_key::{self, Found},
};

pub struct Provider {
    pub name: String,
    /// The name of the model at this provider.
    pub model: String,
    pub client: Client,
    pub key_source: String,
    pub net: Net,
    /// The usual model, because the one that was chosen for all sessions is gone.
    pub is_stand_in: bool,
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
    connect_for(Wanted::Now, &Net::new(blinkcode_net::Settings::from_env()), cli, config, named, notes).await
}

/// The same over connections that others use, too.
pub async fn connect_for(
    wanted: Wanted,
    net: &Net,
    cli: &RunArgs,
    config: &Config,
    named: &str,
    notes: &Notes,
) -> Result<Provider, Failure> {
    let net = net.clone();
    let environment = Environment::of_this_process();
    if let Some((name, _)) = named.split_once(':')
        && let Some(why) = own_providers::complaint(config, name)
    {
        return Err(usage(why));
    }
    // Before any command runs, also when this session needs none of these keys.
    if let (_, Some(trouble)) = provider_key::saved(&environment, config) {
        notes.set_up(trouble);
    }
    let options = |provider: &str| {
        let mut options = own_models::options(cli, config, provider);
        options.masker = notes.masker.clone();
        options.prints = Some(printed::by(config, provider, &notes.live));
        options
    };
    let of_blink = named.strip_prefix("blink:");
    if of_blink.is_none()
        && let Some((name, model)) = named.split_once(':')
        && let Some(mut endpoint) = other_provider(config, name)
    {
        config.policy().provider(name).map_err(usage)?;
        let found = provider_key::of(config, &environment, &endpoint, wanted).await;
        let Found { key, source: key_source, note, reads } =
            found.map_err(|failure| Failure { exit: failure.exit, message: failure.words })?;
        note.into_iter().for_each(|text| notes.set_up(text));
        if let Some(key) = &key {
            endpoint = endpoint.with_key(key.clone());
        }
        let client = Client::new(endpoint, net.clone(), options(name));
        if let (Some(key), Some(reads)) = (key, reads) {
            client.with_saved_key(key, reads);
        }
        let (name, model) = (name.into(), model.into());
        return Ok(Provider { name, model, client, key_source, net, is_stand_in: false, search: Vec::new() });
    }
    let hosts = Hosts::from_environment(&environment).map_err(usage)?;
    let chosen = match blink_key::chosen(config, cli.profile.as_deref()) {
        Ok(chosen) => chosen,
        Err(NoKey::SignedOut) => {
            return Err(Failure { exit: Exit::SignIn, message: first::for_a_script(config).await });
        }
        Err(error) => {
            let exit = if matches!(error, NoKey::File(_)) { Exit::Usage } else { Exit::SignIn };
            return Err(Failure { exit, message: error.to_string() });
        }
    };
    config.policy().workspace(chosen.workspace_id().unwrap_or("of this key")).map_err(usage)?;
    let key_source = chosen.source().to_string();
    let mut endpoint = own_providers::blink(config, &hosts);
    let is_printed = matches!(chosen, Chosen::Helper);
    if let Chosen::Key(chosen) = chosen {
        if !chosen.passed_over.is_empty() {
            notes.set_up(chosen.explain());
        }
        endpoint = endpoint.with_key(chosen.key);
        endpoint.account = chosen.workspace_id;
    }
    let origin = hosts.ai("").origin().ascii_serialization();
    let client = Client::new(endpoint, net.clone(), options(BLINK));
    if is_printed {
        client.sign_in_by(blink_key::renews(config, &notes.live));
    }
    // After another sign-in the search is on its account, too.
    let payer = client.clone();
    let search = BlinkSearch::new(net.clone(), &origin, move |was_refused| {
        let payer = payer.clone();
        async move {
            let key = payer.key_to_send(was_refused).await.map_err(|error| error.to_string())?;
            key.ok_or_else(|| "not signed in".into())
        }
    });
    Ok(Provider {
        name: BLINK.into(),
        model: client.full_name(of_blink.unwrap_or(named)),
        client,
        key_source,
        net,
        is_stand_in: false,
        search: vec![Arc::new(search)],
    })
}
