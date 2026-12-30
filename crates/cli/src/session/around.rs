//! Skills, the person's own commands, and the instructions of folders, in the form the engine
//! asks for.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_config::{
    Extensions, FillContext, FilledPart, InstructionChange, Instructions, Skill, State, render_instructions,
};
use blinkcode_engine::{SkillText, Surroundings};

use super::{Live, init, voice::Voice};

pub struct Around {
    live: Arc<Live>,
    found: Extensions,
    session_id: String,
    /// What each agent was told. The main agent has no name.
    told: Mutex<HashMap<Option<String>, Instructions>>,
    /// How the main agent was told to write at the start, and last.
    first_voice: Voice,
    voice: Mutex<Voice>,
}

impl Around {
    /// `instructions` are those the session begins with.
    pub fn new(
        live: Arc<Live>,
        found: Extensions,
        instructions: Instructions,
        session_id: String,
        voice: Voice,
    ) -> Self {
        Self {
            live,
            found,
            session_id,
            first_voice: voice.clone(),
            voice: Mutex::new(voice),
            told: Mutex::new([(None, instructions)].into()),
        }
    }

    fn told(&self) -> MutexGuard<'_, HashMap<Option<String>, Instructions>> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn fill(&self, skill: &Skill, arguments: &str) -> Result<SkillText, String> {
        let plugin = skill.entry.plugin.as_ref();
        let plugin = plugin.and_then(|id| self.found.plugins().iter().find(|plugin| plugin.id == *id));
        let context = FillContext { args: arguments, session_id: &self.session_id, effort: "" };
        let filled = self.live.now().fill(skill, plugin, context).map_err(|error| error.to_string())?;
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

    /// Another output style or language than this session was told.
    fn new_voice(&self) -> Option<String> {
        let config = self.live.now();
        let now = Voice::of(&config, &config.find_extensions(&[]));
        let mut told = self.voice.lock().unwrap_or_else(PoisonError::into_inner);
        let news = now.instead_of(&told);
        *told = now;
        news
    }

    fn changed_files(&self, agent_id: Option<&str>) -> Option<String> {
        let mut told = self.told();
        let own = told.get_mut(&agent_id.map(str::to_owned))?;
        let (mut files, mut gone) = (Vec::new(), String::new());
        for change in own.refresh(&self.live.now(), &|_| false) {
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
}

impl Surroundings for Around {
    fn skill(&self, name: &str, arguments: &str, by_person: bool) -> Option<Result<SkillText, String>> {
        let Some(skill) = self.found.skill(name) else {
            // The person's own skill with this name comes first.
            return (by_person && name == init::NAME).then(|| Ok(init::text(&self.live.now(), arguments)));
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
            .or_insert_with(|| Instructions::load(&self.live.now(), &|_| false));
        let new = own.touch(paths, &|_| false);
        Some(render_instructions(&new)).filter(|text| !text.is_empty())
    }

    fn changed(&self, agent_id: Option<&str>) -> Option<String> {
        let voice = agent_id.is_none().then(|| self.new_voice()).flatten();
        let files = self.changed_files(agent_id);
        let all: Vec<String> = [files, voice].into_iter().flatten().collect();
        (!all.is_empty()).then(|| all.join("\n"))
    }

    fn forgotten(&self, agent_id: Option<&str>) {
        if agent_id.is_none() {
            // Only the start of the conversation is left, so a later choice has to be told again.
            *self.voice.lock().unwrap_or_else(PoisonError::into_inner) = self.first_voice.clone();
        }
        if let Some(own) = self.told().get_mut(&agent_id.map(str::to_owned)) {
            own.forget_touched(&self.live.now(), &|_| false);
        }
    }
}
