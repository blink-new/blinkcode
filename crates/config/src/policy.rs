//! What the company decides. Nobody below can weaken it.
//!
//! Each file, and each source the caller adds, stays a policy of its own, and a question is
//! put to all of them. So a second source can only add limits, never lift one.

use std::path::PathBuf;

use blinkcode_protocol::PermissionMode;
use serde_json::Value;

use crate::{
    McpServer, Transport,
    shape::{settings, words},
};

settings! {
    /// The `policy` part of `managed.json`.
    pub struct Policy {
        /// The only models that may be used, such as `deepseek/*`.
        allowed_models "allowedModels": Option<Vec<String>> = Replace, Company;
        /// Models that may not be used.
        denied_models "deniedModels": Vec<String> = Replace, Company;
        /// The only providers that may be used.
        allowed_providers "allowedProviders": Option<Vec<String>> = Replace, Company;
        /// Providers that may not be used.
        denied_providers "deniedProviders": Vec<String> = Replace, Company;
        /// Use only providers that keep nothing.
        zero_data_retention_only "zeroDataRetentionOnly": bool = Replace, Company;
        /// Only the company's permission rules may allow something. Other people's rules, "don't ask
        /// again" and the yes of a hook that isn't the company's don't count. What a mode or the
        /// sandbox lets run without a question still does: `deniedModes` and `sandboxRequired` are
        /// for those.
        company_rules_only "companyRulesOnly": bool = Replace, Company;
        /// Only the company's hooks run.
        company_hooks_only "companyHooksOnly": bool = Replace, Company;
        /// Permission modes nobody may use, such as `bypass`.
        denied_modes "deniedModes": Vec<PermissionMode> = Replace, Company;
        /// Commands run in the sandbox or not at all.
        sandbox_required "sandboxRequired": bool = Replace, Company;
        /// The only MCP servers that may be used.
        allowed_mcp_servers "allowedMcpServers": Option<Vec<McpMatch>> = Replace, Company;
        /// MCP servers that may not be used.
        denied_mcp_servers "deniedMcpServers": Vec<McpMatch> = Replace, Company;
        /// The only places plugins may come from. `*` stands for any text.
        allowed_plugin_sources "allowedPluginSources": Option<Vec<String>> = Replace, Company;
        /// Places plugins may not come from.
        denied_plugin_sources "deniedPluginSources": Vec<String> = Replace, Company;
        /// Plugins that may not be used, as `name@marketplace`.
        denied_plugins "deniedPlugins": Vec<String> = Replace, Company;
        /// Kinds that only the company and plugins may add, not people or projects.
        plugins_only "pluginsOnly": Vec<Customization> = Replace, Company;
        /// Added to the question shown before a plugin is installed.
        plugin_message "pluginMessage": Option<String> = Replace, Company;
        /// Limits on what is spent, in dollars.
        spending "spending": crate::Budget = Replace, Company;
        /// Versions of the program that may be used.
        versions "versions": Versions = Replace, Company;
        /// The only Blink workspaces that may be signed in to, by id.
        allowed_workspaces "allowedWorkspaces": Option<Vec<String>> = Replace, Company;
        /// Instructions for the model that come before all others.
        instructions "instructions": Option<String> = Replace, Company;
        /// Refuse settings, agents, plugins and MCP servers given on the command line.
        no_command_line_extensions "noCommandLineExtensions": bool = Replace, Company;
        /// An https address with more rules, in the form of `managed.json`. They are fetched again every hour.
        rules_from "rulesFrom": Option<String> = Replace, Company;
        /// Hours the rules from there hold when they can't be fetched, 72 unless you say so. Then nothing starts.
        offline_hours "offlineHours": Option<u64> = Replace, Company;
    }

    /// Which MCP servers are meant. Every part that is there must match.
    pub struct McpMatch {
        /// The server's name.
        name "name": Option<String> = Replace, Company;
        /// The program and its arguments, exactly.
        command "command": Option<Vec<String>> = Replace, Company;
        /// The address, where `*` stands for any text.
        url "url": Option<String> = Replace, Company;
    }

    /// Versions of the program that may be used.
    pub struct Versions {
        /// The oldest one.
        minimum "minimum": Option<String> = Replace, Company;
        /// The newest one.
        maximum "maximum": Option<String> = Replace, Company;
        /// Never look for new versions.
        no_updates "noUpdates": bool = Replace, Company;
    }
}

words! {
    /// Something a person or project can add.
    pub enum Customization {
        #[default]
        Skills = "skills",
        Agents = "agents",
        Hooks = "hooks",
        Mcp = "mcp",
    }
}

/// The policies of all sources.
#[derive(Debug, Clone, Default)]
pub struct Policies {
    pub(crate) sources: Vec<PolicySource>,
}

