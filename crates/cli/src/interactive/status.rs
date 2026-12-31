//! What `/status` says about a session, beside what the screen knows itself. Nothing here
//! waits for the network.

use std::sync::Arc;

use blinkcode_config::{Behavior, Config, InstructionState, Instructions, Level};
use serde_json::Value;

use crate::{
    out,
    session::{Live, problems, refuses, spent_in_words},
};

/// What a session knows about itself.
pub struct About {
    /// Its first line.
    pub start: Value,
    pub live: Arc<Live>,
    /// The moment, and what runs then.
    pub hooks: Vec<(String, String)>,
    /// The kinds of agents, those of the person and ours, each with what it is for.
    pub kinds: [Vec<(String, String)>; 2],
    /// With `--bare` nothing of the project is read, so nothing waits.
    pub is_bare: bool,
}

/// Names and values, from the first line of the session and from the settings.
pub fn rows(about: &About, config: &Config) -> Vec<(String, String)> {
    let About { start, live, .. } = about;
    let text = |name: &str| start[name].as_str().unwrap_or_default().to_owned();
    let mut out = vec![
        ("Session".to_owned(), text("session_id")),
        ("Sign-in".to_owned(), format!("{}, {}", text("provider"), text("key_source"))),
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
    if said.is_empty() { "none of your own".to_owned() } else { said.join(", ") }
}
