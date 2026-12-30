//! Rules of the company that hold for the program as a whole. One that this version can't keep
//! stops the start or is named: none is passed over in silence.

use blinkcode_config::Config;
use blinkcode_models::Endpoint;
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
    // Ollama passes these on to its own computers.
    let is_passed_on = model.ends_with("-cloud") || model.ends_with(":cloud");
    if !config.policy().zero_data_retention_only() || is_here(endpoint) && !is_passed_on {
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

/// Every address of it leads to this computer.
fn is_here(endpoint: &Endpoint) -> bool {
    let address = |text: &str| {
        let text = endpoint.resolve(text, "", |name| std::env::var(name).ok()).ok()?;
        url::Url::parse(&text).ok()
    };
    let mut addresses = endpoint.addresses().map(address).peekable();
    addresses.peek().is_some()
        && addresses.all(|url| match url.as_ref().and_then(url::Url::host) {
            Some(url::Host::Domain(name)) => name == "localhost",
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        })
}

/// Limits somebody set and this version doesn't keep.
pub fn not_applied(config: &Config) -> Vec<String> {
    let budget = &config.settings().budget;
    let limits = [("budget.dayUsd", budget.day_usd), ("budget.monthUsd", budget.month_usd)];
    let set: Vec<_> = limits.iter().filter(|(_, limit)| limit.is_some()).map(|(name, _)| *name).collect();
    let mut found = Vec::new();
    if !set.is_empty() {
        found.push(format!(
            "This version doesn't keep to {} yet. `budget.sessionUsd` works.",
            set.join(" and ")
        ));
    }
    if config.policy().sources().iter().any(|source| source.policy.offline_hours.is_some()) {
        found
            .push("`policy.offlineHours` has no effect: this version gets no rules over the network.".into());
    }
    found
}