#[derive(Debug, Clone)]
pub struct PolicySource {
    /// Where it came from, for messages.
    pub name: String,
    pub policy: Policy,
}

/// Why something is refused. Written for the person, and names the source.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{what} is refused by {source_name}")]
pub struct Refused {
    pub what: String,
    pub source_name: String,
}

/// The program must not start: a company policy is there and can't be followed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}: {message}. Blink Code doesn't start without your company's rules. Please ask your administrator.", .file.display())]
pub struct PolicyError {
    pub file: PathBuf,
    pub message: String,
}

impl Policies {
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn sources(&self) -> &[PolicySource] {
        &self.sources
    }

    pub fn model(&self, provider: &str, model: &str) -> Result<(), Refused> {
        let full = format!("{provider}/{model}");
        let hits = |list: &[String]| list.iter().any(|entry| like(entry, model) || like(entry, &full));
        self.check(format!("the model {model}"), |policy| {
            policy.allowed_models.as_ref().is_none_or(|list| hits(list)) && !hits(&policy.denied_models)
        })?;
        self.provider(provider)
    }

    pub fn provider(&self, provider: &str) -> Result<(), Refused> {
        let hits = |list: &[String]| list.iter().any(|entry| like(entry, provider));
        self.check(format!("the provider {provider}"), |policy| {
            policy.allowed_providers.as_ref().is_none_or(|list| hits(list)) && !hits(&policy.denied_providers)
        })
    }

    pub fn mode(&self, mode: PermissionMode) -> Result<(), Refused> {
        self.check("this permission mode".into(), |policy| !policy.denied_modes.contains(&mode))
    }

    pub fn mcp_server(&self, server: &McpServer) -> Result<(), Refused> {
        let hits = |list: &[McpMatch]| list.iter().any(|entry| entry.matches(server));
        self.check(format!("the MCP server {}", server.name), |policy| {
            policy.allowed_mcp_servers.as_ref().is_none_or(|list| hits(list))
                && !hits(&policy.denied_mcp_servers)
        })
    }

    pub fn plugin(&self, id: &str) -> Result<(), Refused> {
        self.check(format!("the plugin {id}"), |policy| {
            !policy.denied_plugins.iter().any(|entry| like(entry, id))
        })
    }

    /// `source` is the address or folder a plugin or marketplace comes from.
    pub fn plugin_source(&self, source: &str) -> Result<(), Refused> {
        let hits = |list: &[String]| list.iter().any(|entry| like_address(entry, source));
        self.check(format!("installing from {source}"), |policy| {
            policy.allowed_plugin_sources.as_ref().is_none_or(|list| hits(list))
                && !hits(&policy.denied_plugin_sources)
        })
    }

    pub fn version(&self, version: &str) -> Result<(), Refused> {
        self.check(format!("version {version}"), |policy| {
            let above = policy
                .versions
                .minimum
                .as_ref()
                .is_none_or(|least| version_key(version) >= version_key(least));
            let below =
                policy.versions.maximum.as_ref().is_none_or(|most| version_key(version) <= version_key(most));
            above && below
        })
    }

    pub fn workspace(&self, id: &str) -> Result<(), Refused> {
        self.check(format!("the workspace {id}"), |policy| {
            policy.allowed_workspaces.as_ref().is_none_or(|list| list.iter().any(|entry| entry == id))
        })
    }

    /// Whether people and projects may add this kind of thing themselves.
    pub fn may_customize(&self, kind: Customization) -> bool {
        !self.any(|policy| policy.plugins_only.contains(&kind))
    }

    pub fn zero_data_retention_only(&self) -> bool {
        self.any(|policy| policy.zero_data_retention_only)
    }

    pub fn sandbox_required(&self) -> bool {
        self.any(|policy| policy.sandbox_required)
    }

    pub fn company_rules_only(&self) -> bool {
        self.any(|policy| policy.company_rules_only)
    }

    pub fn company_hooks_only(&self) -> bool {
        self.any(|policy| policy.company_hooks_only)
    }

    pub fn no_command_line_extensions(&self) -> bool {
        self.any(|policy| policy.no_command_line_extensions)
    }

    pub fn no_updates(&self) -> bool {
        self.any(|policy| policy.versions.no_updates)
    }

    fn any(&self, test: impl Fn(&Policy) -> bool) -> bool {
        self.sources.iter().any(|source| test(&source.policy))
    }

    fn check(&self, what: String, fine: impl Fn(&Policy) -> bool) -> Result<(), Refused> {
        match self.sources.iter().find(|source| !fine(&source.policy)) {
            Some(source) => Err(Refused { what, source_name: format!("your company, {}", source.name) }),
            None => Ok(()),
        }
    }
}

