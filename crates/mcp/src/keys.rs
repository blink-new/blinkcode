//! Keys in the entry of a server. They are kept where sign-ins are, and the settings hold only
//! `${secret:…}` in their place.

use std::collections::BTreeMap;

use blinkcode_protocol::Secret;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::{
    Error, Kept, Scope, SecretPlace, ServerConfig, ServerEntry, Transport,
    find_keys::replace_keys,
    variables::{Piece, pieces},
};

/// Keeps the keys of servers. Cheap to clone.
#[derive(Clone)]
pub struct Keys(SecretPlace);

/// All keys of one entry, and whom they are for.
#[derive(Serialize, Deserialize)]
struct Record {
    server: String,
    home: String,
    values: Vec<String>,
}

impl Keys {
    /// With the place of [`Options`](crate::Options).
    pub fn new(place: SecretPlace) -> Self {
        Self(place)
    }

    /// Puts the keys of an entry away and gives the entry with a reference for each. `None` when
    /// it has none, or only variables.
    pub async fn keep(&self, name: &str, definition: &Value) -> Result<Option<(Value, Kept)>, Error> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|error| Error::Settings(error.to_string()))?;
        let id: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut values = Vec::new();
        let entry = replace_keys(definition, &mut |_, key| {
            values.push(key.to_owned());
            format!("${{secret:{id}.{}}}", values.len() - 1)
        });
        if values.is_empty() {
            return Ok(None);
        }
        let home = match (entry["url"].as_str(), entry["command"].as_str()) {
            (Some(url), _) => origin(url),
            (None, command) => command.unwrap_or_default().to_owned(),
        };
        let record = Record { server: name.into(), home, values };
        let record = serde_json::to_string(&record).map_err(|error| Error::Settings(error.to_string()))?;
        let kept = self.0.save(&account(&id), &Secret::new(record)).await.map_err(|reason| {
            Error::Settings(format!(
                "Couldn't save the server key: {}. Try again or store the key in an environment variable and use `${{NAME}}`.",
                reason.to_string().trim_end_matches('.')
            ))
        })?;
        Ok(Some((entry, kept)))
    }

    /// Forgets the keys this entry refers to. One of a file that others can change has none of its own.
    pub async fn forget(&self, scope: Scope, definition: &Value) -> Result<(), Error> {
        if !scope.may_have_keys() {
            return Ok(());
        }
        for id in ids_in(definition) {
            let gone = self.0.forget(&account(&id)).await;
            gone.map_err(|reason| Error::Settings(format!("The server key is still saved: {reason}")))?;
        }
        Ok(())
    }

    /// The keys of an entry, by what `${secret:…}` calls them. Only for the server they were given
    /// for, and only from the person's own files: an entry that leads somewhere else gets none.
    pub(crate) async fn read(
        &self,
        entry: &ServerEntry,
        transport: &Transport,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut texts: Vec<&str> = Vec::new();
        let home = match transport {
            Transport::Stdio(launch) => {
                texts.push(&launch.command);
                texts.extend(launch.args.iter().chain(launch.env.values()).map(String::as_str));
                launch.command.clone()
            }
            Transport::Http(remote) | Transport::Sse(remote) => {
                texts.push(&remote.url);
                texts.extend(remote.headers.values().map(String::as_str));
                texts.extend(remote.headers_helper.as_deref());
                texts.extend(remote.oauth.client_secret.as_deref());
                origin(&remote.url)
            }
        };
        let mut ids: Vec<String> = texts.into_iter().flat_map(ids_of).collect();
        ids.sort();
        ids.dedup();
        if !ids.is_empty() && !entry.scope.may_have_keys() {
            return Err("Saved keys can't be used from files others can edit. Add the server again.".into());
        }
        let mut keys = BTreeMap::new();
        for id in ids {
            let secret = self.0.read(&account(&id)).await;
            let secret = secret.map_err(|reason| format!("Can't read the saved server key: {reason}"))?;
            let record = secret.and_then(|secret| serde_json::from_str::<Record>(secret.expose()).ok());
            let Some(record) = record else {
                return Err(
                    "The saved key is missing or unreadable on this computer. Add the server again.".into()
                );
            };
            if (&*record.server, &record.home) != (&*entry.name, &home) {
                return Err(
                    "The saved key belongs to a different server, address or program. Add the server again."
                        .into(),
                );
            }
            let values = record.values.into_iter().enumerate();
            keys.extend(values.map(|(at, value)| (format!("{id}.{at}"), value)));
        }
        Ok(keys)
    }

    /// An entry as it was before its keys were put away. As it is when they can't be read.
    pub(crate) async fn put_back(&self, entry: &ServerEntry) -> Value {
        let definition = &entry.definition;
        let Ok(config) = ServerConfig::parse(&entry.name, definition) else { return definition.clone() };
        let keys = self.read(entry, &config.transport).await.unwrap_or_default();
        change_texts(definition, &mut |text| {
            let put = |text: String, (name, key): (&String, &String)| {
                text.replace(&format!("${{secret:{name}}}"), key)
            };
            keys.iter().fold(text.to_owned(), put)
        })
    }
}

fn account(id: &str) -> String {
    format!("mcp-key-{id}")
}

/// Whether an entry was written with a reference, which only we do.
pub(crate) fn has_references(definition: &Value) -> bool {
    let mut has = false;
    change_texts(definition, &mut |text| {
        has |= pieces(text).iter().any(|piece| matches!(piece, Piece::Key(_)));
        String::new()
    });
    has
}

fn ids_of(text: &str) -> Vec<String> {
    let ids = pieces(text).into_iter().filter_map(|piece| match piece {
        // It becomes the name of a file.
        Piece::Key(key) => key.split_once('.').map(|(id, _)| id).filter(|id| is_id(id)),
        _ => None,
    });
    ids.map(str::to_owned).collect()
}

fn is_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn ids_in(definition: &Value) -> Vec<String> {
    let mut ids = Vec::new();
    change_texts(definition, &mut |text| {
        ids.extend(ids_of(text));
        String::new()
    });
    ids.sort();
    ids.dedup();
    ids
}

pub(crate) fn change_texts(value: &Value, change: &mut impl FnMut(&str) -> String) -> Value {
    match value {
        Value::String(text) => Value::String(change(text)),
        Value::Array(items) => Value::Array(items.iter().map(|item| change_texts(item, change)).collect()),
        Value::Object(map) => Value::Object(
            map.iter().map(|(name, value)| (name.clone(), change_texts(value, change))).collect(),
        ),
        simple => simple.clone(),
    }
}

/// Which computer an address leads to, with variables by their names, because their values can
/// change. A text we can't read as an address counts as a whole.
fn origin(url: &str) -> String {
    let named = pieces(url).into_iter().map(|piece| match piece {
        Piece::Text(text) => text,
        Piece::Variable { name, .. } => name,
        Piece::Key(_) => "secret",
    });
    let origin = Url::parse(&named.collect::<String>()).map(|url| url.origin().ascii_serialization());
    origin.unwrap_or_else(|_| url.to_owned())
}
