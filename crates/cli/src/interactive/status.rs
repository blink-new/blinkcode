//! What `/status` says about a session, beside what the screen knows itself. Nothing here
//! waits for the network.

use std::sync::Arc;

use blinkcode_config::{Behavior, Config, InstructionState, Instructions, Level, Severity};
use blinkcode_models::{ASKS_BEHIND, Endpoint, Key, Providers, ZeroRetention};
use blinkcode_protocol::{EventBody, Masker};
use serde_json::Value;

use crate::{
    out,
    provider_key::NONE_NEEDED,
    session::{Live, problems, refuses, spent_in_words, zero_retention},
};

/// What a session knows about itself.
pub struct About {
    /// Its first line.
    pub start: Value,
    pub live: Arc<Live>,
    /// The kinds of agents, those of the person and ours, each with what it is for.
    pub kinds: [Vec<(String, String)>; 2],
    /// With `--bare` nothing of the project is read, so nothing waits.
    pub is_bare: bool,
    pub masker: Masker,
    pub rules: Option<crate::session::Ledger>,
    pub providers: Providers,
    /// The model that answers now, when it is another one than at the start.
    pub model: Option<String>,
}

/// Where the key of a provider comes from that was chosen during the session, without opening the keychain for it. The
/// client doesn't tell its key, so this goes by what the provider asks for.
fn key_in_words(provider: &str, config: &Config) -> String {
    let own = config.settings().providers.get(provider).and_then(|own| own.api_key_env.clone());
    let mut names: Vec<String> = own.into_iter().collect();
    match Endpoint::preset(provider).map(|preset| preset.key) {
        Some(Key::Env(usual)) => names.extend(usual),
        Some(Key::Command(_)) => return "apiKeyHelper".into(),
        _ => {}
    }
    let is_set = |name: &&String| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    match names.iter().find(is_set) {
        Some(name) => name.clone(),
        None if names.is_empty() => "needs no key".into(),
        None => "your saved key".into(),
    }
}

