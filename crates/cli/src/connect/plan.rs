//! From what somebody gave to what goes into their settings: a provider we know, or an entry.

use blinkcode_account::ProviderKeys;
use blinkcode_config::{Config, Edit, Protocol};
use blinkcode_models::{Endpoint, Format};
use serde_json::{Map, Value, json};
use url::Url;

use super::read::{Key, Wish, name_for};

/// One provider, ready to be asked and saved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// What stands before the colon in `--model`.
    pub id: String,
    pub title: String,
    /// Its entry below `providers`. Empty when we know everything about it already.
    pub entry: Map<String, Value>,
    pub key: Key,
    pub models: Vec<String>,
    pub notes: Vec<String>,
}

impl Plan {
    /// A provider we know, by its name.
    pub fn known(name: &str) -> Option<Self> {
        let small = name.trim().to_lowercase();
        let same = |preset: &&Endpoint| preset.id == small || preset.name.to_lowercase() == small;
        let preset = Endpoint::presets().iter().find(same)?;
        Some(Self { id: preset.id.clone(), title: preset.title().into(), ..Self::default() })
    }

    /// One that is in the person's settings already.
    pub fn own(name: &str, config: &Config) -> Option<Self> {
        config.settings().providers.contains_key(name).then(|| {
            let title =
                Endpoint::preset(name).map_or_else(|| name.to_owned(), |preset| preset.title().into());
            Self { id: name.into(), title, ..Self::default() }
        })
    }

    /// `name` is the one the person wants for it.
    pub fn from_wish(wish: Wish, name: Option<&str>, config: &Config) -> Result<Self, String> {
        let preset = Endpoint::presets().iter().find(|preset| is_same(preset, &wish.address));
        let plain = wish.query.is_empty() && wish.headers.is_empty();
        if let Some(preset) = preset
            && name.is_none_or(|name| name == preset.id)
        {
            let mut plan = Self { id: preset.id.clone(), title: preset.title().into(), ..Self::default() };
            if !plain {
                put(&mut plan.entry, "headers", &wish.headers);
                put(&mut plan.entry, "query", &wish.query);
            }
            if let (Key::Variable(own), Some(usual)) = (&wish.key, variables(preset))
                && !usual.contains(own)
            {
                plan.entry.insert("apiKeyEnv".into(), json!(own));
            }
            (plan.key, plan.models, plan.notes) = (wish.key, wish.models, wish.notes);
            return Ok(plan);
        }
        let id = id_for(&wish, name)?;
        if let Some(own) = config.settings().providers.get(&id).and_then(|own| own.base_url.as_deref())
            && own.trim_end_matches('/') != wish.address
        {
            // Its key was saved for the other address.
            return Err(format!(
                "There is a provider named {id} already, at another address. Give this one a name with --name, or \
                 take the other one out with: blinkcode connect --remove {id}"
            ));
        }
        let mut entry = Map::new();
        if let Some(title) = wish.title.as_ref().filter(|title| **title != id) {
            entry.insert("name".into(), json!(title));
        }
        entry.insert("baseUrl".into(), json!(wish.address));
        if let Some(protocol) = wish.protocol {
            entry.insert("protocol".into(), json!(word_for(protocol)));
        }
        if let Key::Variable(variable) = &wish.key {
            entry.insert("apiKeyEnv".into(), json!(variable));
        }
        // Without a word of ours the Messages form uses the header of its maker.
        if let Some(header) = &wish.key_header {
            entry.insert("keyHeader".into(), json!(header));
        }
        put(&mut entry, "headers", &wish.headers);
        put(&mut entry, "query", &wish.query);
        if !wish.models.is_empty() {
            entry.insert("models".into(), json!(wish.models));
        }
        let title = wish.title.unwrap_or_else(|| id.clone());
        Ok(Self { id, title, entry, key: wish.key, models: wish.models, notes: wish.notes })
    }

    /// What changes in the settings. Nothing for a provider we know.
    pub fn edits(&self) -> Vec<Edit> {
        let path = |key: &str| vec!["providers".to_owned(), self.id.clone(), key.to_owned()];
        self.entry.iter().map(|(key, value)| Edit::Set(path(key), value.clone())).collect()
    }

    /// The lines as they stand in the file.
    pub fn lines(&self) -> Option<String> {
        if self.entry.is_empty() {
            return None;
        }
        let whole = json!({ "providers": { &self.id: self.entry } });
        serde_json::to_string_pretty(&whole).ok()
    }
}

