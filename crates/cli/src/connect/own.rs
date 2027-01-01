//! A server of one's own, and its lines under `providers` in the settings. Nothing is asked here, and nothing
//! is written.

use std::collections::BTreeMap;

use blinkcode_config::{Config, Edit, Protocol};
use blinkcode_models::{Endpoint, Format, Profile, look::Seen};
use serde_json::{Map, Value, json};
use url::{Host, Url};

/// For a server that speaks Messages and wants its key like all others.
const BEARER: &str = "Authorization: Bearer";

/// What is known about it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Own {
    /// What stands before the colon in `--model`.
    pub name: String,
    pub address: String,
    /// Only for a server that doesn't speak Chat Completions, which is what we assume.
    pub protocol: Option<Protocol>,
    /// Only for one that wants its key in an unusual header.
    pub key_header: Option<String>,
    /// Of a `curl` example.
    pub headers: BTreeMap<String, String>,
    /// What stood behind the address, such as `api-version`.
    pub query: BTreeMap<String, String>,
    /// The variable with the key, for whoever keeps it there.
    pub key_env: Option<String>,
    /// Those the person wants. What the server says about them is asked each time.
    pub models: Vec<Chosen>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chosen {
    pub id: String,
    /// Said by the person, where the server doesn't say it.
    pub window: Option<u64>,
    /// The form of its maker, where that is another one than that of the server. Nobody has seen yet whether the server
    /// takes it for this model, so it is only tried.
    pub try_protocol: Option<Protocol>,
}

impl Chosen {
    pub fn named(id: String, window: Option<u64>) -> Self {
        Self { id, window, try_protocol: None }
    }

    /// Its object under `models`.
    pub fn known(&self) -> Value {
        let mut known = Map::new();
        known.extend(self.try_protocol.map(|protocol| ("tryProtocol".to_owned(), json!(protocol))));
        known.extend(self.window.map(|window| ("contextWindow".to_owned(), json!(window))));
        Value::Object(known)
    }

    /// A proxy with models of several makers speaks several forms. Claude and GPT lose their thinking, and Claude its
    /// cache, in any other form than their maker's, so they get that one where the server speaks it at this address.
    /// `usual` is the form for all others.
    pub fn take_its_makers_form(&mut self, endpoint: &Endpoint, usual: Format) {
        let profile = Profile::of(&self.id);
        let wanted = profile.formats.first().filter(|_| ["claude", "gpt"].contains(&&*profile.family));
        let is_there = |format: &&Format| **format != usual && endpoint.formats.contains(format);
        self.try_protocol = wanted.filter(is_there).map(|format| protocol(*format));
    }
}

fn protocol(format: Format) -> Protocol {
    match format {
        Format::Chat => Protocol::Chat,
        Format::Responses => Protocol::Responses,
        Format::Messages => Protocol::Messages,
    }
}

impl Own {
    /// What a look at the address brought: where exactly it is, and what is unusual about it. `said` is the form of an
    /// example.
    pub fn learn(&mut self, seen: &Seen, has_key: bool, said: Option<Format>) {
        let endpoint = &seen.endpoint;
        let speaks =
            |format: &Format| endpoint.formats.contains(format) || endpoint.urls.contains_key(format);
        self.query.clone_from(&endpoint.query);
        let all = said.into_iter().chain([Format::Chat, Format::Responses, Format::Messages]);
        let format = all.into_iter().find(speaks);
        let format = format.unwrap_or(Format::Chat);
        self.address = endpoint
            .urls
            .get(&format)
            .map_or(endpoint.base_url.as_str(), |url| {
                let routes = ["/chat/completions", "/responses", "/messages"];
                routes.iter().find_map(|route| url.strip_suffix(route)).unwrap_or(url)
            })
            .to_owned();
        self.protocol = Some(protocol(format)).filter(|protocol| *protocol != Protocol::Chat);
        self.models.iter_mut().for_each(|model| model.take_its_makers_form(endpoint, format));
        self.key_header = match (&endpoint.key_header, format) {
            // The header of its maker is the usual one for Messages.
            (Some(header), Format::Messages) if header == "x-api-key" => None,
            (None, Format::Messages) if has_key => Some(BEARER.into()),
            (header, _) => header.clone(),
        };
    }

