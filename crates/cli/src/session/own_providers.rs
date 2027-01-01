//! The places a person gets models from besides Blink, as their settings describe them.

use blinkcode_account::Hosts;
use blinkcode_config::{Config, Level, Protocol, Provider};
use blinkcode_models::{Dialect, Endpoint, Format, Key, ReasoningStyle};

use super::BLINK;

/// The conversation itself, which no setting replaces.
const OURS: [&str; 7] = ["model", "stream", "messages", "input", "instructions", "system", "tools"];

pub fn other_provider(config: &Config, name: &str) -> Option<Endpoint> {
    let own = config.settings().providers.get(name);
    let mut endpoint = match (Endpoint::preset(name), own.and_then(|own| own.base_url.as_ref())) {
        (Some(preset), None) => preset,
        (Some(preset), Some(url)) => preset.moved_to(url),
        (None, Some(url)) if own.is_some_and(|own| own.protocol == Some(Protocol::Messages)) => {
            Endpoint::anthropic_compatible(name, url)
        }
        (None, Some(url)) => Endpoint::openai_compatible(name, url),
        (None, None) => return None,
    };
    if let Some(own) = own {
        adjust(&mut endpoint, own);
        endpoint.keeps_nothing = keeps_nothing(config, name);
        if own.api_key_helper.is_some() {
            endpoint.key_lasts_ms = own.api_key_helper_ttl_ms.or(config.settings().api_key_helper_ttl_ms);
        }
    }
    Some(endpoint)
}

/// Blink's gateway at the address it has here.
pub fn blink(config: &Config, hosts: &Hosts) -> Endpoint {
    let mut endpoint = Endpoint::blink();
    let usual =
        std::mem::replace(&mut endpoint.base_url, hosts.ai("").to_string().trim_end_matches('/').to_owned());
    // Whoever answers at another address may read over the wish to keep nothing, and what is said of
    // Blink isn't said of them.
    let is_blink = endpoint.base_url == usual || endpoint.stays_here();
    endpoint.dialect.zero_retention &= is_blink;
    if endpoint.base_url != usual {
        // Nor may they unpack, or hand on a tool that comes later.
        endpoint.dialect.gzip_up_to = None;
        endpoint.dialect.late_tools.clear();
    }
    endpoint.keeps_nothing = is_blink && keeps_nothing(config, BLINK);
    endpoint
}

/// Whether somebody who may say so says that this provider keeps nothing. Where the company allows no
/// others, that is the company alone.
fn keeps_nothing(config: &Config, name: &str) -> bool {
    let said = config.settings().providers.get(name).and_then(|own| own.keeps_nothing);
    let may_say_so = !config.policy().zero_data_retention_only()
        || config
            .origin_at(&["providers", name, "keepsNothing"])
            .is_some_and(|origin| origin.level == Level::Company);
    said == Some(true) && may_say_so
}

fn adjust(endpoint: &mut Endpoint, own: &Provider) {
    if let Some(protocol) = own.protocol {
        endpoint.formats = vec![format(protocol)];
    }
    if let Some(name) = &own.name {
        endpoint.name.clone_from(name);
    }
    if let Some(variable) = &own.api_key_env {
        endpoint.key = Key::Env(vec![variable.clone()]);
    }
    if let Some(line) = &own.api_key_helper {
        endpoint.key = Key::Command(shell(line));
    }
    if own.key_header.is_some() {
        endpoint.key_header.clone_from(&own.key_header);
    }
    endpoint.headers.extend(own.headers.clone());
    let fields = own.extra_fields.iter().filter(|(name, _)| !OURS.contains(&name.as_str()));
    endpoint.dialect.body.extend(fields.map(|(name, value)| (name.clone(), value.clone())));
    endpoint.query.extend(own.query.clone());
    if let Some(line) = &own.headers_helper {
        endpoint.headers_command = shell(line);
    }
    // A server we know nothing about isn't told how hard to think, unless somebody says it can be.
    let has_efforts =
        own.models.values().any(|model| model.efforts.as_ref().is_some_and(|all| !all.is_empty()));
    if has_efforts && endpoint.dialect.reasoning == ReasoningStyle::None {
        endpoint.dialect.reasoning = ReasoningStyle::Effort;
    }
    endpoint.dialect.change(&own.compatibility.clone().into_iter().collect());
    if own.list_models == Some(false) {
        endpoint.models_url = Some(String::new());
    }
    if let Some(wait) = own.start_timeout_ms {
        endpoint.first_byte_seconds = wait.div_ceil(1000).max(1);
    }
    if let Some(silence) = own.idle_timeout_ms {
        endpoint.idle_seconds = silence.div_ceil(1000).max(1);
    }
    endpoint.parallel = own.parallel.and_then(|most| usize::try_from(most).ok());
}

pub fn format(protocol: Protocol) -> Format {
    match protocol {
        Protocol::Chat => Format::Chat,
        Protocol::Responses => Format::Responses,
        Protocol::Messages => Format::Messages,
    }
}

/// A line of a person's settings, as their shell runs it.
fn shell(line: &str) -> Vec<String> {
    let start = if cfg!(windows) { ["cmd", "/C"] } else { ["sh", "-c"] };
    start.into_iter().chain([line]).map(str::to_owned).collect()
}

/// Why a provider of the settings can't be used at all.
pub fn complaint(config: &Config, name: &str) -> Option<String> {
    let is_there = config.settings().providers.contains_key(name);
    (is_there && other_provider(config, name).is_none())
        .then(|| format!("Missing provider URL for `{name}`. Set `baseUrl` in your provider settings."))
}

/// What a person wrote about their providers and this version doesn't do, one line each.
pub fn problems(config: &Config) -> Vec<String> {
    let mut found = Vec::new();
    for (name, own) in &config.settings().providers {
        found.extend(complaint(config, name));
        if own.api_key_helper.is_some() && own.api_key_env.is_some() {
            found
                .push(format!("The provider `{name}` has an `apiKeyHelper`, so its `apiKeyEnv` isn't used."));
        }
        let wrong = Dialect::default().change(&own.compatibility.clone().into_iter().collect());
        found.extend(
            wrong.into_iter().map(|text| format!("`compatibility` of the provider `{name}`: {text}")),
        );
        let ours: Vec<_> = own.extra_fields.keys().filter(|field| OURS.contains(&field.as_str())).collect();
        if !ours.is_empty() {
            let ours: Vec<_> = ours.into_iter().map(String::as_str).collect();
            found.push(format!(
                "The settings of the provider `{name}` can't set {}: that is the conversation itself.",
                ours.join(", ")
            ));
        }
    }
    found
}
