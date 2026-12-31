//! Which parts of a server's entry are keys that somebody wrote out.

use blinkcode_config::replace_secrets;
use serde_json::Value;

use crate::variables::{Piece, pieces};

/// What to put in place of a key. The first text is the name of its variable, if it has one.
type Other<'a> = dyn FnMut(Option<&str>, &str) -> String + 'a;

/// The last word of names whose value is a key, as in `GITHUB_TOKEN` and `X-Api-Key`.
const LAST_WORDS: &[&str] = &[
    "key",
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "pass",
    "pwd",
    "pat",
    "auth",
    "authorization",
    "credential",
    "credentials",
    "cookie",
    "jwt",
    "bearer",
];
/// The same for names written as one word.
const ENDS: &[&str] = &["apikey", "accesskey", "secretkey", "privatekey", "token", "password", "secret"];
/// Values that are no key, whatever their name.
const PLAIN: &[&str] = &["true", "false", "yes", "no", "on", "off", "none", "null", "0", "1"];

/// Whether an entry has a key written out.
pub fn has_keys(definition: &Value) -> bool {
    let mut found = false;
    replace_keys(definition, &mut |_, key| {
        found = true;
        key.to_owned()
    });
    found
}

/// The entry with something else in place of each key. Variables stay as they are.
pub(crate) fn replace_keys(definition: &Value, other: &mut Other<'_>) -> Value {
    let mut entry = definition.clone();
    for (field, is_env) in [("env", true), ("headers", false)] {
        for (name, value) in entry.get_mut(field).and_then(Value::as_object_mut).into_iter().flatten() {
            let text = match &*value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => continue,
            };
            let new = pair(name, &text, &mut |key| other(is_env.then_some(name.as_str()), key));
            if new != text {
                *value = new.into();
            }
        }
    }
    let mut other = |key: &str| other(None, key);
    if let Some(Value::Array(args)) = entry.get_mut("args") {
        arguments(args, &mut other);
    }
    if let Some(Value::String(url)) = entry.get_mut("url") {
        *url = address(url, &mut other);
    }
    // Command lines, where only what is surely a key may be touched.
    for field in ["command", "headersHelper"] {
        if let Some(Value::String(line)) = entry.get_mut(field) {
            *line = replace_secrets(line, &mut other);
        }
    }
    if let Some(Value::String(secret)) =
        entry.get_mut("oauth").and_then(|oauth| oauth.get_mut("clientSecret"))
    {
        *secret = literals(secret, &mut |text| other(text));
    }
    entry
}

/// Changes what stands between the variables.
fn literals(text: &str, change: &mut dyn FnMut(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = text;
    for piece in pieces(text) {
        let Piece::Text(literal) = piece else {
            // As it was written.
            let end = rest.find('}').map_or(rest.len(), |end| end + 1);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        };
        if !literal.is_empty() {
            out.push_str(&change(literal));
        }
        rest = &rest[literal.len()..];
    }
    out
}

/// The value of a header or a variable.
fn pair(name: &str, value: &str, other: &mut dyn FnMut(&str) -> String) -> String {
    if !names_a_key(name) {
        return any(value, other);
    }
    literals(value, &mut |text| {
        let start = scheme(text);
        let key = text[start..].trim();
        if key.is_empty() || PLAIN.contains(&key.to_ascii_lowercase().as_str()) || is_path(key) {
            return text.to_owned();
        }
        format!("{}{}", &text[..start], other(&text[start..]))
    })
}

/// Where the key begins after a word such as `Bearer`.
fn scheme(text: &str) -> usize {
    let word =
        text.find(' ').filter(|at| *at > 0 && text[..*at].bytes().all(|byte| byte.is_ascii_alphabetic()));
    word.map_or(0, |at| at + 1)
}

fn arguments(args: &mut [Value], other: &mut dyn FnMut(&str) -> String) {
    let mut follows: Option<String> = None;
    for arg in args {
        let Value::String(text) = arg else { continue };
        let before = follows.take();
        let is_option = text.starts_with('-');
        let separator = text.find(['=', ':']).filter(|_| !is_address(text));
        *text = match (before, separator) {
            // The value of `--api-key`.
            (Some(name), _) if !is_option && names_a_key(&name) => pair(&name, text, other),
            // `TOKEN=…`, `--token=…` and `Authorization: …`.
            (_, Some(at)) => {
                let (name, value) = text.split_at(at + 1);
                let blank = value.len() - value.trim_start().len();
                let name_only = name.trim_end_matches(['=', ':']).trim_start_matches('-');
                // `image@sha256:…` says which one it is, and is no key.
                if name_only.ends_with("sha256") || name_only.ends_with("sha512") {
                    continue;
                }
                format!("{name}{}{}", &value[..blank], pair(name_only, &value[blank..], other))
            }
            _ => {
                follows = is_option.then(|| text.trim_start_matches('-').to_owned());
                any(text, other)
            }
        };
    }
}

/// A text whose name says nothing.
fn any(text: &str, other: &mut dyn FnMut(&str) -> String) -> String {
    if is_address(text) {
        return address(text, other);
    }
    literals(text, &mut |text| {
        if looks_random(text) { other(text) } else { replace_secrets(text, &mut *other) }
    })
}

fn is_address(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte))
    })
}

