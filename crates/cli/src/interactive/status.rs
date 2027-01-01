//! What `/status` says about a session, beside what the screen knows itself. Nothing here
//! waits for the network.

use std::sync::Arc;

use blinkcode_config::{Behavior, Config, InstructionState, Instructions, Level};
use blinkcode_models::{ASKS_BEHIND, Providers, ZeroRetention};
use blinkcode_protocol::Masker;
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
    pub rules: Option<crate::session::Look>,
    pub providers: Providers,
}

/// Names and values, from the first line of the session and from the settings.
pub fn rows(about: &About, config: &Config) -> Vec<(String, String)> {
    let About { start, live, .. } = about;
    let text = |name: &str| start[name].as_str().unwrap_or_default().to_owned();
    let (_, client, _) = about.providers.of(start["model"].as_str().unwrap_or_default());
    let source = match text("key_source").as_str() {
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
    let files = [Level::User, Level::Project, Level::ProjectLocal]
        .into_iter()
        .filter_map(|level| config.file_of(level))
        .filter(|file| file.exists())
        .map(|file| out::short(&file.display().to_string()));
    out.push(("Settings".to_owned(), files.collect::<Vec<_>>().join(", ")));
    out.push(("Rules".to_owned(), rules(config)));
    // What was spent is on `/usage`. Here it matters how much of a limit is left.
    if !config.spending_limits().is_empty() {
        out.push(("Spent".to_owned(), spent_in_words(config)));
    }
    for rules in config.company_rules() {
        out.push(("Company".to_owned(), format!("{}: {}", rules.source, rules.says.join("; "))));
    }
    let folders = &config.settings().permissions.additional_directories;
    out.push(("Additional folders".to_owned(), folders.join(", ")));
    let trust = match (config.held_back().len(), config.trust().trusted) {
        (0, true) => "This project is trusted".to_owned(),
        (0, false) => "Nothing in this project runs on its own".to_owned(),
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
    if said.is_empty() { "No custom rules".to_owned() } else { said.join(", ") }
}
