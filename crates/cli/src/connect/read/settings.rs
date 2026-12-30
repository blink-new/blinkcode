//! Lines from the settings of other tools: OpenCode, Codex and Claude Code, and our own.

use std::collections::BTreeMap;

use blinkcode_config::Protocol;
use serde_json::{Map, Value};

use super::{Address, Key, Wish, curl, key_from, with_our_variables};

/// `None` when the text is neither JSON nor TOML about a provider.
pub fn read(text: &str) -> Option<Result<Vec<Wish>, String>> {
    let wishes = if is_toml(text) { from_toml(text) } else { from_json(text)? };
    Some(match wishes {
        Ok(wishes) if wishes.is_empty() => {
            Err("These settings name no provider with an address. Copy the lines with its address too."
                .into())
        }
        wishes => wishes,
    })
}

fn is_toml(text: &str) -> bool {
    text.lines().map(str::trim_start).any(|line| {
        line.starts_with("[model_providers")
            || line.starts_with("openai_base_url")
            || line.starts_with("base_url =")
    }) && !text.contains('(')
}

fn from_json(text: &str) -> Option<Result<Vec<Wish>, String>> {
    // Lines from the middle of a file have no brackets around them.
    let whole = if text.starts_with('{') {
        text.to_owned()
    } else if text.starts_with('"') && text.contains('{') {
        format!("{{{text}}}")
    } else {
        return None;
    };
    let root = blinkcode_config::read_json(&whole)?;
    Some(in_json(&root))
}

/// Every provider in the settings of a tool.
pub fn in_json(root: &Value) -> Result<Vec<Wish>, String> {
    if let Some(set) = root.get("env").and_then(Value::as_object)
        && let Some(found) = curl::from_claude_variables(&texts(set))
    {
        return found.map(|mut wish| {
            if let Some(model) = root.get("model").and_then(Value::as_str) {
                wish.model(model);
            }
            vec![wish]
        });
    }
    let named = ["providers", "provider"].iter().find_map(|key| root.get(key)?.as_object());
    // Somebody who copied one entry has its name as the only key, or not even that.
    let one = Map::from_iter([(String::new(), root.clone())]);
    let entries = named.or_else(|| if address_in(root).is_some() { Some(&one) } else { root.as_object() });
    let mut wishes = Vec::new();
    for (name, entry) in entries.into_iter().flatten() {
        if let Some(address) = address_in(entry) {
            wishes.push(from_entry(name, entry, address)?);
        }
    }
    Ok(wishes)
}

/// OpenCode writes the address into `settings`, and into `options` before that. Ours stands alone.
fn address_in(entry: &Value) -> Option<&str> {
    let places = [entry.get("settings"), entry.get("options"), Some(entry)];
    places.into_iter().flatten().find_map(|place| {
        ["baseURL", "baseUrl", "base_url"].iter().find_map(|name| place.get(name)?.as_str())
    })
}

fn from_entry(name: &str, entry: &Value, address: &str) -> Result<Wish, String> {
    let mut wish = Wish { title: text_of(entry, "name"), ..Wish::default() };
    wish.id = Some(name.to_owned()).filter(|name| !name.is_empty());
    Address::read(&of_opencode(address))?.put_into(&mut wish);
    let package = text_of(entry, "package").or_else(|| text_of(entry, "npm")).unwrap_or_default();
    wish.protocol = wish.protocol.or(match text_of(entry, "protocol").as_deref() {
        Some("messages") => Some(Protocol::Messages),
        Some("responses") => Some(Protocol::Responses),
        Some(_) => Some(Protocol::Chat),
        None if package.contains("anthropic") => Some(Protocol::Messages),
        None if package.contains("openai-compatible") => Some(Protocol::Chat),
        None if package.ends_with("openai") => Some(Protocol::Responses),
        None => None,
    });
    let own = [entry.get("settings"), entry.get("options")];
    let written = own.into_iter().flatten().find_map(|place| text_of(place, "apiKey"));
    let first = entry.get("env").and_then(|names| names.get(0)?.as_str().map(str::to_owned));
    if let Some(key) = written {
        wish.key = if key.contains("{file:") { Key::Needed } else { key_from(&of_opencode(&key)) };
    } else if let Some(variable) = text_of(entry, "apiKeyEnv").or(first) {
        wish.key = Key::Variable(variable);
    }
    let headers =
        own.into_iter().flatten().chain([entry]).filter_map(|place| place.get("headers")?.as_object());
    for (name, value) in headers.flatten() {
        wish.header(name, &of_opencode(value.as_str().unwrap_or_default()));
    }
    match entry.get("models") {
        Some(Value::Object(models)) => {
            for (name, model) in models {
                let model = model.as_object();
                let sent = model
                    .and_then(|model| ["id", "modelID", "api_id"].iter().find_map(|key| model.get(*key)));
                wish.model(sent.and_then(Value::as_str).unwrap_or(name));
            }
        }
        Some(Value::Array(models)) => {
            models.iter().filter_map(Value::as_str).for_each(|model| wish.model(model));
        }
        _ => {}
    }
    Ok(wish)
}

