//! The models a person can use right now: those of every provider they have a key for.

use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, SystemTime},
};

use blinkcode_api::ModelError;
use blinkcode_config::Config;
use blinkcode_models::{Endpoint, ModelInfo};
use tokio::task::JoinSet;

use super::{BLINK, Notes, connect, other_provider};
use crate::{exit::Exit, headless::args::RunArgs};

/// A server on this computer answers at once.
const LOCAL_PATIENCE: Duration = Duration::from_secs(1);

pub struct Offered {
    pub provider: String,
    /// What the person calls it, or its maker.
    pub title: String,
    /// Those the person wrote into the settings, by the names in `models`.
    pub own: BTreeSet<String>,
    /// What `--model` takes, and what is known about it.
    pub models: Vec<(String, ModelInfo)>,
    /// They run on this computer, where nothing has a price.
    pub is_local: bool,
    /// While `zeroRetention` is on: a gateway that asks the providers behind it.
    pub asks_behind: bool,
    /// Why the list is empty or may be old.
    pub problem: Option<String>,
    /// Those of `own` that the provider doesn't name, although it names others.
    pub unlisted: Vec<String>,
}

/// What has been answered so far, in the order of the whole.
pub struct SoFar<'a> {
    pub offered: Vec<&'a Offered>,
    /// Blink hasn't answered yet.
    pub waits_for_blink: bool,
}

/// Asks every provider at once. One without a key is not there. `tell` hears of each answer as it comes, so one
/// that is slow holds up nobody's models but its own. Blink stands first, and then they go by their names.
pub async fn offered(cli: &RunArgs, config: &Config, mut tell: impl FnMut(SoFar<'_>)) -> Vec<Offered> {
    let own = config.settings().providers.keys().cloned();
    let known = Endpoint::presets().iter().map(|preset| preset.id.clone());
    let mut names: BTreeSet<String> = own.chain(known).collect();
    names.remove(BLINK);
    let (cli, config) = (Arc::new(cli.clone()), Arc::new(config.clone()));
    let is_allowed = |name: &String| config.policy().provider(name).is_ok();
    let names: Vec<String> = std::iter::once(BLINK.to_owned()).chain(names).filter(is_allowed).collect();
    let mut answers: Vec<Option<Offered>> = names.iter().map(|_| None).collect();
    let mut waits_for_blink = names.first().is_some_and(|name| name == BLINK);
    let mut asked = JoinSet::new();
    for (at, name) in names.into_iter().enumerate() {
        let (cli, config) = (Arc::clone(&cli), Arc::clone(&config));
        asked.spawn(async move { (at, name == BLINK, of(&cli, &config, name).await) });
    }
    while let Some(answer) = asked.join_next().await {
        let Ok((at, is_blink, answer)) = answer else { continue };
        waits_for_blink &= !is_blink;
        if is_blink || answer.is_some() {
            answers[at] = answer;
            tell(SoFar { offered: answers.iter().flatten().collect(), waits_for_blink });
        }
    }
    answers.into_iter().flatten().collect()
}

/// What this provider calls the model somebody named, if it is one of its own.
fn at<'a>(config: &Config, provider: &str, name: &'a str) -> Option<&'a str> {
    match name.split_once(':') {
        Some((named, id)) if named == BLINK || other_provider(config, named).is_some() => {
            (named == provider).then_some(id)
        }
        _ => (provider == BLINK).then_some(name),
    }
}

/// One of them. None when it isn't set up and nobody named it in the settings.
pub async fn of(cli: &RunArgs, config: &Config, provider: String) -> Option<Offered> {
    let own = config.settings().providers.get(&provider);
    let prefix = if provider == BLINK { String::new() } else { format!("{provider}:") };
    // What is said about a key is for a session, not for a list.
    let notes = Notes::new(true);
    let client = match connect(cli, config, &prefix, &notes).await {
        Ok(connected) => connected.client,
        Err(failure) if failure.exit == Exit::SignIn && own.is_none() => return None,
        Err(failure) => {
            return Some(Offered {
                title: provider.clone(),
                own: BTreeSet::new(),
                provider,
                models: Vec::new(),
                is_local: false,
                asks_behind: false,
                problem: Some(failure.message),
                unlisted: Vec::new(),
            });
        }
    };
    let asked = client.refresh_models();
    let problem = if provider != BLINK && own.is_none() && client.endpoint().is_local() {
        // A server nobody named may not be there, or be something else.
        tokio::time::timeout(LOCAL_PATIENCE, asked).await.ok()?.ok()?;
        None
    } else {
        asked.await.err()
    };
    let refused = matches!(problem, Some(ModelError::SignIn { .. }));
    let listed: BTreeSet<String> = client.catalog().list().iter().map(|model| model.id.clone()).collect();
    let is_missing = |name: &&String| !listed.is_empty() && !listed.contains(client.name_there(name));
    let unlisted = own.iter().flat_map(|own| own.models.keys()).filter(is_missing).cloned().collect();
    let mut known: Vec<ModelInfo> = client
        .catalog()
        .list()
        .iter()
        .map(|model| (*client.model(&model.id)).clone())
        .filter(|_| !refused)
        .collect();
    for (name, own) in own.iter().flat_map(|own| &own.models).filter(|_| !refused) {
        // It is there once, under the name the person gave it.
        known.retain(|model| model.id != *name && model.id != client.name_there(name));
        let mut model = (*client.model(name)).clone();
        model.id.clone_from(name);
        model.name.clone_from(own.name.as_ref().unwrap_or(name));
        known.push(model);
    }
    // Those the person names count as well, whether the provider lists them or not.
    let picked = config.settings().model_picker.iter().filter_map(|name| at(config, &provider, name));
    for id in picked.map(|id| client.full_name(id)) {
        if !refused && !known.iter().any(|model| model.id == id) {
            known.push((*client.model(&id)).clone());
        }
    }
    let now = SystemTime::now();
    known.retain(|model| {
        model.tools != Some(false)
            && model.unavailable.is_none()
            && !model.is_retired(now)
            && client.retention_problem(&model.id).is_none()
            && config.policy().model(&provider, client.name_there(&model.id)).is_ok()
    });
    let problem = problem.map(|error| error.to_string());
    let is_local = client.is_ones_own();
    if known.is_empty() && problem.is_none() {
        return None;
    }
    let models = known.into_iter().map(|model| (format!("{prefix}{}", model.id), model)).collect();
    let asks_behind = client.wants_zero_retention();
    let own = own.iter().flat_map(|own| own.models.keys()).map(|name| format!("{prefix}{name}")).collect();
    let title = client.endpoint().title().to_owned();
    Some(Offered { provider, title, own, models, is_local, asks_behind, problem, unlisted })
}
