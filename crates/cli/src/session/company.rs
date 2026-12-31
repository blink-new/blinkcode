//! Rules of the company that hold for the program as a whole. One that this version can't keep
//! stops the start or is named: none is passed over in silence.

use blinkcode_config::Config;
use blinkcode_models::{Endpoint, is_passed_on};
use blinkcode_update::{Version, this_version};

/// Whether this version of the program may be used, and how to get one that may.
pub fn may_start(config: &Config) -> Result<(), String> {
    let this = this_version();
    let policy = config.policy();
    policy.version(&this.to_string()).map_err(|refused| {
        let newest = policy.sources().iter().filter_map(|source| source.policy.versions.maximum.as_deref());
        let newest = newest.filter_map(|text| Version::parse(text.trim().trim_start_matches('v')).ok()).min();
        let how = match newest.filter(|newest| *newest < this) {
            Some(newest) => format!("blinkcode update --to {newest}"),
            None => "blinkcode update".into(),
        };
        format!("{refused}. This installs one that is allowed: {how}")
    })
}

/// With a rule against providers that keep something, only a model on this computer is sure to
/// fulfil it: no provider tells us in its answers what it keeps.
pub fn keeps_nothing(config: &Config, endpoint: &Endpoint, model: &str) -> Result<(), String> {
    if !config.policy().zero_data_retention_only() || endpoint.stays_here() && !is_passed_on(model) {
        return Ok(());
    }
    Err(format!(
        "Your company wants only providers that keep nothing. This version can't tell that about {model} at {}, so only a model on this computer can be used, such as `--model ollama:NAME`.",
        endpoint.title()
    ))
}

/// Searches go to services that may keep them.
pub fn may_search(config: &Config) -> bool {
    let policy = config.policy();
    !policy.zero_data_retention_only() && ["tavily", "brave"].iter().all(|name| policy.provider(name).is_ok())
}

/// What the company wrote and has no effect as it stands.
pub fn not_applied(config: &Config) -> Vec<String> {
    let without = config
        .policy()
        .sources()
        .iter()
        .filter(|source| source.policy.offline_hours.is_some() && source.policy.rules_from.is_none());
    without
        .map(|source| {
            format!(
                "{}: `policy.offlineHours` has no effect without `policy.rulesFrom`, the address its rules come from.",
                source.name
            )
        })
        .collect()
}
