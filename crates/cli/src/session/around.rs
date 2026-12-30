//! Skills, the person's own commands, and the instructions of folders, in the form the engine
//! asks for.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
};

use blinkcode_config::{
    Config, Extensions, FillContext, FilledPart, InstructionChange, Instructions, Skill, State,
    render_instructions,
};
use blinkcode_engine::{SkillText, Surroundings};

use super::changes;

const REVIEW: &str = "review";

pub struct Around {
    config: Config,
    found: Extensions,
    session_id: String,
    cwd: PathBuf,
    /// What each agent was told. The main agent has no name.
    told: Mutex<HashMap<Option<String>, Instructions>>,
}

impl Around {
    /// `instructions` are those the session begins with.
    pub fn new(
        config: Config,
        found: Extensions,
        instructions: Instructions,
        session_id: String,
        cwd: PathBuf,
    ) -> Self {
        Self { config, found, session_id, cwd, told: Mutex::new([(None, instructions)].into()) }
    }

    fn told(&self) -> MutexGuard<'_, HashMap<Option<String>, Instructions>> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `/review` is a skill of our own, unless the person has one with this name.
    fn review(&self, asked: &str) -> Result<SkillText, String> {
        let find = changes::to_review(&self.cwd, asked, self.config.trust().trusted);
        // The engine asks on a thread that may wait.
        let text = tokio::runtime::Handle::current().block_on(find)?;
        Ok(SkillText { text, fork: Some(Some(REVIEW.into())) })
    }

    fn fill(&self, skill: &Skill, arguments: &str) -> Result<SkillText, String> {
        let plugin = skill.entry.plugin.as_ref();
        let plugin = plugin.and_then(|id| self.found.plugins().iter().find(|plugin| plugin.id == *id));
        let context = FillContext { args: arguments, session_id: &self.session_id, effort: "" };
        let filled = self.config.fill(skill, plugin, context).map_err(|error| error.to_string())?;
        let name = skill.entry.name.replace('"', "'");
        let mut text = format!("<skill name=\"{name}\" folder=\"{}\">\n", skill.folder.display());
        for part in &filled.parts {
            match part {
                FilledPart::Text(part) => text.push_str(part),
                FilledPart::Shell { command, .. } => {
                    text.push_str(&format!(
                        "[This version can't run commands yet, so this one was not run: {command}]"
                    ));
                }
            }
        }
        text.push_str("\n</skill>");
        if !filled.files.is_empty() {
            text.push_str(&format!("\nIt names these files. Read them first: {}", filled.files.join(", ")));
        }
        Ok(SkillText { text, fork: skill.fork.then(|| skill.agent.clone()) })
    }
}

impl Surroundings for Around {
    fn skill(&self, name: &str, arguments: &str, by_person: bool) -> Option<Result<SkillText, String>> {
        let Some(skill) = self.found.skill(name) else {
            return (by_person && name == REVIEW).then(|| self.review(arguments));
        };
        let name = &skill.entry.name;
        if by_person && !skill.for_person {
            return Some(Err(format!("{name} is only for the model to use.")));
        }
        if !by_person && (!skill.for_model || skill.entry.state == State::PersonOnly) {
            return Some(Err(format!("Only the person can start {name}.")));
        }
        Some(self.fill(skill, arguments))
    }

    fn touched(&self, agent_id: Option<&str>, paths: &[PathBuf]) -> Option<String> {
        let mut told = self.told();
        let own = told
            .entry(agent_id.map(str::to_owned))
            .or_insert_with(|| Instructions::load(&self.config, &|_| false));
        let new = own.touch(paths, &|_| false);
        Some(render_instructions(&new)).filter(|text| !text.is_empty())
    }

    fn changed(&self, agent_id: Option<&str>) -> Option<String> {
        let mut told = self.told();
        let own = told.get_mut(&agent_id.map(str::to_owned))?;
        let (mut files, mut gone) = (Vec::new(), String::new());
        for change in own.refresh(&self.config, &|_| false) {
            match change {
                InstructionChange::Changed(file) => files.push(file),
                InstructionChange::Gone(path) => {
                    gone.push_str(&format!("The instructions in {} no longer count.\n", path.display()));
                }
            }
        }
        let new = render_instructions(&files);
        let new = if new.is_empty() { new } else { format!("Instruction files changed.\n{new}") };
        Some(new + &gone).filter(|text| !text.is_empty())
    }

    fn forgotten(&self, agent_id: Option<&str>) {
        if let Some(own) = self.told().get_mut(&agent_id.map(str::to_owned)) {
            own.forget_touched(&self.config, &|_| false);
        }
    }
}
