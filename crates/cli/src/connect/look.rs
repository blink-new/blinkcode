//! Asks an address what it is, and corrects what goes into the settings by its answer.

use std::collections::BTreeMap;

use blinkcode_models::{
    Endpoint, Format, ModelInfo,
    look::{self, Asked, Kind, Seen, Trouble},
};
use blinkcode_net::Net;
use blinkcode_protocol::Secret;
use serde_json::json;
use url::Url;

use super::plan::{Plan, word_for};
use crate::{account::Here, exit::Exit};

/// Headers for a key that the look sends by itself.
const USUAL: [&str; 2] = ["x-api-key", "authorization"];

/// What the address said. It costs nothing, and the key goes to this address alone.
pub async fn ask(here: &Here, endpoint: &Endpoint, key: Option<&Secret>) -> Result<Seen, Trouble> {
    let variable = |name: &str| here.environment.get(name).map(str::to_owned);
    let unset = |name: String| Trouble { kind: Kind::NoAddress, message: format!("Set {name} first.") };
    let address = endpoint.resolve(&endpoint.base_url, "", variable).map_err(unset)?;
    let base_url: Url = address
        .parse()
        .map_err(|_| Trouble { kind: Kind::NoAddress, message: "Its address can't be read.".into() })?;
    let mut headers = BTreeMap::new();
    for (name, value) in &endpoint.headers {
        headers.insert(name.clone(), endpoint.expand(value, variable).map_err(unset)?);
    }
    let mut query = BTreeMap::new();
    for (name, value) in &endpoint.query {
        query.insert(name.clone(), endpoint.expand(value, variable).map_err(unset)?);
    }
    // The usual ones are both tried.
    let key_header = own_header(endpoint);
    let format = (!endpoint.formats.is_empty()).then(|| endpoint.format_for(&[]));
    let asked = Asked { base_url, key: key.cloned(), key_header, headers, query, format };
    look::look_at(&asked, &Net::new(blinkcode_net::Settings::from_env())).await
}

fn own_header(endpoint: &Endpoint) -> Option<String> {
    endpoint.key_header.clone().filter(|name| !USUAL.contains(&name.to_lowercase().as_str()))
}

/// Takes what the address said into the entry. One we know by heart has none.
pub fn correct(plan: &mut Plan, endpoint: &Endpoint, seen: &Seen) {
    plan.notes.extend(seen.notes.iter().filter(|note| note.kind != Kind::NoList).map(ToString::to_string));
    if !plan.entry.contains_key("baseUrl") {
        return;
    }
    let speaks: Vec<Format> =
        seen.endpoint.formats.iter().chain(seen.endpoint.urls.keys()).copied().collect();
    let said = plan.entry.contains_key("protocol").then(|| endpoint.format_for(&[]));
    let Some(format) = said.filter(|said| speaks.contains(said)).or(speaks.first().copied()) else { return };
    // An address with a variable in it stays as it was written.
    if !endpoint.base_url.contains("${") {
        let route = seen.endpoint.urls.get(&format);
        let base = route.map_or(seen.endpoint.base_url.as_str(), |url| {
            url.trim_end_matches("/messages")
                .trim_end_matches("/responses")
                .trim_end_matches("/chat/completions")
        });
        plan.entry.insert("baseUrl".into(), json!(base));
    }
    plan.entry.insert("protocol".into(), json!(word(format)));
    if own_header(endpoint).is_some() {
        return;
    }
    // Without a word the Messages form uses its maker's header, and the others `Authorization`.
    match (&seen.endpoint.key_header, format) {
        (Some(name), Format::Chat | Format::Responses) => {
            plan.entry.insert("keyHeader".into(), json!(name));
        }
        // What was said about it stays: many lists of models are open to everybody, so an answer
        // proves nothing about the header.
        (None, Format::Messages) if plan.has_key && !plan.entry.contains_key("keyHeader") => {
            plan.entry.insert("keyHeader".into(), json!("Authorization"));
        }
        _ => {}
    }
}

fn word(format: Format) -> &'static str {
    use blinkcode_config::Protocol;
    word_for(match format {
        Format::Chat => Protocol::Chat,
        Format::Responses => Protocol::Responses,
        Format::Messages => Protocol::Messages,
    })
}

pub fn has(models: &[ModelInfo], id: &str) -> bool {
    models.iter().any(|model| model.id == id)
}

/// What to do about it, where the sentence itself doesn't say.
pub fn way_on(kind: &Kind, id: &str, is_local: bool) -> Option<String> {
    match kind {
        Kind::WrongKey | Kind::NotAllowed => {
            Some(format!("Try another key: printenv KEY | blinkcode connect {id} --with-key"))
        }
        // Its sentence asks already whether the server runs.
        Kind::NobodyThere if is_local => None,
        Kind::NobodyThere | Kind::UnknownName | Kind::NoModels => {
            Some("Compare the address with the one in its documentation.".into())
        }
        Kind::Slow | Kind::ServerFailed | Kind::Offline => Some("Run this again in a while.".into()),
        Kind::Certificate => {
            Some("If the certificate is your company's, set NODE_EXTRA_CA_CERTS to its file.".into())
        }
        _ => None,
    }
}

pub fn exit_for(kind: &Kind) -> Exit {
    match kind {
        Kind::WrongKey | Kind::NeedsKey => Exit::SignIn,
        Kind::NoAddress => Exit::Usage,
        _ => Exit::Unavailable,
    }
}