/// `{env:NAME}` is how OpenCode names a variable.
fn of_opencode(text: &str) -> String {
    with_our_variables(&text.replace("{env:", "${"))
}

/// The settings of Codex.
pub fn from_toml(text: &str) -> Result<Vec<Wish>, String> {
    let root: Value = toml::from_str(text).map_err(|error| {
        // Its message may repeat the line, and there may be a key in it.
        let line =
            error.span().map_or(1, |span| text[..span.start.min(text.len())].matches('\n').count() + 1);
        format!("Line {line} of these settings is not TOML. Copy whole lines.")
    })?;
    let (used, model) = (text_of(&root, "model_provider"), text_of(&root, "model"));
    let mut wishes = Vec::new();
    for (name, entry) in root.get("model_providers").and_then(Value::as_object).into_iter().flatten() {
        let Some(address) = text_of(entry, "base_url") else { continue };
        let mut wish = from_codex(entry, &address)?;
        wish.id = Some(name.clone());
        if let Some(model) = model.as_ref().filter(|_| used.as_ref() == Some(name)) {
            wish.model(model);
        }
        // The one in use comes first.
        let at = if used.as_ref() == Some(name) { 0 } else { wishes.len() };
        wishes.insert(at, wish);
    }
    if let Some(address) = text_of(&root, "openai_base_url") {
        let mut wish = Wish { protocol: Some(Protocol::Responses), ..Wish::default() };
        Address::read(&address)?.put_into(&mut wish);
        wish.key = Key::Variable("OPENAI_API_KEY".into());
        wishes.push(wish);
    } else if let Some(address) = text_of(&root, "base_url") {
        wishes.push(from_codex(&root, &address)?);
    }
    Ok(wishes)
}

fn from_codex(entry: &Value, address: &str) -> Result<Wish, String> {
    let mut wish = Wish { title: text_of(entry, "name"), ..Wish::default() };
    Address::read(address)?.put_into(&mut wish);
    wish.protocol = Some(match text_of(entry, "wire_api").as_deref() {
        Some("chat") => Protocol::Chat,
        _ => Protocol::Responses,
    });
    if let Some(variable) = text_of(entry, "env_key") {
        wish.key = Key::Variable(variable);
    } else if let Some(token) = text_of(entry, "experimental_bearer_token") {
        wish.key = key_from(&token);
    } else if entry.get("auth").is_some() {
        wish.key = Key::Needed;
        wish.notes.push("It gets its key from a command. The command was not run.".into());
    }
    let table = |name: &str| entry.get(name).and_then(Value::as_object).map(texts).unwrap_or_default();
    wish.query.extend(table("query_params"));
    for (name, value) in table("http_headers") {
        wish.header(&name, &value);
    }
    for (name, variable) in table("env_http_headers") {
        wish.header(&name, &format!("${{{variable}}}"));
    }
    Ok(wish)
}

fn text_of(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_owned)
}

