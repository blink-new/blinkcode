//! What the company decided, in words for the person it counts for.

use serde_json::Value;

use crate::{
    Behavior, Budget, Config, Level,
    check::clean,
    fetched_rules::shown,
    policy::{McpMatch, Policy, Versions},
};

/// So many names of a list are shown.
const MOST_NAMES: usize = 5;

/// One file or other source of the company, and what it takes away or sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyRules {
    pub source: String,
    pub says: Vec<String>,
}

impl Config {
    /// Everything the company decided, by the place it comes from.
    pub fn company_rules(&self) -> Vec<CompanyRules> {
        let mut all: Vec<CompanyRules> = Vec::new();
        for source in self.policy().sources() {
            add(&mut all, &source.name, limits(&source.policy));
        }
        let rules = self.permission_rules().into_iter().filter(|rule| rule.origin.level == Level::Company);
        for (behavior, word) in
            [(Behavior::Deny, "refuses"), (Behavior::Ask, "asks before"), (Behavior::Allow, "allows")]
        {
            let mut by_file: Vec<(String, Vec<String>)> = Vec::new();
            for rule in rules.clone().filter(|rule| rule.behavior == behavior) {
                let file = rule.origin.file.display().to_string();
                match by_file.iter_mut().find(|(there, _)| *there == file) {
                    Some((_, names)) => names.push(rule.rule),
                    None => by_file.push((file, vec![rule.rule])),
                }
            }
            for (file, names) in by_file {
                add(&mut all, &file, vec![format!("{word} {}", some(&names))]);
            }
        }
        for (file, keys) in self.keys_set_at(Level::Company) {
            if !keys.is_empty() {
                add(&mut all, &file.display().to_string(), vec![format!("sets {}", some(&keys))]);
            }
        }
        all
    }
}

fn add(all: &mut Vec<CompanyRules>, source: &str, says: Vec<String>) {
    match all.iter_mut().find(|there| there.source == source) {
        Some(there) => there.says.extend(says),
        None => all.push(CompanyRules { source: source.to_owned(), says }),
    }
}

fn some(names: &[String]) -> String {
    let shown: Vec<String> = names.iter().take(MOST_NAMES).map(|name| clean(name)).collect();
    let more = names.len().saturating_sub(MOST_NAMES);
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    if shown.is_empty() { "none".into() } else { format!("{}{more}", shown.join(", ")) }
}

/// Each part of a policy in words. Every field is named here, so a new one can't be forgotten.
fn limits(policy: &Policy) -> Vec<String> {
    let Policy {
        allowed_models,
        denied_models,
        allowed_providers,
        denied_providers,
        zero_data_retention_only,
        company_rules_only,
        company_hooks_only,
        denied_modes,
        sandbox_required,
        allowed_mcp_servers,
        denied_mcp_servers,
        allowed_plugin_sources,
        denied_plugin_sources,
        denied_plugins,
        plugins_only,
        plugin_message,
        spending: Budget { session_usd, day_usd, month_usd, turn_steps },
        versions: Versions { minimum, maximum, no_updates },
        allowed_workspaces,
        instructions,
        no_command_line_extensions,
        rules_from,
        offline_hours,
    } = policy;
    let servers = |list: &Vec<McpMatch>| list.iter().map(server).collect::<Vec<_>>();
    let modes: Vec<String> = denied_modes.iter().map(word).collect();
    let kinds: Vec<String> = plugins_only.iter().map(word).collect();
    let (allowed_servers, denied_servers) =
        (allowed_mcp_servers.as_ref().map(servers), servers(denied_mcp_servers));
    let only = |what: &str, list: Option<&Vec<String>>| {
        list.map(|list| format!("only these {what}: {}", some(list)))
    };
    let none = |what: &str, list: &Vec<String>| {
        (!list.is_empty()).then(|| format!("none of these {what}: {}", some(list)))
    };
    let when = |is_set: bool, text: &str| is_set.then(|| text.to_owned());
    let dollars = |limit: &Option<f64>, per: &str| limit.map(|usd| format!("at most ${usd} for {per}"));
    [
        only("models", allowed_models.as_ref()),
        none("models", denied_models),
        only("providers", allowed_providers.as_ref()),
        none("providers", denied_providers),
        when(*zero_data_retention_only, "only providers that keep nothing"),
        when(*company_rules_only, "only its own rules allow something"),
        when(*company_hooks_only, "only its own hooks run"),
        none("modes", &modes),
        when(*sandbox_required, "commands run in the sandbox or not at all"),
        only("MCP servers", allowed_servers.as_ref()),
        none("MCP servers", &denied_servers),
        only("places for plugins", allowed_plugin_sources.as_ref()),
        none("places for plugins", denied_plugin_sources),
        none("plugins", denied_plugins),
        (!kinds.is_empty()).then(|| format!("{} only from itself and from plugins", some(&kinds))),
        when(plugin_message.is_some(), "a message before a plugin is installed"),
        dollars(session_usd, "a session"),
        dollars(day_usd, "a day"),
        dollars(month_usd, "a month"),
        turn_steps.map(|steps| format!("at most {steps} model calls for a prompt")),
        minimum.as_ref().map(|version| format!("no version before {}", clean(version))),
        maximum.as_ref().map(|version| format!("no version after {}", clean(version))),
        when(*no_updates, "no updates"),
        only("workspaces", allowed_workspaces.as_ref()),
        when(instructions.is_some(), "instructions for the model"),
        when(*no_command_line_extensions, "no hooks, servers or plugins from the command line"),
        rules_from.as_ref().map(|url| format!("more rules from {}", clean(&shown(url)))),
        offline_hours.map(|hours| format!("those hold {hours} hours without a network")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A word as it stands in the file.
fn word(value: &impl serde::Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(word)) => word,
        _ => String::new(),
    }
}

fn server(entry: &McpMatch) -> String {
    let McpMatch { name, command, url } = entry;
    let parts = [name.clone(), command.as_ref().map(|line| line.join(" ")), url.clone()];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" at ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        check::fields_of,
        shape::{Shape, Shaped},
    };

    /// Something for each kind of field, so that each of them has something to say.
    fn sample(shape: &Shape) -> Value {
        match shape {
            Shape::Any | Shape::Text => "x".into(),
            Shape::Bool => true.into(),
            Shape::Whole(_) | Shape::Number => 7.into(),
            Shape::List(item) => vec![sample(item)].into(),
            Shape::Choice(choices) => choices.last().unwrap().name.into(),
            Shape::Map(_) | Shape::Names(_) => serde_json::json!({}),
            Shape::Object(fields) => {
                Value::Object(fields.iter().map(|field| (field.key.into(), sample(&field.shape))).collect())
            }
        }
    }

    #[test]
    fn every_rule_has_words() {
        assert!(limits(&Policy::default()).is_empty());
        for field in fields_of(&Policy::SHAPE) {
            let one = serde_json::json!({ field.key: sample(&field.shape) });
            let said = limits(&serde_json::from_value(one.clone()).unwrap());
            assert!(!said.is_empty() && said.iter().all(|text| !text.contains("none:")), "{one}: {said:?}");
        }
    }

    #[test]
    fn a_long_list_is_cut_and_an_empty_one_is_named() {
        let policy =
            serde_json::json!({ "allowedModels": [], "deniedModels": ["a", "b", "c", "d", "e", "f", "g"] });
        let said = limits(&serde_json::from_value(policy).unwrap());
        assert_eq!(said, ["only these models: none", "none of these models: a, b, c, d, e and 2 more"]);
    }
}