impl McpMatch {
    /// An empty entry matches nothing, so that a half-written one can't allow everything.
    fn matches(&self, server: &McpServer) -> bool {
        let Self { name, command, url } = self;
        if name.is_none() && command.is_none() && url.is_none() {
            return false;
        }
        let line = || server.entry.command.iter().chain(&server.entry.args).cloned().collect::<Vec<_>>();
        name.as_ref().is_none_or(|name| *name == server.name)
            && command
                .as_ref()
                .is_none_or(|command| server.transport() == Transport::Stdio && *command == line())
            && url
                .as_ref()
                .is_none_or(|url| server.entry.url.as_ref().is_some_and(|there| like_address(url, there)))
    }
}

/// Whether `text` fits `pattern`, where `*` stands for any text. Letters match in any case.
pub(crate) fn like(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.to_lowercase(), text.to_lowercase());
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else { return false };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else { return rest.is_empty() };
    for part in parts {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Like [`like`], but a `*` in the host never reaches into the path, so `https://*.acme.com/*`
/// does not match `https://evil.example/a.acme.com/`.
fn like_address(pattern: &str, address: &str) -> bool {
    let split = |text: &str| {
        let host = text.find("://").map(|at| at + 3)?;
        let end = text[host..].find(['/', '?', '#']).map_or(text.len(), |at| host + at);
        Some((text[..end].to_owned(), text[end..].to_owned()))
    };
    match (split(pattern), split(address)) {
        (Some((pattern_host, pattern_path)), Some((host, path))) => {
            !host.contains('@') && like(&pattern_host, &host) && like(&pattern_path, &path)
        }
        _ => like(pattern, address),
    }
}

/// Numbers compare as numbers, and `1.2.0-beta` comes before `1.2.0`.
pub(crate) fn version_key(version: &str) -> (Vec<u64>, bool, String) {
    let version = version.trim().trim_start_matches('v');
    let version = version.split('+').next().unwrap_or_default();
    let (numbers, pre) = version.split_once('-').unwrap_or((version, ""));
    let mut numbers: Vec<u64> = numbers.split('.').map(|part| part.parse().unwrap_or(0)).collect();
    numbers.resize(numbers.len().max(3), 0);
    (numbers, pre.is_empty(), pre.to_owned())
}

/// A policy the caller brings: from the account service, or from a program that starts us.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtraPolicy {
    pub name: String,
    /// The same form as `managed.json`.
    pub content: Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policies(list: &[Value]) -> Policies {
        let source = |value: &Value| PolicySource {
            name: "managed.json".into(),
            policy: serde_json::from_value(value.clone()).unwrap(),
        };
        Policies { sources: list.iter().map(source).collect() }
    }

    #[test]
    fn patterns_match_whole_names() {
        assert!(like("deepseek/*", "deepseek/v4.1-flash"));
        assert!(like("*glm*air", "z/glm-5-air"));
        assert!(like("Kimi-K3", "kimi-k3"));
        assert!(!like("kimi", "kimi-k3"));
        assert!(!like("a*a", "a"));
        assert!(like("*", ""));
    }

    #[test]
    fn a_star_in_a_host_stays_in_the_host() {
        assert!(like_address("https://*.acme.com/*", "https://mcp.acme.com/v1"));
        assert!(!like_address("https://*.acme.com/*", "https://evil.example/a.acme.com/"));
        assert!(!like_address("https://*.acme.com/*", "https://x@evil.example?.acme.com/"));
        assert!(like_address("acme/*", "acme/tools"));
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(version_key("0.10.0") > version_key("0.9.9"));
        assert!(version_key("1.0.0-beta.1") < version_key("1.0"));
        assert!(version_key("v1.2") == version_key("1.2.0"));
    }

    /// AGENT-450: a second source can add a limit and never lift one.
    #[test]
    fn a_second_source_only_adds_limits() {
        let one = serde_json::json!({ "allowedModels": ["deepseek/*"], "sandboxRequired": true });
        let two = serde_json::json!({ "allowedModels": ["*"], "deniedModels": ["*old*"] });
        let policies = policies(&[one, two]);
        assert!(policies.model("deepseek", "v4").is_ok());
        assert!(policies.model("deepseek", "v2-old").is_err());
        let refused = policies.model("kimi", "k3").unwrap_err();
        assert_eq!(refused.to_string(), "the model k3 is refused by your company, managed.json");
        assert!(policies.sandbox_required());
    }

    #[test]
    fn an_empty_allow_list_allows_nothing() {
        assert!(policies(&[serde_json::json!({ "allowedModels": [] })]).model("a", "b").is_err());
    }
}
