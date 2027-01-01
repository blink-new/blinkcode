//! The models that answer when the first one can't.

use std::sync::Arc;

use blinkcode_config::Config;
use blinkcode_models::{Client, Fallback};

use super::{BLINK, Draft, Failure, Ground, Notes, connect, other_provider, payer::Payer, usage};
use crate::headless::args::RunArgs;

pub async fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let (provider, notes) = (&ground.provider, &ground.notes);
    let found = find(ground.cli, &ground.config, notes, (&provider.name, &provider.client)).await;
    let named = ground.cli.profile.as_deref();
    // There is one also when Blink only stands in, so that a sign-out reaches it. Without it the session
    // works as well, and only the help after a refused key is missing.
    draft.handles.payer = Payer::of(
        &provider.client,
        &found,
        &provider.net,
        &ground.config,
        named,
        &notes.live,
        &draft.handles.who_pays,
    )
    .ok()
    .flatten();
    if let Some((client, _)) = found.iter().find(|(client, _)| client.endpoint().id == BLINK) {
        // Nobody else sets it.
        draft.handles.stands_in_at_blink.set(client.clone()).ok();
    }
    draft.parts.model = Arc::new(Fallback::new(draft.handles.providers.clone(), found));
}

/// Those of the settings, each with the name its provider knows the model by, in their order. One that can't
/// be used here is left out and named: it must not keep anybody from working with the first.
async fn find(
    cli: &RunArgs,
    config: &Config,
    notes: &Notes,
    (main, client): (&str, &Client),
) -> Vec<(Client, String)> {
    let mut found = Vec::new();
    for named in &config.settings().fallback_models {
        let elsewhere = named.split_once(':').is_some_and(|(name, _)| other_provider(config, name).is_some());
        if main == BLINK && !elsewhere {
            // The same account, so the same connections, and nothing is said twice.
            let named = client.full_name(named);
            match config.policy().model(main, client.name_there(&named)) {
                Ok(()) => found.push((client.clone(), named)),
                Err(refusal) => notes.set_up(format!("{named} can't stand in: {refusal}")),
            }
            continue;
        }
        let usable = async {
            let provider = connect(cli, config, named, notes).await?;
            let there = provider.client.name_there(&provider.model);
            config.policy().model(&provider.name, there).map_err(usage)?;
            match provider.client.retention_problem(&provider.model) {
                Some(problem) => Err(usage(problem)),
                None => Ok::<_, Failure>(provider),
            }
        };
        match usable.await {
            Ok(provider) => found.push((provider.client, provider.model)),
            Err(failure) => notes.set_up(format!("{named} can't stand in: {}", failure.message)),
        }
    }
    found
}