    /// The object behind its name.
    pub fn entry(&self) -> Map<String, Value> {
        let mut entry = Map::new();
        let mut put =
            |key: &str, value: Option<Value>| drop(value.and_then(|value| entry.insert(key.into(), value)));
        put("name", Some(json!(self.name)));
        put("baseUrl", Some(json!(self.address)));
        put("protocol", self.protocol.map(|protocol| json!(protocol)));
        put("keyHeader", self.key_header.as_ref().map(|header| json!(header)));
        put("headers", (!self.headers.is_empty()).then(|| json!(self.headers)));
        put("query", (!self.query.is_empty()).then(|| json!(self.query)));
        put("apiKeyEnv", self.key_env.as_ref().map(|variable| json!(variable)));
        let models = self.models.iter().map(|model| (model.id.clone(), model.known()));
        put("models", (!self.models.is_empty()).then(|| Value::Object(models.collect())));
        entry
    }

    pub fn edits(&self) -> Vec<Edit> {
        let path = |key: &str| vec!["providers".to_owned(), self.name.clone(), key.to_owned()];
        self.entry().into_iter().map(|(key, value)| Edit::Set(path(&key), value)).collect()
    }
}

/// A name nobody here has yet: `llm` for `https://llm.example.com/v1`, `acme` for `https://api.acme.com`.
pub fn name_for(address: &Url, config: &Config) -> String {
    free_name(wanted_name(address), config)
}

fn free_name(wanted: String, config: &Config) -> String {
    let is_taken = |name: &str| {
        name == "blink" || Endpoint::preset(name).is_some() || config.settings().providers.contains_key(name)
    };
    let others = (2..).map(|number| format!("{wanted}-{number}"));
    std::iter::once(wanted.clone()).chain(others).find(|name| !is_taken(name)).unwrap_or(wanted)
}

/// The name of a proxy that was found here: `cliproxyapi` says more than `local`.
pub fn name_of(proxy: &str, config: &Config) -> String {
    free_name(proxy.to_lowercase(), config)
}

fn wanted_name(address: &Url) -> String {
    let host = match address.host() {
        Some(Host::Domain(name)) if name != "localhost" => name.to_lowercase(),
        Some(Host::Domain(_)) | None => return "local".into(),
        Some(Host::Ipv4(ip)) if ip.is_loopback() || ip.is_unspecified() => return "local".into(),
        Some(Host::Ipv6(ip)) if ip.is_loopback() || ip.is_unspecified() => return "local".into(),
        Some(_) => return "server".into(),
    };
    let labels: Vec<&str> = host.split('.').collect();
    // Many servers are called that, and it says nothing.
    let says_nothing = |label: &&&str| ["www", "api", "v1"].contains(*label);
    let first = labels.iter().find(|label| !says_nothing(label)).unwrap_or(&"server");
    let name: String = first.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let name = name.trim_matches('-');
    if name.is_empty() { "server".into() } else { name.into() }
}

