//! One address, however somebody writes it.

use std::{collections::BTreeMap, net::IpAddr};

use blinkcode_config::Protocol;
use url::{Host, Url};

use super::{Key, Wish, is_secret_name, is_stand_in, key_from, with_our_variables};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Address {
    pub base: String,
    /// Said by the route at its end.
    pub protocol: Option<Protocol>,
    /// Whether the end was a route we use, also that of the model list.
    pub has_route: bool,
    /// What is left of the path when it leads elsewhere.
    pub query: BTreeMap<String, String>,
    pub key: Key,
    pub model: Option<String>,
    pub notes: Vec<String>,
}

const ROUTES: [(&str, Option<Protocol>); 4] = [
    ("/chat/completions", Some(Protocol::Chat)),
    ("/responses", Some(Protocol::Responses)),
    ("/messages", Some(Protocol::Messages)),
    ("/models", None),
];

impl Address {
    pub fn read(text: &str) -> Result<Self, String> {
        let text = with_our_variables(text.trim().trim_matches(['"', '\'', '`']));
        // A variable may stand anywhere in it. For looking at the parts any word does.
        let (plain, names) = without_variables(&text);
        let url = parse(&plain).ok_or("This is not an address. One looks like https://llm.example.com/v1")?;
        let host = url.host_str().unwrap_or_default().to_owned();
        if !url.username().is_empty() || url.password().is_some() {
            return Err(
                "The address holds a name or password. Leave it out: the key is asked for by itself.".into(),
            );
        }
        if let Some(blank) = stand_in_of(&text) {
            return Err(format!(
                "The address still has a stand-in, {blank}. Put your own name in its place."
            ));
        }
        let mut address = Self::default();
        let mut path = url.path().trim_end_matches('/').to_owned();
        if host == "generativelanguage.googleapis.com" && !path.contains("/openai") {
            address.google(&path);
            path = "/v1beta/openai".into();
        }
        for (route, protocol) in ROUTES {
            if let Some(rest) = path.strip_suffix(route) {
                (address.protocol, address.has_route) = (protocol, true);
                path = rest.trim_end_matches('/').to_owned();
                break;
            }
        }
        for (name, value) in url.query_pairs() {
            address.parameter(&name, &with_variables(&value, &names));
        }
        let host = if host == "0.0.0.0" { "127.0.0.1" } else { &host };
        let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
        let base = format!("{}://{host}{port}{path}", url.scheme());
        address.base = with_variables(&base, &names);
        Ok(address)
    }

    /// Google's own form is not one of the three, but the same address speaks Chat Completions.
    fn google(&mut self, path: &str) {
        (self.protocol, self.has_route) = (Some(Protocol::Chat), true);
        self.notes
            .push("This is Google's own form of request. Google's Chat Completions are used instead.".into());
        let model = path.rsplit("/models/").next().filter(|_| path.contains("/models/"));
        self.model = model.and_then(|name| name.split(':').next()).map(str::to_owned);
    }

    fn parameter(&mut self, name: &str, value: &str) {
        if is_secret_name(name) {
            self.key = key_from(value);
            self.notes.push(format!("The key was taken out of the address, where it stood as {name}."));
        } else if name != "limit" && name != "alt" {
            self.query.insert(name.into(), value.into());
        }
    }

    pub fn put_into(self, wish: &mut Wish) {
        wish.address = self.base;
        wish.protocol = self.protocol.or(wish.protocol);
        wish.query.extend(self.query);
        if self.key != Key::NotSaid && wish.key == Key::NotSaid {
            wish.key = self.key;
        }
        if let Some(model) = self.model {
            wish.model(&model);
        }
        wish.notes.extend(self.notes);
    }
}

/// `https` unless it is on this computer or beside it.
fn parse(text: &str) -> Option<Url> {
    let whole = if text.contains("://") {
        text.to_owned()
    } else {
        let host = text.split(['/', '?']).next().unwrap_or_default();
        let name = host.rsplit_once(':').filter(|(_, port)| port.parse::<u16>().is_ok());
        let name = name.map_or(host, |(name, _)| name);
        format!("{}://{text}", if is_near(name) { "http" } else { "https" })
    };
    let url = Url::parse(&whole).ok()?;
    let host = url.host()?;
    // One word without a dot is a name in this network only with a port or a scheme.
    let named =
        text.contains("://") || text.contains(':') || text.contains('.') || text.starts_with("localhost");
    let real = !matches!(host, Host::Domain(name) if name.is_empty() || name.ends_with(".."));
    (["http", "https"].contains(&url.scheme()) && named && real).then_some(url)
}

fn is_near(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']);
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified()
        }
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        Err(_) => {
            !host.contains('.')
                || [".localhost", ".local", ".lan", ".internal"].iter().any(|end| host.ends_with(end))
        }
    }
}

