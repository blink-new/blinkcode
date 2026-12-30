//! What a session has at hand, for the first event of a run.

use blinkcode_config::{Config, Extensions, Severity};
use blinkcode_engine::{AgentDefinition, Agents};
use serde_json::{Value, json};

use super::servers::SessionServers;

/// Skills, agents, plugins and servers by their names, and what could not be loaded.
pub fn add_what_it_has(
    start: &mut Value,
    config: &Config,
    found: &Extensions,
    agents: &Agents,
    servers: Option<&SessionServers>,
) {
    let skills = found.skills().iter().filter(|skill| skill.entry.state.is_on());
    start["skills"] = skills.map(|skill| skill.entry.name.as_str()).collect();
    let mut names: Vec<String> = agents.definitions.iter().map(|agent| agent.name.clone()).collect();
    for built_in in AgentDefinition::built_in() {
        if !names.contains(&built_in.name) {
            names.push(built_in.name);
        }
    }
    start["agents"] = json!(names);
    start["plugins"] = found.plugins().iter().map(|plugin| plugin.id.as_str()).collect();
    let servers = servers.map(SessionServers::list).unwrap_or_default().into_iter();
    start["mcp_servers"] = servers.map(|(name, state)| json!({"name": name, "status": state})).collect();
    let problems = config.problems().iter().chain(found.problems());
    start["problems"] = problems
        .filter(|problem| problem.severity != Severity::Hint)
        .map(|problem| json!({"origin": problem.origin.to_string(), "message": problem.message}))
        .collect();
}
