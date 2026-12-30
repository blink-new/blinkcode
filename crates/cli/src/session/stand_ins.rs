//! The models that answer when the chosen one can't.

use blinkcode_config::Config;

use super::Notes;
use crate::headless::args::RunArgs;

/// Those of the command line, or of the settings, as far as this provider has them and the
/// company allows them.
pub fn choose(cli: &RunArgs, config: &Config, provider: &str, notes: &Notes) -> Vec<String> {
    let wanted =
        if cli.fallback_model.is_empty() { &config.settings().fallback_models } else { &cli.fallback_model };
    let mut models = Vec::new();
    for name in wanted {
        let own = name.strip_prefix(provider).and_then(|rest| rest.strip_prefix(':')).unwrap_or(name);
        let is_elsewhere = own
            .split_once(':')
            .is_some_and(|(other, _)| !other.contains('/') && super::other_provider(config, other).is_some());
        if is_elsewhere {
            notes.add(format!("{name} can't answer for a model of {provider}: it is at another provider."));
        } else if let Err(refused) = config.policy().model(provider, own) {
            notes.add(refused.to_string());
        } else {
            models.push(own.to_owned());
        }
    }
    models
}
