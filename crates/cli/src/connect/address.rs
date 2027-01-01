//! The address of a server, as somebody typed or pasted it. It goes into the settings, which are plain text, so no key
//! may stand in it. Some gateways hand out addresses like that: `https://llm.example.com/v1?api_key=…`.

use blinkcode_config::has_secret;
use blinkcode_models::look::read_address;
use url::Url;

use crate::first;

/// A parameter whose name has one of these holds a key, whatever its value looks like.
const IN_NAMES: [&str; 11] = [
    "key",
    "token",
    "secret",
    "auth",
    "password",
    "passwd",
    "credential",
    "signature",
    "session",
    "cookie",
    "jwt",
];
/// The same for a whole name.
const NAMES: [&str; 6] = ["code", "sig", "pass", "pwd", "pw", "k"];
/// So many letters and digits in a row are no word, no version and no number.
const LONGEST_WORD: usize = 20;

/// Why an address isn't taken. Nothing of a key is in it.
#[derive(Debug, Clone, PartialEq)]
pub enum Wrong {
    NoAddress(String),
    HasKey {
        /// What is left without it.
        rest: String,
        /// `` `api_key` `` or `its path`
        place: String,
    },
}

/// Nothing is sent.
pub fn read(text: &str) -> Result<Url, Wrong> {
    let (url, key) = taken_apart(text)?;
    match key {
        None => Ok(url),
        Some((place, _)) => Err(Wrong::HasKey { rest: as_typed(&url), place }),
    }
}

/// For an example, whose key is taken where it stands: the address without it, and where it stood.
pub fn split(text: &str) -> Result<(Url, Option<(String, String)>), String> {
    taken_apart(text).map_err(|wrong| match wrong {
        Wrong::NoAddress(words) => words,
        Wrong::HasKey { place, .. } => {
            format!(
                "The address has a key in {place}, and your settings are plain text. Ask for one without it."
            )
        }
    })
}

/// The address without a key behind its `?`, and that key with its place.
fn taken_apart(text: &str) -> Result<(Url, Option<(String, String)>), Wrong> {
    let url = read_address(text).map_err(|trouble| Wrong::NoAddress(trouble.message))?;
    let mut url = url;
    if url.host_str() == Some("0.0.0.0") {
        // Where a server listens, and no place to go to.
        let _ = url.set_host(Some("127.0.0.1"));
    }
    let mut rest = url.clone();
    if url.path_segments().is_some_and(|mut parts| parts.any(is_a_key_in_a_path)) {
        rest.set_path("");
        rest.set_query(None);
        return Err(Wrong::HasKey { rest: as_typed(&rest), place: "its path".into() });
    }
    let (keys, others): (Vec<_>, Vec<_>) = url
        .query_pairs()
        .into_owned()
        .partition(|(name, value)| is_name_of_a_key(name) || is_a_key(value) || names_a_key(value));
    let Some((name, value)) = keys.into_iter().next() else { return Ok((url, None)) };
    rest.set_query(None);
    if !others.is_empty() {
        rest.query_pairs_mut().extend_pairs(others);
    }
    // A name can be a key, too: `?sk-1234`.
    Ok((
        rest,
        Some(if is_a_key(&name) {
            ("what stands behind the `?`".into(), name)
        } else {
            (format!("`{name}`"), value)
        }),
    ))
}

fn as_typed(url: &Url) -> String {
    url.as_str().trim_end_matches('/').to_owned()
}

pub fn is_name_of_a_key(name: &str) -> bool {
    let small = name.to_lowercase();
    NAMES.contains(&small.as_str()) || IN_NAMES.iter().any(|part| small.contains(part)) || is_a_key(name)
}

/// `${MY_SECRET}`
fn names_a_key(value: &str) -> bool {
    value.contains("${") && is_name_of_a_key(value)
}

pub fn is_a_key(text: &str) -> bool {
    first::is_a_key(text) || has_secret(text) || long_runs(text).next().is_some()
}

/// There an account or a project often has its id, which is no secret: 32 hex digits at Cloudflare.
fn is_a_key_in_a_path(part: &str) -> bool {
    let is_hex = |run: &str| run.bytes().all(|byte| byte.is_ascii_hexdigit());
    first::is_a_key(part) || has_secret(part) || long_runs(part).any(|run| !is_hex(run))
}

fn long_runs(text: &str) -> impl Iterator<Item = &str> {
    text.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|run| {
        run.len() >= LONGEST_WORD
            && run.bytes().any(|byte| byte.is_ascii_digit())
            && run.bytes().any(|byte| byte.is_ascii_alphabetic())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_in_an_address_is_found_by_its_name_or_its_value() {
        let (long, known) = ("9f8e7d6c5b4a39281706f5e4d3c2b1a0", "sk-live-4eC39HqLyjWDarjtT1zdp7dc");
        for (address, rest, place) in [
            ("https://llm.example.com/v1?key=abc", "https://llm.example.com/v1", "`key`"),
            ("https://llm.example.com/v1?API_Key=abc&v=2", "https://llm.example.com/v1?v=2", "`API_Key`"),
            ("https://llm.example.com/v1?code=abc==", "https://llm.example.com/v1", "`code`"),
            ("https://llm.example.com?subscription-key=1", "https://llm.example.com", "`subscription-key`"),
            (&format!("localhost:8000/v1?x={long}"), "http://localhost:8000/v1", "`x`"),
            (&format!("https://llm.example.com/v1?x={known}"), "https://llm.example.com/v1", "`x`"),
            (
                &format!("https://llm.example.com/v1?{known}"),
                "https://llm.example.com/v1",
                "what stands behind the `?`",
            ),
            (&format!("https://llm.example.com/{known}/v1"), "https://llm.example.com", "its path"),
            ("https://llm.example.com/q7Zk2mWx9LbT4vRn8sYp1/v1", "https://llm.example.com", "its path"),
        ] {
            let wrong = read(address).unwrap_err();
            assert_eq!(wrong, Wrong::HasKey { rest: rest.into(), place: place.into() }, "{address}");
        }
    }

    #[test]
    fn what_is_no_key_stays() {
        for address in [
            "https://acme.openai.azure.com/openai/v1?api-version=2024-10-21-preview",
            "https://llm.example.com/v1?deployment=our-gpt-6-deployment-in-europe-2",
            "https://llm.example.com/v1?project=123456789012345678901234",
            "https://llm.example.com/v1?tenant=0f8fad5b-d9cb-469f-a165-70867728950e",
            "http://localhost:8000/v1",
            "https://api.cloudflare.com/client/v4/accounts/0123456789abcdef0123456789abcdef/ai/v1",
            "https://gateway.ai.cloudflare.com/v1/0123456789ABCDEF0123456789abcdef/our-gateway/compat",
            "https://llm.example.com/projects/0f8fad5b-d9cb-469f-a165-70867728950e/v1",
        ] {
            assert_eq!(read(address).unwrap().as_str(), address);
        }
    }
}