/// A key can be the password, a part of the path, or a value behind the `?`.
fn address(url: &str, other: &mut dyn FnMut(&str) -> String) -> String {
    let start = url.find("://").map_or(0, |at| at + 3);
    let end = url[start..].find(['/', '?', '#', '\\']).map_or(url.len(), |at| start + at);
    let mut out = url[..start].to_owned();
    match url[start..end].rsplit_once('@') {
        Some((who, host)) => {
            // Without a password the name is the key.
            let (name, password) = who.split_once(':').map_or(("", who), |(name, password)| (name, password));
            if who.contains(':') {
                out.push_str(name);
                out.push(':');
                out.push_str(&literals(password, other));
            } else {
                out.push_str(&any(who, other));
            }
            out.push('@');
            out.push_str(host);
        }
        None => out.push_str(&url[start..end]),
    }
    let rest = &url[end..];
    let (path, query) = rest.split_at(rest.find('?').unwrap_or(rest.len()));
    for part in path.split_inclusive(['/', '#']) {
        let text = part.trim_end_matches(['/', '#']);
        out.push_str(&any(text, other));
        out.push_str(&part[text.len()..]);
    }
    for part in query.split_inclusive(['?', '&', '#']) {
        let text = part.trim_end_matches(['?', '&', '#']);
        match text.split_once('=') {
            Some((name, value)) => out.push_str(&format!("{name}={}", pair(name, value, other))),
            None => out.push_str(&any(text, other)),
        }
        out.push_str(&part[text.len()..]);
    }
    out
}

fn names_a_key(name: &str) -> bool {
    let mut words = Vec::new();
    let mut before = ' ';
    for letter in name.chars() {
        if !letter.is_ascii_alphanumeric() || (letter.is_ascii_uppercase() && before.is_ascii_lowercase()) {
            words.push(String::new());
        }
        if letter.is_ascii_alphanumeric() {
            if words.is_empty() {
                words.push(String::new());
            }
            if let Some(word) = words.last_mut() {
                word.push(letter.to_ascii_lowercase());
            }
        }
        before = letter;
    }
    // `API_KEY_2` is one too.
    let mut words =
        words.iter().rev().map(|word| word.trim_end_matches(|letter: char| letter.is_ascii_digit()));
    let last = words.find(|word| !word.is_empty()).unwrap_or_default();
    LAST_WORDS.contains(&last) || ENDS.iter().any(|end| last.ends_with(end))
}

/// `SSH_KEY=~/.ssh/id` names a file. A key can begin with `/` too, so its folder must be there.
fn is_path(text: &str) -> bool {
    let path = std::path::Path::new(text);
    let has_folder = || path.parent().is_some_and(|folder| folder.parent().is_some() && folder.is_dir());
    ["~/", "./", "../"].iter().any(|start| text.starts_with(start)) || path.is_absolute() && has_folder()
}

