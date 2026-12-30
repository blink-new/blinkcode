//! What a person has at hand about a provider, read into one form: an address, an example from
//! its documentation, or lines from the settings of another tool. Nothing here asks the network,
//! runs anything or repeats a key.

mod address;
mod curl;
pub mod settings;
mod shell;
mod snippet;

use std::collections::BTreeMap;

use blinkcode_config::Protocol;
use blinkcode_protocol::Secret;

pub use address::{Address, name_for};
pub use curl::{from_variables, from_words};

/// A provider as somebody described it. What was not said is empty.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wish {
    /// Its name in the settings it came from.
    pub id: Option<String>,
    pub title: Option<String>,
    /// Without the route and the query. `${NAME}` may stand in it.
    pub address: String,
    pub protocol: Option<Protocol>,
    pub key: Key,
    /// The header for the key, where it is not `Authorization: Bearer`.
    pub key_header: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub query: BTreeMap<String, String>,
    pub models: Vec<String>,
    /// What was left out or changed, each a sentence for the person.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Key {
    /// Nothing was said about one.
    #[default]
    NotSaid,
    /// One is needed, and the text has only a stand-in such as `YOUR_API_KEY`.
    Needed,
    /// It is in this variable.
    Variable(String),
    Given(Secret),
}

const WHAT_CAN_BE_READ: &str = "Give an address such as https://llm.example.com/v1, a curl example from the \
    provider's documentation, or the lines about a provider from the settings of OpenCode, Codex or Claude Code.";

/// Reads all three forms. There is always at least one provider in the answer.
pub fn read(text: &str) -> Result<Vec<Wish>, String> {
    let text = without_fences(text);
    let text = text.trim();
    if text.is_empty() {
        return Err(WHAT_CAN_BE_READ.into());
    }
    if let Some(found) = settings::read(text) {
        return found;
    }
    if let Some(found) = curl::read(text) {
        return found.map(|wish| vec![wish]);
    }
    if let Some(found) = snippet::read(text) {
        return found.map(|wish| vec![wish]);
    }
    if text.contains(char::is_whitespace) {
        return Err(format!("There is no address of a provider in this text. {WHAT_CAN_BE_READ}"));
    }
    if looks_like_a_key(text) {
        return Err("This looks like a key, not an address. Name the provider first, such as: blinkcode \
                    connect openrouter"
            .into());
    }
    let mut wish = Wish::default();
    Address::read(text)?.put_into(&mut wish);
    Ok(vec![wish])
}

/// What people copy from a page may still have the marks around the code.
fn without_fences(text: &str) -> String {
    let lines = text.trim_start_matches('\u{feff}').lines();
    lines.filter(|line| !line.trim_start().starts_with("```")).collect::<Vec<_>>().join("\n")
}

/// `$NAME`, `%NAME%` and `$env:NAME` become `${NAME}`.
fn with_our_variables(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['$', '%']) {
        out.push_str(&rest[..at]);
        let from = &rest[at..];
        let (sign, after) = from.split_at(1);
        let after_env = after.strip_prefix("env:").unwrap_or(after);
        let name = name_at(after_env);
        if sign == "$" && !name.is_empty() {
            out.push_str(&format!("${{{name}}}"));
            rest = &after_env[name.len()..];
        } else if sign == "%" && !name.is_empty() && after[name.len()..].starts_with('%') {
            out.push_str(&format!("${{{name}}}"));
            rest = &after[name.len() + 1..];
        } else if after.starts_with('{') {
            let end = from.find('}').map_or(from.len(), |end| end + 1);
            out.push_str(&from[..end].replace("${env:", "${"));
            rest = &from[end..];
        } else {
            out.push_str(sign);
            rest = after;
        }
    }
    out + rest
}

fn name_at(text: &str) -> &str {
    if text.starts_with(|c: char| c.is_ascii_digit()) {
        return "";
    }
    let end = text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(text.len());
    &text[..end]
}

/// The name in a text that is nothing but `${NAME}`.
fn only_variable(text: &str) -> Option<&str> {
    let name = text.trim().strip_prefix("${")?.strip_suffix('}')?;
    (!name.is_empty() && name_at(name) == name).then_some(name)
}

/// A key as it stands in an example or in settings.
fn key_from(text: &str) -> Key {
    let text = with_our_variables(text.trim());
    if let Some(name) = only_variable(&text) {
        return Key::Variable(name.into());
    }
    if text.contains("${") || text.contains("$(") || is_stand_in(&text) {
        return Key::Needed;
    }
    Key::Given(Secret::new(text))
}

