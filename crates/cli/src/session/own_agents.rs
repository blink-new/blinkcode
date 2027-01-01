//! The agents of a running session: a file that is made, changed or deleted counts from the next step on.

use std::sync::{Arc, Mutex, PoisonError};

use blinkcode_config::{Agent, AgentStamps, Config, Extensions};
use blinkcode_engine::AgentDefinition;

use super::{Live, extensions::definitions};

/// What was seen last.
pub struct OwnAgents {
    /// Those of `--agents`, which go before files.
    given: Vec<AgentDefinition>,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    /// The settings and the files it was made from. `None` before the first look.
    from: Option<(Arc<Config>, AgentStamps)>,
    files: Vec<Agent>,
    /// What the engine has.
    told: Vec<AgentDefinition>,
}

impl OwnAgents {
    /// `told` is what the session begins with.
    pub fn new(given: Vec<AgentDefinition>, found: &Extensions, told: Vec<AgentDefinition>) -> Self {
        let files = found.agents().iter().filter(|agent| agent.entry.plugin.is_none()).cloned().collect();
        Self { given, seen: Mutex::new(Seen { from: None, files, told }) }
    }

    /// The whole list, when something about it is new. Without a change it only asks for the dates of files.
    /// A session keeps its plugins, so theirs are those of `at_start`.
    pub fn news(&self, live: &Live, at_start: &Extensions) -> Option<Vec<AgentDefinition>> {
        let config = live.now();
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let stamps = config.agent_stamps();
        if seen.from.as_ref().is_some_and(|(old, files)| Arc::ptr_eq(old, &config) && *files == stamps) {
            return None;
        }
        let found = config.find_extensions(&[]);
        let of_file = |agent: &Agent| agent.entry.origin.file.clone();
        let mut files: Vec<Agent> =
            found.agents().iter().filter(|agent| agent.entry.plugin.is_none()).cloned().collect();
        // One that somebody is in the middle of writing goes on as it was.
        let is_broken = |agent: &&Agent| {
            found.broken_agents().iter().any(|problem| problem.origin.file == agent.entry.origin.file)
        };
        let kept: Vec<Agent> = seen.files.iter().filter(is_broken).cloned().collect();
        live.keeps_agents(kept.iter().map(of_file).collect());
        for agent in kept {
            files.retain(|other| other.entry.name != agent.entry.name);
            files.push(agent);
        }
        files.sort_by(|a, b| a.entry.name.cmp(&b.entry.name));
        let of_plugins = at_start.agents().iter().filter(|agent| agent.entry.plugin.is_some());
        let now = definitions(&config, self.given.clone(), files.iter().chain(of_plugins));
        (seen.from, seen.files) = (Some((config, stamps)), files);
        // The same in another order is nothing new.
        let is_same = now.len() == seen.told.len() && now.iter().all(|agent| seen.told.contains(agent));
        if is_same {
            return None;
        }
        seen.told.clone_from(&now);
        Some(now)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use blinkcode_config::{Options, Paths};

    use super::*;

    #[test]
    fn a_file_counts_as_soon_as_it_can_be_read() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        for name in ["config/agents", "data", "home", "project/.git"] {
            fs::create_dir_all(at(name)).unwrap();
        }
        let paths = Paths {
            config: at("config"),
            data: at("data"),
            company: vec![at("company")],
            home: Some(at("home")),
            managed: Vec::new(),
        };
        let config = Config::load(Options::new(paths, at("project"))).unwrap();
        let found = config.find_extensions(&[]);
        let live = Live::new(config, true);
        let given = AgentDefinition { name: "given".into(), ..AgentDefinition::default() };
        let agents = OwnAgents::new(vec![given.clone()], &found, vec![given]);
        let news = || {
            let news = agents.news(&live, &found)?;
            Some(news.iter().map(|agent| format!("{} {}", agent.name, agent.prompt)).collect::<Vec<_>>())
        };
        assert_eq!((news(), news()), (None, None), "nothing is new");

        let file = at("config/agents/critic.md");
        let text = |prompt: &str| format!("---\ndescription: x\n---\n{prompt}");
        fs::write(&file, text("Look.")).unwrap();
        assert_eq!((news(), news()), (Some(vec!["given ".into(), "critic Look.".into()]), None));
        // Half of it, as an editor or another program can leave it for a moment.
        fs::write(&file, "---\ndescr").unwrap();
        assert_eq!(news(), None);
        assert_eq!(live.kept_agents(), std::slice::from_ref(&file));
        fs::write(&file, text("Look twice.")).unwrap();
        assert_eq!(news(), Some(vec!["given ".into(), "critic Look twice.".into()]));
        assert!(live.kept_agents().is_empty());
        // One that came with the start goes before a file.
        fs::write(at("config/agents/given.md"), text("Other.")).unwrap();
        assert_eq!(news(), None);
        fs::remove_file(&file).unwrap();
        assert_eq!(news(), Some(vec!["given ".into()]));
    }
}
