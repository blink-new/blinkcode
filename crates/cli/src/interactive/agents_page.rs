//! What `/agents` shows: the agents that can be started, as their files are at this moment.

use std::path::{Path, PathBuf};

use blinkcode_config::{
    Agent, AgentPlace, AgentWords, Config, Level, Problem, State, change_agent, delete_agent, read_agent,
};
use blinkcode_engine::AgentDefinition;
use blinkcode_tui::{
    self as tui, AgentCopy, AgentFile, AgentFolder, AgentFolders, AgentOf, AgentOrder, AgentRow, AgentsNow,
    mode_name,
};

use crate::{out, session::own_model};

/// `given` came with `--agents` and go before all files. With `is_bare` no file counts. `kept` are files that can't be
/// read any more, and the session goes on with what they said before.
pub fn now(config: &Config, given: &[AgentDefinition], is_bare: bool, kept: &[PathBuf]) -> AgentsNow {
    let found = (!is_bare).then(|| config.find_extensions(&[]));
    let files: Vec<&Agent> = found.iter().flat_map(|found| found.agents()).collect();
    let mut rows: Vec<AgentRow> = given.iter().map(|agent| of_program(agent, AgentOf::Start)).collect();
    for agent in files {
        match rows.iter_mut().find(|row| row.name == agent.entry.name) {
            Some(first) => first.hides.push(shown(&agent.entry.origin.file)),
            None => rows.push(row(agent)),
        }
    }
    let broken = found.iter().flat_map(|found| found.broken_agents());
    rows.extend(broken.filter_map(|problem| of_broken(problem, kept)));
    // One that is off or waits for a yes leaves ours in its place.
    let counts: Vec<String> =
        rows.iter().filter(|row| row.problem.is_none()).map(|row| row.name.clone()).collect();
    let ours = AgentDefinition::built_in();
    let ours = ours.iter().filter(|agent| !counts.contains(&agent.name));
    rows.extend(
        ours.map(|agent| AgentRow { copy: copy_of_ours(agent), ..of_program(agent, AgentOf::BuiltIn) }),
    );
    AgentsNow { rows, folders: folders(config) }
}

pub fn change(
    config: &Config,
    given: &[AgentDefinition],
    is_bare: bool,
    order: &AgentOrder,
) -> Result<(), String> {
    let gone = || "This agent can't be changed here".to_owned();
    let place = |is_for_project| if is_for_project { AgentPlace::Project } else { AgentPlace::Mine };
    match order {
        AgentOrder::Add { .. } if is_bare => Err("Files of agents don't count with --bare".into()),
        AgentOrder::Add { words, .. }
            if given.iter().any(|agent| agent.name.eq_ignore_ascii_case(&words.name)) =>
        {
            Err(format!("The agent {} came with --agents and would go before this one", words.name))
        }
        AgentOrder::Add { words, file, is_for_project } => {
            config.add_agent(&theirs(words, words.name.clone()), place(*is_for_project), file)
        }
        AgentOrder::Change { row, words } => {
            let (file, text) = file_of(row).ok_or_else(gone)?;
            let before = AgentWords::of(text).ok_or_else(gone)?;
            let after = theirs(words, before.name.clone());
            let level = if file.is_for_project { Level::Project } else { Level::User };
            change_agent(&file.path, level, text, (&before, &after)).map(drop)
        }
        AgentOrder::Delete(row) => {
            let (file, text) = file_of(row).ok_or_else(gone)?;
            delete_agent(&file.path, text)
        }
        AgentOrder::PutBack(row) => {
            let (file, text) = file_of(row).ok_or_else(gone)?;
            config.put_agent(place(file.is_for_project), &file.path, text)
        }
    }
}

fn file_of(row: &AgentRow) -> Option<(&AgentFile, &str)> {
    let file = row.at.as_ref()?;
    Some((file, file.text.as_deref()?))
}

fn theirs(words: &tui::AgentWords, name: String) -> AgentWords {
    AgentWords {
        name,
        description: words.about.clone(),
        tools: words.tools.clone(),
        model: words.model.clone(),
        prompt: words.prompt.clone(),
    }
}

/// Where a new one would go, with the model of the session and with one that only we know.
fn folders(config: &Config) -> AgentFolders {
    let folder = |place, model: Option<&str>| {
        let words = AgentWords { name: "x".into(), model: model.map(str::to_owned), ..AgentWords::default() };
        let path = config.agent_file(&words, place).ok()?.parent()?.to_owned();
        Some(AgentFolder { shown: shown(&path), path })
    };
    let both = |place| Some([folder(place, None)?, folder(place, Some("x"))?]);
    AgentFolders { mine: both(AgentPlace::Mine).unwrap_or_default(), project: both(AgentPlace::Project) }
}

