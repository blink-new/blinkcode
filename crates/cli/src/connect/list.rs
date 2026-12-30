//! What is connected, and what could be with one more word.

use blinkcode_account::{KeyRequest, ProviderKeySource, choose_key};
use blinkcode_models::Endpoint;
use blinkcode_net::Net;
use serde_json::json;

use super::found::{self, Place};
use crate::{
    account::{Failure, Here},
    exit::Exit,
    out, provider_key,
    session::other_provider,
};

/// `blinkcode connect --list`
pub async fn all(here: &Here, as_json: bool) -> Result<Exit, Failure> {
    let mut rows: Vec<(String, String, String)> = Vec::new();
    let request = KeyRequest { key: None, profile: None, active: here.active.get()? };
    if let Ok(chosen) = choose_key(&request, &here.environment, &here.profiles) {
        rows.push(("blink".into(), "Blink".into(), format!("signed in with {}", chosen.source)));
    }
    let (keys, _) = provider_key::saved(&here.environment, here.config.paths());
    let found =
        found::find(&here.environment, &here.config, &Net::new(blinkcode_net::Settings::from_env())).await;
    let own = here.config.settings().providers.keys().cloned();
    let others = Endpoint::presets().iter().map(|preset| preset.id.clone()).filter(|id| id != "blink");
    let mut names: Vec<String> = own.collect();
    let known: Vec<String> = others.filter(|id| !names.contains(id)).collect();
    names.extend(known);
    for name in names {
        let Some(endpoint) = other_provider(&here.config, &name) else { continue };
        let is_own = here.config.settings().providers.contains_key(&name);
        let place = found.iter().find(|found| found.id == name && found.is_ready);
        let kept = match endpoint.base_url.parse() {
            Ok(home) if place.is_none() => keys.get(&name, &ProviderKeySource::Keychain, &home).await.ok(),
            _ => None,
        };
        let words = match (place, kept) {
            (Some(found), _) => found.place.words(None),
            (None, Some(key)) if key.source == "keychain" => "key in the system keychain".into(),
            (None, Some(_)) => "key in a private file".into(),
            (None, None) if is_own => match &endpoint.key {
                blinkcode_models::Key::Env(names)
                    if !names.iter().any(|name| here.environment.get(name).is_some()) =>
                {
                    format!("{} is not set", names.join(" or "))
                }
                blinkcode_models::Key::Env(names) => format!("key in {}", names.join(" or ")),
                _ => format!("at {}", endpoint.base_url),
            },
            (None, None) => continue,
        };
        rows.push((name, endpoint.title().to_owned(), words));
    }
    if as_json {
        let list: Vec<_> =
            rows.iter().map(|(id, name, how)| json!({"provider": id, "name": name, "how": how})).collect();
        out::line(&json!({ "providers": list }).to_string());
        return Ok(Exit::Done);
    }
    if rows.is_empty() {
        out::note(
            "No provider is connected. Sign in to Blink with `blinkcode login`, or see: blinkcode connect",
        );
        return Ok(Exit::Done);
    }
    table(rows.iter().map(|(id, _, how)| (id.as_str(), how.as_str())));
    Ok(Exit::Done)
}

/// `blinkcode connect` alone: what is here, and the next word for each.
pub async fn found(here: &Here, as_json: bool) -> Result<Exit, Failure> {
    let net = Net::new(blinkcode_net::Settings::from_env());
    let all = found::find(&here.environment, &here.config, &net).await;
    if as_json {
        out::line(&json!({ "found": all }).to_string());
        return Ok(Exit::Done);
    }
    let home = here.config.paths().home.clone();
    let rows: Vec<(String, String)> =
        all.iter().map(|found| (found.id.clone(), found.place.words(home.as_deref()))).collect();
    if rows.is_empty() {
        out::line("Nothing was found on this computer.");
    } else {
        out::line("Found on this computer:");
        table(rows.iter().map(|(id, how)| (id.as_str(), how.as_str())));
    }
    let ready = all.iter().find(|found| found.is_ready);
    if let Some(found) = ready {
        out::note(&format!(
            "\nThose with a key or a server work already: blinkcode --model {}:NAME",
            found.id
        ));
    }
    if let Some(found) = all.iter().find(|found| matches!(found.place, Place::Settings { .. })) {
        out::note(&format!("To take one over from another tool: blinkcode connect {}", found.id));
    }
    out::note(
        "\nEvery model with one balance: blinkcode login\nAny other provider: blinkcode connect ADDRESS, or put \
         `blinkcode connect` in front of a curl example from its documentation.",
    );
    Ok(Exit::Done)
}

fn table<'a>(rows: impl Iterator<Item = (&'a str, &'a str)> + Clone) {
    let width = rows.clone().map(|(id, _)| id.chars().count()).max().unwrap_or_default();
    for (id, how) in rows {
        out::line(&format!("  {id:<width$}  {how}"));
    }
}
