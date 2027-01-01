//! What a person reads about plugins, and the same as JSON.

use blinkcode_config::{
    Config, Extensions, Fetched, Kind, MarketplaceInfo, Plugin, Problem, Severity, State,
};
use serde_json::{Value, json};

use crate::out;

/// Everything of it that would run, before anything is installed.
pub fn before_install(fetched: &Fetched, before: Option<&str>, as_json: bool) {
    if as_json {
        let with: Vec<Value> = fetched.with.iter().map(offered).collect();
        let mut whole = offered(fetched);
        whole["type"] = json!("plugin");
        whole["with"] = Value::Array(with);
        whole["replaces"] = json!(before);
        whole["company_says"] = json!(fetched.message);
        out::line(&whole.to_string());
        return;
    }
    fetched.message.iter().for_each(|text| out::literal_note(text));
    for (index, one) in std::iter::once(fetched).chain(&fetched.with).enumerate() {
        let commit = one.commit.as_ref().map(|commit| format!(", commit {}", short(commit)));
        let replaces = before.filter(|_| index == 0).map(|old| format!(" in place of {old}"));
        let needed = if index == 0 { "" } else { "It needs: " };
        let words =
            [replaces.unwrap_or_default(), format!(" from {}", one.source), commit.unwrap_or_default()];
        out::literal_note(&format!("{needed}{} {}{}", one.id, one.version, words.concat()));
        if !one.description.is_empty() {
            out::literal_note(&format!("  {}", one.description));
        }
        if one.runs.is_empty() {
            out::literal_note("  It runs nothing by itself.");
        } else {
            out::literal_note("  When enabled, this plugin runs the following with all your permissions:");
            one.runs.iter().for_each(|line| out::literal_note(&format!("  - {line}")));
        }
    }
}

fn offered(one: &Fetched) -> Value {
    json!({
        "id": one.id, "version": one.version, "description": one.description, "source": one.source,
        "commit": one.commit, "sha256": one.sha256, "runs": one.runs, "needs": one.needs,
    })
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

pub fn list(plugins: &[Plugin], as_json: bool) {
    for plugin in plugins {
        if as_json {
            let mut whole = installed(plugin);
            whole["type"] = json!("plugin");
            out::line(&whole.to_string());
            continue;
        }
        out::line(&format!("{} {}  {}", plugin.id, plugin.version, state(&plugin.state)));
        if !plugin.description.is_empty() {
            out::line(&format!("  {}", plugin.description));
        }
    }
}

fn installed(plugin: &Plugin) -> Value {
    json!({
        "id": plugin.id, "version": plugin.version, "description": plugin.description,
        "source": plugin.source, "commit": plugin.commit, "sha256": plugin.sha256,
        "on": plugin.state.is_on(), "state": state(&plugin.state), "set_in": plugin.origin.file,
    })
}

/// `on`, `off in /path/settings.json:3`
pub fn state(state: &State) -> String {
    match state {
        State::Off(origin) => format!("off in {origin}"),
        State::Refused(why) => format!("off: {why}"),
        State::Held => "off until you trust it. Open `blinkcode` here and run /trust.".into(),
        _ => "on".into(),
    }
}

pub fn one(config: &Config, found: &Extensions, plugin: &Plugin, as_json: bool) {
    let hooks = config.hooks(found);
    let hooks = hooks.iter().filter(|hook| hook.plugin.as_ref().is_some_and(|(id, _)| *id == plugin.id));
    let hooks: Vec<String> = hooks.map(|hook| format!("{}: {}", hook.event, hook.shown())).collect();
    let servers = config.mcp_servers(found).into_iter();
    let servers: Vec<String> = servers
        .filter(|server| server.plugin.as_ref() == Some(&plugin.id))
        .map(|server| {
            let line = server.entry.command.iter().chain(&server.entry.args).cloned().collect::<Vec<_>>();
            format!("{}: {}", server.name, server.entry.url.clone().unwrap_or_else(|| line.join(" ")))
        })
        .collect();
    let of_it = |problem: &&Problem| {
        problem.severity != Severity::Hint && problem.origin.file.starts_with(&plugin.folder)
    };
    let problems: Vec<String> = found
        .problems()
        .iter()
        .filter(of_it)
        .map(|problem| format!("{}: {}", problem.origin, problem.message))
        .collect();
    let tokens: u64 = plugin.parts.iter().map(|part| part.tokens).sum();
    if as_json {
        let mut whole = installed(plugin);
        let parts = plugin.parts.iter();
        let parts: Vec<Value> = parts
            .map(|part| json!({"kind": part.kind.key(), "name": part.name, "tokens": part.tokens}))
            .collect();
        whole["type"] = json!("plugin");
        whole["parts"] = Value::Array(parts);
        whole["hooks"] = json!(hooks);
        whole["servers"] = json!(servers);
        whole["problems"] = json!(problems);
        out::line(&whole.to_string());
        return;
    }
    list(std::slice::from_ref(plugin), false);
    out::line(&format!("  From {}", plugin.source));
    out::line(&format!("  Files in {}", plugin.folder.display()));
    let kinds = [
        (Kind::Skill, "Skills"),
        (Kind::Command, "Commands"),
        (Kind::Agent, "Agents"),
        (Kind::OutputStyle, "Output styles"),
    ];
    for (kind, title) in kinds {
        let names = plugin.parts.iter().filter(|part| part.kind == kind).map(|part| part.name.as_str());
        say(title, &names.collect::<Vec<_>>().join(", "));
    }
    hooks.iter().for_each(|line| say("Hook", line));
    servers.iter().for_each(|line| say("MCP server", line));
    problems.iter().for_each(|line| say("Problem", line));
    say("Costs", &format!("about {tokens} tokens in each request"));
}

fn say(title: &str, text: &str) {
    if !text.is_empty() {
        out::line(&format!("  {title}: {text}"));
    }
}

pub fn marketplaces(all: &[MarketplaceInfo], as_json: bool) {
    for one in all {
        if as_json {
            let plugins = one.plugins.iter().map(|offer| {
                json!({"name": offer.name, "description": offer.description, "version": offer.version,
                       "installed": offer.installed})
            });
            let whole = json!({
                "type": "marketplace", "name": one.name, "source": one.source, "commit": one.commit,
                "problem": one.problem, "plugins": plugins.collect::<Vec<_>>(),
            });
            out::line(&whole.to_string());
            continue;
        }
        out::line(&format!("{}  {}", one.name, one.source));
        if let Some(why) = &one.problem {
            out::line(&format!("  It can't be used: {why}"));
        }
        for offer in &one.plugins {
            let mark = if offer.installed { " (installed)" } else { "" };
            out::line(&format!("  {}@{}{mark}  {}", offer.name, one.name, offer.description));
        }
    }
}

pub fn problems(all: &[Problem], as_json: bool) {
    for problem in all {
        if as_json {
            let origin = &problem.origin;
            let whole = json!({
                "type": "problem", "file": origin.file, "line": origin.line, "message": problem.message,
            });
            out::line(&whole.to_string());
        } else {
            out::line(&format!("{}: {}", problem.origin, problem.message));
        }
    }
}