fn put(entry: &mut Map<String, Value>, key: &str, values: &std::collections::BTreeMap<String, String>) {
    if !values.is_empty() {
        entry.insert(key.into(), json!(values));
    }
}

fn id_for(wish: &Wish, name: Option<&str>) -> Result<String, String> {
    if let Some(name) = name {
        ProviderKeys::check_name(name).map_err(|error| error.to_string())?;
        if name == "blink" {
            return Err("The name blink belongs to Blink itself. Choose another one.".into());
        }
        return Ok(name.into());
    }
    let taken = |id: &str| Endpoint::preset(id).is_some();
    let of_host = name_for(&wish.address);
    let own = wish.id.as_deref().filter(|id| !taken(id) && ProviderKeys::check_name(id).is_ok());
    Ok(match own {
        Some(id) => id.into(),
        // The same maker at another address, such as Z.ai's or MiniMax's second one.
        None if taken(&of_host) => {
            format!("{of_host}-{}", wish.protocol.map_or("own", word_for))
        }
        None => of_host,
    })
}

pub fn word_for(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Chat => "chat",
        Protocol::Responses => "responses",
        Protocol::Messages => "messages",
    }
}

pub fn format_of(protocol: Protocol) -> Format {
    match protocol {
        Protocol::Chat => Format::Chat,
        Protocol::Responses => Format::Responses,
        Protocol::Messages => Format::Messages,
    }
}

fn variables(preset: &Endpoint) -> Option<&Vec<String>> {
    match &preset.key {
        blinkcode_models::Key::Env(names) => Some(names),
        _ => None,
    }
}

/// Whether an address is that of a provider we know: the same host, port and path. The version
/// at the end may be missing, and this computer has several names.
fn is_same(preset: &Endpoint, address: &str) -> bool {
    let Ok(own) = preset.resolve(&preset.base_url, "", |_| None) else { return false };
    let parts = |address: &str| {
        let url = Url::parse(address).ok()?;
        let host = url.host_str()?.trim_start_matches("www.").to_owned();
        let host = if ["localhost", "[::1]"].contains(&host.as_str()) { "127.0.0.1".into() } else { host };
        let path = url.path().trim_end_matches('/');
        let (before, last) = path.rsplit_once('/').unwrap_or(("", path));
        let is_version = last.starts_with('v') && last[1..].chars().all(|c| c.is_ascii_digit());
        let path = if is_version { before } else { path }.to_owned();
        Some((url.scheme().to_owned(), host, url.port_or_known_default(), path))
    };
    parts(&own).is_some_and(|own| Some(own) == parts(address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_provider_is_found_by_its_address() {
        for (address, id) in [
            ("https://api.deepseek.com/v1", Some("deepseek")),
            ("https://api.anthropic.com/v1", Some("anthropic")),
            ("http://localhost:11434", Some("ollama")),
            ("https://api.z.ai/api/coding/paas/v4", Some("zai-coding")),
            ("https://api.minimax.io/anthropic/v1", Some("minimax")),
            ("https://api.minimax.io/v1", None),
            ("http://api.openai.com/v1", None),
            ("https://api.openai.com.evil.example/v1", None),
            ("https://us.api.openai.com/v1", None),
        ] {
            let found = Endpoint::presets().iter().find(|preset| is_same(preset, address));
            assert_eq!(found.map(|preset| preset.id.as_str()), id, "{address}");
        }
    }

    #[test]
    fn a_second_address_of_a_maker_gets_a_name_of_its_own() {
        let at = |address: &str, id: Option<&str>| Wish {
            address: address.into(),
            id: id.map(str::to_owned),
            protocol: Some(Protocol::Chat),
            ..Wish::default()
        };
        for (wish, id) in [
            (at("https://api.minimax.io/v1", None), "minimax-chat"),
            (at("https://llm.acme.example/v1", Some("openai")), "acme"),
            (at("https://llm.acme.example/v1", Some("tools")), "tools"),
        ] {
            assert_eq!(id_for(&wish, None).unwrap(), id);
        }
        assert!(id_for(&at("https://a.example", None), Some("blink")).is_err());
        assert!(id_for(&at("https://a.example", None), Some("a:b")).is_err());
    }
}