/// `${NAME}` can't stand in every part of an address, so a plain word takes its place for a while.
fn without_variables(text: &str) -> (String, Vec<String>) {
    let (mut plain, mut names, mut rest) = (String::new(), Vec::new(), text);
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else { break };
        plain.push_str(&rest[..start]);
        plain.push_str(&stand_for(names.len()));
        names.push(rest[start..=start + length].to_owned());
        rest = &rest[start + length + 1..];
    }
    (plain + rest, names)
}

fn stand_for(index: usize) -> String {
    format!("zvariable{index}z")
}

fn with_variables(text: &str, names: &[String]) -> String {
    names
        .iter()
        .enumerate()
        .fold(text.to_owned(), |text, (index, name)| text.replace(&stand_for(index), name))
}

/// `YOUR-RESOURCE`, `<region>` or `{account}` in the host or the path.
fn stand_in_of(text: &str) -> Option<String> {
    let text = without_variables(text).0;
    let address = text.split('?').next().unwrap_or_default();
    let address = address.split_once("://").map_or(address, |(_, rest)| rest);
    let parts = address.split(['/', '.', ':']);
    let blank = |part: &&str| {
        let small = part.to_lowercase();
        part.contains(['<', '{'])
            || small.starts_with("your-")
            || small.starts_with("your_")
            || (part.contains('_') && is_stand_in(part))
    };
    parts.into_iter().find(blank).map(str::to_owned)
}

/// A short name from the host: `together` for `api.together.ai`.
pub fn name_for(address: &str) -> String {
    let (plain, _) = without_variables(address);
    let host = Url::parse(&plain).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default();
    let port = Url::parse(&plain).ok().and_then(|url| url.port());
    let labels: Vec<&str> = host.split('.').collect();
    let is_number = host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok();
    let name = if host == "localhost" || host == "127.0.0.1" || host == "[::1]" {
        format!("local-{}", port.unwrap_or(80))
    } else if is_number || labels.len() < 2 {
        host.clone()
    } else {
        // `example.co.uk` is called by its third part from the end.
        let shared = ["co", "com", "net", "org", "gov", "ac"].contains(&labels[labels.len() - 2]);
        let back = if shared && labels.len() > 2 { 3 } else { 2 };
        labels[labels.len() - back].to_owned()
    };
    let clean: String =
        name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let clean = clean.trim_matches('-');
    if clean.is_empty() || clean.starts_with("zvariable") { "provider".into() } else { clean.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_can_be_written_in_many_ways() {
        for (text, base, protocol) in [
            ("llm.example.com", "https://llm.example.com", None),
            ("llm.example.com/v1/", "https://llm.example.com/v1", None),
            (
                "https://llm.example.com/v1/chat/completions",
                "https://llm.example.com/v1",
                Some(Protocol::Chat),
            ),
            ("https://llm.example.com/v1/responses", "https://llm.example.com/v1", Some(Protocol::Responses)),
            (
                "https://x.example/anthropic/v1/messages",
                "https://x.example/anthropic/v1",
                Some(Protocol::Messages),
            ),
            ("https://llm.example.com/v1/models?limit=9", "https://llm.example.com/v1", None),
            ("localhost:8000", "http://localhost:8000", None),
            ("0.0.0.0:4000/chat/completions", "http://127.0.0.1:4000", Some(Protocol::Chat)),
            ("192.168.1.20:8080/v1", "http://192.168.1.20:8080/v1", None),
            ("gpu-box:8000/v1", "http://gpu-box:8000/v1", None),
            ("[::1]:8000", "http://[::1]:8000", None),
            ("\"https://llm.example.com\"", "https://llm.example.com", None),
            ("https://${REGION}.example.com/v1", "https://${REGION}.example.com/v1", None),
        ] {
            let read = Address::read(text).unwrap_or_else(|problem| panic!("{text}: {problem}"));
            assert_eq!((read.base.as_str(), read.protocol), (base, protocol), "{text}");
        }
    }

    #[test]
    fn what_is_no_address_says_so_without_repeating_it() {
        for text in ["https://", "ftp://example.com", "hello", "https://me:geheim@example.com/v1"] {
            let words = Address::read(text).unwrap_err();
            assert!(words.contains("address") && !words.contains("geheim"), "{text}: {words}");
        }
        let words = Address::read("https://YOUR-RESOURCE-NAME.openai.azure.com/openai/v1").unwrap_err();
        assert!(words.contains("YOUR-RESOURCE-NAME"), "{words}");
    }

    #[test]
    fn a_name_comes_from_the_host() {
        for (address, name) in [
            ("https://api.together.ai/v1", "together"),
            ("https://router.huggingface.co/v1", "huggingface"),
            ("https://llm.example.co.uk/v1", "example"),
            ("http://localhost:4000", "local-4000"),
            ("http://gpu-box:8000/v1", "gpu-box"),
            ("http://192.168.1.20:8080/v1", "192-168-1-20"),
            ("https://${HOST}/v1", "provider"),
        ] {
            assert_eq!(name_for(address), name, "{address}");
        }
    }
}
