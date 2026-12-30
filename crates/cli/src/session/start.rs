//! What a session has at hand, for the first event of a run.

use blinkcode_config::{Config, Extensions, Severity};
use blinkcode_engine::{AgentDefinition, Agents};
use serde_json::{Value, json};

use super::{Draft, Ground, parts::fits};

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let (provider, options) = (&ground.provider, &draft.options);
    let tools = draft.parts.tools.iter().chain(&draft.parts.later_tools);
    let tools = tools.map(|tool| tool.spec().name.clone());
    let tools = tools.filter(|tool| fits(&provider.client, &provider.model, tool));
    let facts = json!({
        "type": "init",
        "session_id": options.session_id,
        "cwd": options.cwd,
        "model": options.model,
        "provider": provider.name,
        "key_source": provider.key_source,
        "effort": provider.client.effort(&provider.model, options.effort).level(),
        "permission_mode": options.permission_mode,
        "tools": tools.collect::<Vec<_>>(),
        "version": options.version,
        "budget_usd": options.limits.usd,
        "price": provider.client.model(&provider.model).prices.as_ref().map(|prices| json!({
            "input": prices.base.input, "cached_input": prices.base.cache_read, "output": prices.base.output,
        })),
    });
    let Value::Object(facts) = facts else { return };
    for (name, value) in facts {
        draft.start[name] = value;
    }
    if draft.start["mcp_servers"].is_null() {
        draft.start["mcp_servers"] = json!([]);
    }
    add_what_it_has(&mut draft.start, &ground.config, &ground.found, &draft.options.agents);
}

/// Skills, agents and plugins by their names, and what could not be loaded.
fn add_what_it_has(start: &mut Value, config: &Config, found: &Extensions, agents: &Agents) {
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
    let problems = config.problems().iter().chain(found.problems());
    start["problems"] = problems
        .filter(|problem| problem.severity != Severity::Hint)
        .map(|problem| json!({"origin": problem.origin.to_string(), "message": problem.message}))
        .collect();
}