/// `32k`, `1M`, `32768`, `200,000`
pub fn read_tokens(text: &str) -> Option<u64> {
    let text = text.trim().to_lowercase().replace([',', '_', ' '], "");
    let text = text.trim_end_matches("tokens");
    let (number, times) = match text.char_indices().next_back()? {
        (at, 'k') => (&text[..at], 1_000.0),
        (at, 'm') => (&text[..at], 1_000_000.0),
        _ => (text, 1.0),
    };
    let tokens = number.parse::<f64>().ok()? * times;
    // Less than that holds not even the instructions.
    (1_000.0..=100_000_000.0).contains(&tokens).then_some(tokens as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_comes_from_the_address() {
        for (address, name) in [
            ("https://llm.example.com/v1", "llm"),
            ("https://api.acme.com", "acme"),
            ("https://acme.com/v1", "acme"),
            ("http://localhost:8000/v1", "local"),
            ("http://127.0.0.1:8000", "local"),
            ("http://[::1]:8000", "local"),
            ("http://192.168.1.20:8080/v1", "server"),
            ("http://gpu_box:8000", "gpu-box"),
        ] {
            assert_eq!(wanted_name(&address.parse().unwrap()), name, "{address}");
        }
    }

    /// LiteLLM, New API and CLIProxyAPI have models of all makers behind one address.
    #[test]
    fn at_a_proxy_each_model_gets_the_form_of_its_maker() {
        let names = ["claude-opus-5-6", "openai/gpt-6-luna", "gpt-oss-120b", "qwen3"];
        let models = names.map(|name| Chosen::named(name.into(), None)).to_vec();
        let mut own = Own { models, ..Own::default() };
        let all = vec![Format::Chat, Format::Responses, Format::Messages];
        let endpoint =
            Endpoint { formats: all, ..Endpoint::openai_compatible("", "http://localhost:4000/v1") };
        let mut seen =
            Seen { endpoint, address_changed: false, known: None, models: Vec::new(), notes: Vec::new() };
        let forms = |own: &Own| own.models.iter().map(|model| model.try_protocol).collect::<Vec<_>>();
        own.learn(&seen, true, None);
        let (messages, responses) = (Some(Protocol::Messages), Some(Protocol::Responses));
        assert_eq!((own.protocol, forms(&own)), (None, vec![messages, responses, None, None]));
        // One that speaks Chat Completions alone is asked for nothing else.
        seen.endpoint.formats = vec![Format::Chat];
        own.learn(&seen, true, None);
        assert_eq!(forms(&own), [None; 4]);
    }

    #[test]
    fn only_what_is_unusual_stands_in_the_settings() {
        let models = vec![Chosen::named("qwen3".into(), Some(32_768)), Chosen::named("a/b".into(), None)];
        let mut own = Own {
            name: "llm".into(),
            address: "https://llm.example.com/v1".into(),
            models,
            ..Own::default()
        };
        let usual = json!({
            "name": "llm", "baseUrl": "https://llm.example.com/v1",
            "models": {"qwen3": {"contextWindow": 32768}, "a/b": {}},
        });
        assert_eq!(Value::Object(own.entry()), usual);

        let mut seen = Seen {
            endpoint: Endpoint::openai_compatible("", "https://llm.example.com/v1"),
            address_changed: false,
            known: None,
            models: Vec::new(),
            notes: Vec::new(),
        };
        own.learn(&seen, true, None);
        assert_eq!(Value::Object(own.entry()), usual);
        seen.endpoint.key_header = Some("x-api-key".into());
        own.learn(&seen, true, None);
        assert_eq!(own.entry()["keyHeader"], "x-api-key");
        // One that speaks Messages alone, in the place where several makers keep it.
        seen.endpoint = Endpoint { formats: Vec::new(), ..seen.endpoint };
        seen.endpoint.urls.insert(Format::Messages, "https://llm.example.com/anthropic/v1/messages".into());
        own.learn(&seen, true, None);
        let entry = own.entry();
        assert_eq!(
            (&entry["baseUrl"], &entry["protocol"]),
            (&json!("https://llm.example.com/anthropic/v1"), &json!("messages"))
        );
        assert!(!entry.contains_key("keyHeader"), "it is the usual one there");
        seen.endpoint.query.insert("api-version".into(), "3".into());
        seen.endpoint.key_header = None;
        own.learn(&seen, true, None);
        assert_eq!(own.entry()["keyHeader"], "Authorization: Bearer");
        assert_eq!(own.entry()["query"], json!({"api-version": "3"}));
        // One that speaks several is asked as in the example.
        seen.endpoint.formats = vec![Format::Chat, Format::Responses];
        own.learn(&seen, true, Some(Format::Responses));
        assert_eq!(own.entry()["protocol"], "responses");
    }

    #[test]
    fn a_size_is_read_as_people_write_it() {
        for (text, tokens) in [
            ("32k", Some(32_000)),
            ("1M", Some(1_000_000)),
            ("1.5m", Some(1_500_000)),
            ("32768", Some(32_768)),
            ("200,000 tokens", Some(200_000)),
            ("12", None),
            ("many", None),
            ("-5k", None),
            ("", None),
        ] {
            assert_eq!(read_tokens(text), tokens, "{text}");
        }
    }
}