/// Long, without spaces, and changing between letters and digits like nothing a person makes up.
/// Something harmless that looks like it is only kept a bit too well.
fn looks_random(text: &str) -> bool {
    let fits = |letter: char| letter.is_ascii_alphanumeric() || "_-.+/=~%".contains(letter);
    if text.len() < 20 || !text.chars().all(fits) || is_path(text) {
        return false;
    }
    let kinds = text
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|letter| if letter.is_ascii_digit() { 0 } else { 1 + u8::from(letter.is_ascii_uppercase()) });
    let kinds: Vec<u8> = kinds.collect();
    let changes = kinds.windows(2).filter(|pair| pair[0] != pair[1]).count();
    kinds.contains(&0) && changes * 5 >= text.len().max(30)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn seen(definition: Value) -> (Value, Vec<String>) {
        let mut keys = Vec::new();
        let entry = replace_keys(&definition, &mut |_, key| {
            keys.push(key.to_owned());
            "•".to_owned()
        });
        assert_eq!(has_keys(&definition), !keys.is_empty());
        (entry, keys)
    }

    #[test]
    fn each_kind_of_key_is_found() {
        let random = "9f86d081884c7d659a2feaa0c55ad015";
        for (entry, there) in [
            (
                json!({"headers": {"Authorization": "Bearer abc"}}),
                json!({"headers": {"Authorization": "Bearer •"}}),
            ),
            (json!({"headers": {"X-Api-Key": "k1"}}), json!({"headers": {"X-Api-Key": "•"}})),
            (json!({"headers": {"X-Team": random}}), json!({"headers": {"X-Team": "•"}})),
            (
                json!({"headers": {"Authorization": "Basic ${USER}:pw"}}),
                json!({"headers": {"Authorization": "Basic ${USER}•"}}),
            ),
            (
                json!({"env": {"GITHUB_PERSONAL_ACCESS_TOKEN": "x"}}),
                json!({"env": {"GITHUB_PERSONAL_ACCESS_TOKEN": "•"}}),
            ),
            (json!({"env": {"DB_PASSWORD": 12345678}}), json!({"env": {"DB_PASSWORD": "•"}})),
            (
                json!({"env": {"DB": "postgres://me:pw@host/db"}}),
                json!({"env": {"DB": "postgres://me:•@host/db"}}),
            ),
            (
                json!({"env": {"MORE": "{\"Authorization\": \"Bearer ntn_1234567890ab\", \"Notion-Version\": \"2022\"}"}}),
                json!({"env": {"MORE": "{\"Authorization\": \"Bearer •\", \"Notion-Version\": \"2022\"}"}}),
            ),
            (
                json!({"url": "https://a.example/mcp?api_key=k&x=1"}),
                json!({"url": "https://a.example/mcp?api_key=•&x=1"}),
            ),
            (
                json!({"url": format!("https://a.example/s/{random}/mcp")}),
                json!({"url": "https://a.example/s/•/mcp"}),
            ),
            (json!({"url": "https://me:pw@a.example/mcp"}), json!({"url": "https://me:•@a.example/mcp"})),
            (json!({"args": ["x", "--api-key", "k", "y"]}), json!({"args": ["x", "--api-key", "•", "y"]})),
            (json!({"args": ["--token=k"]}), json!({"args": ["--token=•"]})),
            (json!({"args": ["-e", "API_KEY=k"]}), json!({"args": ["-e", "API_KEY=•"]})),
            (
                json!({"args": ["--header", "Authorization: Bearer k"]}),
                json!({"args": ["--header", "Authorization: Bearer •"]}),
            ),
            (
                json!({"args": [format!("https://a.example/{random}")]}),
                json!({"args": ["https://a.example/•"]}),
            ),
            (
                json!({"oauth": {"clientId": "a", "clientSecret": "s"}}),
                json!({"oauth": {"clientId": "a", "clientSecret": "•"}}),
            ),
            (json!({"headersHelper": "print sk-live-51Habcdefgh1234"}), json!({"headersHelper": "print •"})),
        ] {
            assert_eq!(seen(entry.clone()).0, there, "{entry}");
        }
    }

    #[test]
    fn everything_else_stays_readable() {
        for entry in [
            json!({"headers": {"Authorization": "Bearer ${TOKEN}", "X-Toolsets": "repos,issues", "Accept": "text/event-stream"}}),
            json!({"env": {"TOKEN": "${A:-}", "AUTH": "none", "MAX_TOKENS": "4000", "TOKEN_URL": "https://a.example/token",
                "SSH_KEY": "~/.ssh/id", "MODEL": "claude-sonnet-4-5-20250929", "PORT": 3000, "DEBUG": true}}),
            json!({"url": "https://api.githubcopilot.com/mcp/x/issues/readonly?team=blue"}),
            json!({"url": "https://${HOST}/mcp?key=${KEY}"}),
            json!({"command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem@2025.12.18", "/home/me/shop",
                "--port=3000", "--log", "a:b", "C:\\work"]}),
            json!({"command": "docker", "args": ["run", "-i", "--rm", "-e", "GITHUB_TOKEN", "ghcr.io/github/github-mcp-server"]}),
            json!({"command": "docker", "args": ["run", "a.example/b@sha256:9f86d081884c7d659a2feaa0c55ad0159f86d081"]}),
            json!({"headers": {"Authorization": "Bearer ${secret:0123.0}"}}),
        ] {
            let (same, keys) = seen(entry.clone());
            assert_eq!((same, keys), (entry, Vec::new()));
        }
    }

    #[test]
    fn any_text_is_survived() {
        let text = "é://é:é@é/é?é=é&token=é ${A} ${ ${secret:é} --é=é";
        for cut in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
            for text in [&text[..cut], &text[cut..]] {
                seen(
                    json!({"url": text, "args": [text, "--key", text], "env": {"é_token": text, "é": text}}),
                );
            }
        }
    }
}
