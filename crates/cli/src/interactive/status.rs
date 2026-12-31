//! What `/status` says about a session, beside what the screen knows itself. Nothing here
//! waits for the network.

use blinkcode_config::{Behavior, Config, Level, Severity};
use blinkcode_models::{ASKS_BEHIND, ZeroRetention};
use serde_json::Value;

use crate::session::{own_models, spent_in_words};

/// Names and values, from the first line of the session and from the settings.
pub fn rows(start: &Value, config: &Config) -> Vec<(String, String)> {
    let text = |name: &str| start[name].as_str().unwrap_or_default().to_owned();
    let mut out = vec![
        ("Session".to_owned(), text("session_id")),
        ("Sign-in".to_owned(), format!("{}, {}", text("provider"), text("key_source"))),
    ];
    for (name, key) in [("Model set in", "model"), ("Thinking set in", "effort")] {
        // Without an origin it is our own choice, and that goes without saying.
        let origin = config.origin(key).filter(|origin| origin.level != Level::BuiltIn);
        out.extend(origin.map(|origin| (name.to_owned(), format!("{}: {origin}", origin.level.name()))));
    }
    let files = [Level::User, Level::Project, Level::ProjectLocal]
        .into_iter()
        .filter_map(|level| config.file_of(level))
        .filter(|file| file.exists())
        .map(|file| file.display().to_string());
    out.push(("Settings".to_owned(), files.collect::<Vec<_>>().join(", ")));
    out.push(("Rules".to_owned(), rules(config)));
    out.push(("Spent here".to_owned(), spent_in_words(config)));
    for rules in config.company_rules() {
        out.push(("Company".to_owned(), format!("{}: {}", rules.source, rules.says.join("; "))));
    }
    let folders = &config.settings().permissions.additional_directories;
    out.push(("More folders".to_owned(), folders.join(", ")));
    let trust = match (config.held_back().len(), config.trust().trusted) {
        (0, true) => "this project is trusted".to_owned(),
        (0, false) => "this project brings nothing that would run".to_owned(),
        (held, _) => format!("{held} off, see /trust"),
    };
    out.push(("Trust".to_owned(), trust));
    let kept = match own_models::zero_retention(config) {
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
    out.extend(network.into_iter().map(|(name, said)| (name.to_owned(), said)));
    for problem in config.problems().iter().filter(|problem| problem.severity != Severity::Hint) {
        out.push(("Problem".to_owned(), format!("{}: {}", problem.origin, problem.message)));
    }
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
    if said.is_empty() { "none of your own".to_owned() } else { said.join(", ") }
}