/// The file of an agent that the person can change.
fn at(file: &Path, name: &str, level: Level) -> AgentFile {
    let text = read_agent(file).ok();
    let words = text.as_deref().and_then(AgentWords::of).map(|words| tui::AgentWords {
        name: name.to_owned(),
        about: words.description,
        tools: words.tools,
        model: words.model,
        prompt: words.prompt,
    });
    AgentFile { path: file.to_owned(), text, words, is_for_project: level.is_project() }
}

/// Only what somebody here can mend. Of a plugin they heard when they installed it.
fn of_broken(problem: &Problem, kept: &[PathBuf]) -> Option<AgentRow> {
    let (file, level) = (&problem.origin.file, problem.origin.level);
    let whose = match level {
        level if level.is_project() => AgentOf::Project,
        Level::User => AgentOf::Mine,
        _ => return None,
    };
    let name = file.file_stem()?.to_string_lossy().into_owned();
    let line =
        if problem.origin.line > 0 { format!("Line {}: ", problem.origin.line) } else { String::new() };
    let goes_on = if kept.contains(file) { " This session goes on with what it said before." } else { "" };
    Some(AgentRow {
        problem: Some(format!("{line}{}{goes_on}", problem.message)),
        at: Some(AgentFile { words: None, ..at(file, &name, level) }),
        file: Some(shown(file)),
        name,
        whose,
        ..AgentRow::default()
    })
}

/// A copy of one of a plugin, without what would run or open something.
fn copy_of_plugin(agent: &Agent) -> AgentCopy {
    let left_out = [
        ("hooks", !agent.hooks.is_empty()),
        ("MCP servers", !agent.mcp_servers.is_empty()),
        ("mode of its own", agent.permission_mode.is_some()),
    ];
    let name = agent.entry.name.rsplit(':').next().unwrap_or_default().to_owned();
    AgentCopy {
        words: tui::AgentWords {
            name,
            about: agent.entry.description.clone(),
            tools: agent.tools.clone(),
            model: agent.model.clone().and_then(own_model),
            prompt: agent.prompt.clone(),
        },
        left_out: left_out
            .into_iter()
            .filter(|(_, is_there)| *is_there)
            .map(|(what, _)| what.into())
            .collect(),
    }
}

/// Ours look and change nothing because of their mode. A file made here has none, so its copy gets no commands.
fn copy_of_ours(agent: &AgentDefinition) -> Option<AgentCopy> {
    let only_looks = agent.permission_mode.is_some();
    let may_stay = |tool: &&String| !only_looks || !tool.starts_with("Bash");
    let tools = agent.tools.as_ref().map(|tools| tools.iter().filter(may_stay).cloned().collect());
    (!agent.continues).then(|| AgentCopy {
        words: tui::AgentWords {
            name: agent.name.clone(),
            about: agent.description.clone(),
            tools,
            model: agent.model.clone(),
            prompt: agent.prompt.clone(),
        },
        left_out: if only_looks {
            vec!["commands, so that it can't change anything".into()]
        } else {
            Vec::new()
        },
    })
}

fn shown(file: &Path) -> String {
    out::short(&file.display().to_string())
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
        file: Some(shown(&entry.origin.file)),
        tools: agent.tools.clone(),
        without_tools: agent.disallowed_tools.clone(),
        model: agent.model.clone().and_then(own_model),
        more,
        hides: entry.hides.iter().map(|origin| shown(&origin.file)).collect(),
        problem,
        prompt: agent.prompt.clone(),
        at: matches!(whose, AgentOf::Mine | AgentOf::Project)
            .then(|| at(&entry.origin.file, &entry.name, entry.origin.level)),
        copy: matches!(whose, AgentOf::Plugin(_)).then(|| copy_of_plugin(agent)),
        whose,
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
        let all = now(&config, &given, false, &[]).rows;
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

        // One that somebody is in the middle of writing says why, and that the session has the one from before.
        let half = at("config/agents/half.md");
        write(&half, "---\ndescr");
        let all = now(&config, &given, false, std::slice::from_ref(&half)).rows;
        let half = all.iter().find(|row| row.name == "half").unwrap();
        assert!(half.problem.as_ref().unwrap().contains("goes on with what it said before"), "{half:?}");
        assert!(half.at.as_ref().is_some_and(|file| file.text.is_some() && file.words.is_none()), "{half:?}");

        let bare = now(&config, &given, true, &[]).rows;
        assert!(bare.iter().all(|row| matches!(row.whose, AgentOf::Start | AgentOf::BuiltIn)), "{bare:?}");
    }
}