fn texts(map: &Map<String, Value>) -> BTreeMap<String, String> {
    map.iter()
        .map(|(name, value)| (name.clone(), value.as_str().map_or_else(|| value.to_string(), str::to_owned)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Wish {
        let mut all = super::super::read(text).unwrap_or_else(|problem| panic!("{text}: {problem}"));
        assert_eq!(all.len(), 1, "{text}");
        all.remove(0)
    }

    // The forms are those of https://opencode.ai/docs/providers, with other names.
    #[test]
    fn a_provider_of_opencode_is_read_from_the_file_or_a_few_lines() {
        let entry = r#""acme": { "name": "Acme", "env": ["ACME_API_KEY"],
            "package": "@opencode/ai/providers/openai-compatible",
            "settings": { "baseURL": "https://llm.acme.example/v1", }, // here
            "headers": { "X-Team": "tools" },
            "models": { "coder": { "name": "Coder" }, "short": { "id": "org/long-name" } }, }"#;
        for text in
            [format!("{{ \"providers\": {{ {entry} }} }}"), entry.to_owned(), format!("{{ {entry} }}")]
        {
            let wish = one(&text);
            assert_eq!(wish.id.as_deref(), Some("acme"));
            assert_eq!(wish.title.as_deref(), Some("Acme"));
            assert_eq!(wish.address, "https://llm.acme.example/v1");
            assert_eq!(wish.protocol, Some(Protocol::Chat));
            assert_eq!(wish.key, Key::Variable("ACME_API_KEY".into()));
            assert_eq!(wish.headers["X-Team"], "tools");
            assert_eq!(wish.models, ["coder", "org/long-name"]);
        }
        let old = one(r#"{"provider": {"acme": {"npm": "@ai-sdk/anthropic",
            "options": {"baseURL": "https://acme.example/v1", "apiKey": "{env:ACME}"}}}}"#);
        assert_eq!((old.protocol, old.key), (Some(Protocol::Messages), Key::Variable("ACME".into())));
    }

    // https://developers.openai.com/codex/config-advanced
    #[test]
    fn a_provider_of_codex_keeps_its_query_and_its_headers() {
        let all = super::super::read(
            r#"
model = "the-model"
model_provider = "azure"
[model_providers.local]
base_url = "http://localhost:11434/v1"
[model_providers.azure]
name = "Azure"
base_url = "https://acme.openai.azure.com/openai"
env_key = "AZURE_OPENAI_API_KEY"
query_params = { api-version = "2025-04-01-preview" }
wire_api = "responses"
http_headers = { "X-Example" = "value" }
env_http_headers = { "X-Features" = "FEATURES" }"#,
        )
        .unwrap();
        assert_eq!(all[0].id.as_deref(), Some("azure"), "the one in use comes first");
        assert_eq!(all[0].query["api-version"], "2025-04-01-preview");
        assert_eq!(all[0].headers["X-Features"], "${FEATURES}");
        assert_eq!(all[0].models, ["the-model"]);
        assert_eq!(all[1].address, "http://localhost:11434/v1");
        assert_eq!(all[1].protocol, Some(Protocol::Responses));
    }

    // https://code.claude.com/docs/en/llm-gateway-connect
    #[test]
    fn claude_codes_settings_and_exports_say_the_same() {
        let json = r#"{"env": {"ANTHROPIC_BASE_URL": "https://gateway.example", "ANTHROPIC_AUTH_TOKEN": "sk-real1",
            "ANTHROPIC_CUSTOM_HEADERS": "X-Team: tools\nX-Token: hidden", "ANTHROPIC_MODEL": "big[1m]"}}"#;
        let shell = "export ANTHROPIC_BASE_URL=https://gateway.example\nexport ANTHROPIC_AUTH_TOKEN=\"sk-real1\"\n\
                     export ANTHROPIC_CUSTOM_HEADERS=$'X-Team: tools\\nX-Token: hidden'\nexport ANTHROPIC_MODEL='big[1m]'";
        let wish = one(json);
        assert_eq!(wish, one(shell));
        assert_eq!(wish.protocol, Some(Protocol::Messages));
        assert_eq!(wish.key, Key::Given(blinkcode_protocol::Secret::new("sk-real1")));
        assert_eq!(wish.headers.len(), 1, "the second one is a secret");
        assert!(wish.notes[0].contains("X-Token") && !wish.notes[0].contains("hidden"));
        assert_eq!(wish.models, ["big"]);
    }

    #[test]
    fn settings_without_an_address_say_what_is_missing() {
        let words = super::super::read(r#"{"providers": {"openai": {"headers": {"A": "b"}}}}"#).unwrap_err();
        assert!(words.contains("address"), "{words}");
        let broken = super::super::read(
            "[model_providers.a]\nbase_url = \"https://a.example\nenv_key = \"sk-secret\"",
        )
        .unwrap_err();
        assert!(broken.contains("Line 2") && !broken.contains("sk-secret"), "{broken}");
    }
}
