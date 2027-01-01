//! What `/agents` shows: the agents that can be started, as their files are at this moment.

use blinkcode_config::{Agent, Config, Level, State};
use blinkcode_engine::AgentDefinition;
use blinkcode_tui::{AgentOf, AgentRow, mode_name};

use crate::{out, session::own_model};

/// `given` came with `--agents` and go before all files. With `is_bare` no file counts.
pub fn rows(config: &Config, given: &[AgentDefinition], is_bare: bool) -> Vec<AgentRow> {
    let found = (!is_bare).then(|| config.find_extensions(&[]));
    let files: Vec<&Agent> = found.iter().flat_map(|found| found.agents()).collect();
    let mut rows: Vec<AgentRow> = given.iter().map(|agent| of_program(agent, AgentOf::Start)).collect();
    for agent in files {
        match rows.iter_mut().find(|row| row.name == agent.entry.name) {
            Some(first) => first.hides.push(shown(agent)),
            None => rows.push(row(agent)),
        }
    }
    // One that is off or waits for a yes leaves ours in its place.
    let counts: Vec<String> =
        rows.iter().filter(|row| row.problem.is_none()).map(|row| row.name.clone()).collect();
    let ours = AgentDefinition::built_in();
    let ours = ours.iter().filter(|agent| !counts.contains(&agent.name));
    rows.extend(ours.map(|agent| of_program(agent, AgentOf::BuiltIn)));
    rows
}

fn shown(agent: &Agent) -> String {
    out::short(&agent.entry.origin.file.display().to_string())
}

fn row(agent: &Agent) -> AgentRow {
    let entry = &agent.entry;
    let whose = match (&entry.plugin, entry.origin.level) {
        (Some(plugin), _) => AgentOf::Plugin(plugin.clone()),
        (None, Level::Company) => AgentOf::Company,
        (None, level) if level.is_project() => AgentOf::Project,
        _ => AgentOf::Mine,
    };
    let problem = match &entry.state {
        State::On | State::NameOnly | State::PersonOnly => None,
        State::Off(origin) => Some(out::short(&format!("off in {}", origin.file.display()))),
        State::Refused(why) => Some(why.clone()),
        State::Held => Some("off until trusted \u{b7} /trust".to_owned()),
    };
    let mut more = Vec::new();
    let mut say = |name: &str, words: String| more.push((name.to_owned(), words));
    if let Some(effort) = agent.effort {
        say("Thinking", word(&effort));
    }
    if let Some(mode) = agent.permission_mode {
        say("Mode", format!("{}, and never more than whoever starts it has", mode_name(mode)));
    }
    if let Some(turns) = agent.max_turns {
        say("Steps", format!("at most {turns}"));
    }
    if agent.worktree {
        say("Works in", "a Git worktree of its own".into());
    }
    if agent.omit_instructions {
        say("Not told", "the instruction files".into());
    }
    // Claude Code has these, and nobody should count on them here.
    let unused = [
        ("hooks", !agent.hooks.is_empty()),
        ("MCP servers", !agent.mcp_servers.is_empty()),
        ("skills", !agent.skills.is_empty()),
        ("memory", agent.memory.is_some()),
    ];
    let unused: Vec<&str> =
        unused.into_iter().filter_map(|(name, is_there)| is_there.then_some(name)).collect();
    if !unused.is_empty() {
        say("Not used", format!("{}. This version doesn't give them to an agent", unused.join(", ")));
    }
    AgentRow {
        name: entry.name.clone(),
        about: entry.description.clone(),
        whose,
        file: Some(shown(agent)),
        tools: agent.tools.clone(),
        without_tools: agent.disallowed_tools.clone(),
        model: agent.model.clone().and_then(own_model),
        more,
        hides: entry.hides.iter().map(|origin| out::short(&origin.file.display().to_string())).collect(),
        problem,
        prompt: agent.prompt.clone(),
    }
}