/// Whether documentation means "put yours here".
fn is_stand_in(text: &str) -> bool {
    let small = text.to_lowercase();
    let shouted = text.contains('_') && !text.contains(|c: char| c.is_ascii_lowercase() || c.is_whitespace());
    let marks = ["<", ">", "{", "}", "...", "…", "xxx", "***", "your", "api_key", "api-key", "apikey", " "];
    // What people write for a server that asks for no key.
    let nothing =
        ["", "empty", "none", "no-key", "not-needed", "dummy", "ollama", "lm-studio", "key", "token"];
    shouted || marks.iter().any(|mark| small.contains(mark)) || nothing.contains(&small.as_str())
}

/// A header or a parameter by whose name nobody should read its value.
fn is_secret_name(name: &str) -> bool {
    let small = name.to_lowercase();
    ["key", "token", "secret", "auth", "cookie", "password", "credential", "signature"]
        .iter()
        .any(|word| small.contains(word))
}

pub fn looks_like_a_key(text: &str) -> bool {
    let known = ["sk-", "sk_", "gsk_", "xai-", "AIza", "blnk_", "hf_", "nvapi-", "r8_", "csk-", "pplx-"];
    known.iter().any(|start| text.starts_with(start))
        || (text.len() >= 24
            && !text.contains(['.', ':', '/'])
            && text.contains(|c: char| c.is_ascii_digit()))
}

impl Wish {
    /// Takes one header of a request or of settings: the key, something worth keeping, or nothing.
    fn header(&mut self, name: &str, value: &str) {
        let (name, small, value) =
            (name.trim(), name.trim().to_lowercase(), with_our_variables(value.trim()));
        // Every program sets these for itself.
        let own = ["content-type", "content-length", "host", "connection", "user-agent", "anthropic-version"];
        if own.contains(&small.as_str()) || small.starts_with("accept") || value.is_empty() {
            return;
        }
        if small == "authorization" {
            let bearer = value.split_once(char::is_whitespace);
            return match bearer.filter(|(kind, _)| kind.eq_ignore_ascii_case("bearer")) {
                Some((_, key)) => self.key_in(key, None),
                None => self.notes.push(
                    "Its Authorization header is not a Bearer key, so it was left out. Set headersHelper to a \
                     command that prints the headers."
                        .into(),
                ),
            };
        }
        if ["x-api-key", "api-key", "x-goog-api-key"].contains(&small.as_str()) {
            return self.key_in(&value, Some(small));
        }
        if is_secret_name(&small) && !value.contains("${") {
            if self.key == Key::NotSaid {
                return self.key_in(&value, Some(name.into()));
            }
            self.notes.push(format!(
                "The header {name} holds a secret, so it was left out. Put it into a variable and write \
                 \"{name}\": \"${{VARIABLE}}\"."
            ));
            return;
        }
        if value.contains("${") || !is_stand_in(&value.replace(' ', "")) {
            self.headers.insert(name.into(), value);
        }
    }

    fn key_in(&mut self, text: &str, header: Option<String>) {
        if text.contains("$(") {
            self.notes.push("The example gets its key from a command. The command was not run.".into());
        }
        self.key = key_from(text);
        self.key_header = header;
    }

    fn model(&mut self, name: &str) {
        let name = name.trim();
        let real = !name.is_empty() && !name.contains(char::is_whitespace) && !name.contains("${");
        if real && !is_stand_in(name) && !self.models.iter().any(|model| model == name) {
            self.models.push(name.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_of_every_shell_become_ours() {
        for (text, ours) in [
            ("Bearer $A_KEY", "Bearer ${A_KEY}"),
            ("${A_KEY}", "${A_KEY}"),
            ("${env:A_KEY}!", "${A_KEY}!"),
            ("$env:A_KEY", "${A_KEY}"),
            ("%A_KEY%", "${A_KEY}"),
            ("50% of $5", "50% of $5"),
            ("é$é%", "é$é%"),
        ] {
            assert_eq!(with_our_variables(text), ours, "{text}");
        }
    }

    #[test]
    fn a_stand_in_is_not_a_key() {
        for text in [
            "YOUR_API_KEY",
            "<token>",
            "sk-...",
            "sk-xxxxxxxx",
            "your-key",
            "EMPTY",
            "ollama",
            "GEMINI_API_KEY",
        ] {
            assert_eq!(key_from(text), Key::Needed, "{text}");
        }
        assert_eq!(key_from("sk-real4711"), Key::Given(Secret::new("sk-real4711")));
        assert_eq!(key_from("$ACME"), Key::Variable("ACME".into()));
    }

    #[test]
    fn a_key_alone_is_never_repeated() {
        let words = read("sk-or-v1-0123456789abcdef").unwrap_err();
        assert!(words.contains("looks like a key") && !words.contains("0123"), "{words}");
    }
}