/// Names and values, from the first line of the session and from the settings.
pub fn rows(about: &About, config: &Config, timed: Option<&EventBody>) -> Vec<(String, String)> {
    let About { start, live, .. } = about;
    let text = |name: &str| start[name].as_str().unwrap_or_default().to_owned();
    let model = about.model.as_deref().or(start["model"].as_str()).unwrap_or_default();
    let (provider, client, _) = about.providers.of(model);
    let source = match text("key_source").as_str() {
        _ if provider != about.providers.first() => key_in_words(&provider, config),
        NONE_NEEDED => "needs no key".to_owned(),
        source => source.to_owned(),
    };
    let mut out = vec![
        ("Session".to_owned(), text("session_id")),
        ("Sign-in".to_owned(), format!("{}, {source}", client.endpoint().title())),
    ];
    let read = Instructions::load(config, &refuses(config));
    let read = read.files().iter().filter(|file| file.state == InstructionState::Loaded);
    let read: Vec<_> = read.map(|file| out::short(&file.origin.file.display().to_string())).collect();
    out.push(("Instructions".to_owned(), read.join(", ")));
    for (name, key) in [("Model set in", "model"), ("Thinking set in", "effort")] {
        // Without an origin it is our own choice, and that goes without saying.
        let origin = config.origin(key).filter(|origin| origin.level != Level::BuiltIn);
        out.extend(origin.map(|origin| (name.to_owned(), format!("{}: {origin}", origin.level.name()))));
    }
    let files = config.files_read().into_iter().map(|file| out::short(&file.display().to_string()));
    out.push(("Settings".to_owned(), files.collect::<Vec<_>>().join(", ")));
    out.push(("Rules".to_owned(), rules(config)));
    // What was spent is on `/usage`. Here it matters how much of a limit is left.
    if !config.spending_limits().is_empty() {
        out.push(("Spent".to_owned(), spent_in_words(config)));
    }
    for rules in config.company_rules() {
        out.push(("Company".to_owned(), format!("{}: {}", rules.source, rules.says.join("; "))));
    }
    if let Some(EventBody::CallTimed { id, .. }) = timed {
        out.extend(timed.and_then(last_answer).map(|said| ("Last answer".to_owned(), said)));
        // In a row of its own, for only the whole of it finds the call at the provider.
        out.extend(id.clone().map(|id| ("Call".to_owned(), id)));
    }
    let folders = &config.settings().permissions.additional_directories;
    out.push(("Additional folders".to_owned(), folders.join(", ")));
    let trust = match (config.held_back().len(), config.trust().trusted) {
        (0, true) => "This project is trusted".to_owned(),
        // It brings nothing that would need a yes.
        (0, false) => String::new(),
        (held, _) => format!("{held} off until trusted · /trust"),
    };
    out.push(("Trust".to_owned(), trust));
    let kept = match zero_retention(config) {
        ZeroRetention::Off => None,
        ZeroRetention::Wanted => {
            Some(format!("where nothing of them is kept; Blink or OpenRouter {ASKS_BEHIND}"))
        }
        ZeroRetention::Required => {
            Some("only to this computer, or where your company says that nothing is kept".to_owned())
        }
    };
    out.extend(kept.map(|kept| ("Your requests".to_owned(), kept)));
    let network = blinkcode_net::settings_in_words(&blinkcode_net::Settings::from_env());
    out.extend(network.into_iter().map(|(name, said)| match said {
        Ok(said) => (name.to_owned(), said),
        // The page shows a problem at once, and the rest only with the details.
        Err(why) => ("Problem".to_owned(), format!("{name} {why}")),
    }));
    let speak_up = problems(&live.now()).into_iter().filter(|note| note.speaks_up);
    out.extend(speak_up.map(|note| ("Problem".to_owned(), out::short(&note.text))));
    let hints = config.problems().iter().filter(|problem| problem.severity == Severity::Hint);
    out.extend(hints.map(|problem| ("Note".to_owned(), out::short(&problem.to_string()))));
    out.extend(live.set_up().into_iter().map(|text| ("Note".to_owned(), text)));
    out
}

/// `2 allow, 1 deny`
fn rules(config: &Config) -> String {
    let rules = config.permission_rules();
    let count = |wanted: Behavior, name: &str| {
        let count = rules.iter().filter(|rule| rule.behavior == wanted).count();
        (count > 0).then(|| format!("{count} {name}"))
    };
    let parts = [(Behavior::Allow, "allow"), (Behavior::Ask, "ask"), (Behavior::Deny, "deny")];
    let said: Vec<_> = parts.into_iter().filter_map(|(behavior, name)| count(behavior, name)).collect();
    said.join(", ")
}

/// `12.6s, connected after 0.4s, first word after 6.1s`
fn last_answer(timed: &EventBody) -> Option<String> {
    let EventBody::CallTimed { first_token_ms, duration_ms, connected_ms, .. } = timed else {
        return None;
    };
    let seconds = |ms: u64| format!("{:.1}s", ms as f64 / 1_000.0);
    let mut said = match first_token_ms {
        Some(_) => seconds(*duration_ms),
        None => format!("none in {}", seconds(*duration_ms)),
    };
    let parts = [("connected after", connected_ms), ("first word after", first_token_ms)];
    for (what, ms) in parts.into_iter().filter_map(|(what, ms)| Some((what, (*ms)?))) {
        said.push_str(&format!(", {what} {}", seconds(ms)));
    }
    Some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_answer_is_told_in_one_line() {
        let timed = |first: Option<u64>, connected: Option<u64>| EventBody::CallTimed {
            model: "a/b".into(),
            id: None,
            first_byte_ms: first,
            first_token_ms: first,
            duration_ms: 12_550,
            connections: 1,
            connected_ms: connected,
        };
        let said = last_answer(&timed(Some(6_120), Some(400))).unwrap();
        assert_eq!(said, "12.6s, connected after 0.4s, first word after 6.1s");
        assert_eq!(last_answer(&timed(None, None)).unwrap(), "none in 12.6s");
    }
}