fn of_program(agent: &AgentDefinition, whose: AgentOf) -> AgentRow {
    AgentRow {
        name: agent.name.clone(),
        about: agent.description.clone(),
        whose,
        tools: agent.tools.clone(),
        without_tools: agent.without_tools.clone(),
        model: agent.model.clone(),
        prompt: agent.prompt.clone(),
        ..AgentRow::default()
    }
}

/// As it stands in the file.
fn word(value: &impl serde::Serialize) -> String {
    serde_json::to_value(value).ok().and_then(|value| value.as_str().map(str::to_owned)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use blinkcode_config::{Options, Paths};

    use super::*;

    fn write(file: &Path, words: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, words).unwrap();
    }

    fn agent(file: &Path, more: &str) {
        let name = file.file_stem().unwrap().to_str().unwrap();
        write(file, &format!("---\nname: {name}\ndescription: About {name}.\n{more}---\nDo it."));
    }

    fn load(folder: &Path) -> Config {
        let at = |name: &str| folder.join(name);
        for name in ["config", "data", "home", "project/.git"] {
            fs::create_dir_all(at(name)).unwrap();
        }
        let paths = Paths {
            config: at("config"),
            data: at("data"),
            company: vec![at("company")],
            home: Some(at("home")),
            managed: Vec::new(),
        };
        Config::load(Options::new(paths, at("project"))).unwrap()
    }

    /// Everything an agent can come from is there by its owner, with what its file says.
    #[test]
    fn the_page_says_whose_each_agent_is() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        let more = "tools: Read, Grep\nmodel: sonnet\nmaxTurns: 5\neffort: high\nskills: [a]\nmemory: user\n";
        agent(&at("home/.claude/agents/critic.md"), "");
        agent(&at("config/agents/critic.md"), more);
        agent(&at("project/.claude/agents/explore.md"), "");
        agent(&at("company/agents/auditor.md"), "");
        write(&at("tidy/.claude-plugin/plugin.json"), r#"{"name": "tidy", "version": "1.0.0"}"#);
        agent(&at("tidy/agents/linter.md"), "");
        let config = load(folder.path());
        let plugins = config.plugins();
        let fetched = plugins.fetch(at("tidy").to_str().unwrap()).unwrap();
        let config = plugins.install(fetched, Level::User).unwrap();

        let given = [AgentDefinition { name: "auditor".into(), ..AgentDefinition::default() }];
        let all = rows(&config, &given, false);
        let one = |name: &str| all.iter().filter(|row| row.name.ends_with(name)).collect::<Vec<_>>();
        let critic = one("critic");
        assert_eq!((critic.len(), &critic[0].whose), (1, &AgentOf::Mine), "{all:?}");
        assert!(critic[0].file.as_ref().unwrap().contains("config") && critic[0].hides.len() == 1, "{all:?}");
        assert_eq!(critic[0].tools, Some(vec!["Read".to_owned(), "Grep".to_owned()]));
        // `sonnet` means the model of the session here, so no model of its own is named.
        assert_eq!(critic[0].model, None);
        let more: Vec<String> = critic[0].more.iter().map(|(name, says)| format!("{name} {says}")).collect();
        assert_eq!(more[..2], ["Thinking high", "Steps at most 5"]);
        assert!(more[2].starts_with("Not used skills, memory."), "{more:?}");
        assert!(matches!(&one("linter")[0].whose, AgentOf::Plugin(name) if name.contains("tidy")), "{all:?}");
        // What came at the start goes before every file.
        assert_eq!(
            (&one("auditor")[0].whose, one("auditor")[0].hides.len()),
            (&AgentOf::Start, 1),
            "{all:?}"
        );
        // The one of the project waits for a yes, so ours counts and is there, too.
        let explore = one("explore");
        assert_eq!([&explore[0].whose, &explore[1].whose], [&AgentOf::Project, &AgentOf::BuiltIn]);
        assert!(explore[0].problem.as_ref().unwrap().contains("/trust") && explore[1].problem.is_none());

        let bare = rows(&config, &given, true);
        assert!(bare.iter().all(|row| matches!(row.whose, AgentOf::Start | AgentOf::BuiltIn)), "{bare:?}");
    }
}
