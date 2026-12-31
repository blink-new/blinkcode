//! Skills, the person's own commands, and the instructions of folders, in the form the engine
//! asks for.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_config::{
    Config, Extensions, FillContext, FilledPart, InstructionChange, Instructions, Skill, State,
    render_instructions,
};
use blinkcode_engine::{HooksNow, SkillText, Surroundings};
use blinkcode_net::Net;

use super::{
    Draft, Ground, Live, Notes, changes, extensions,
    facts::{self, Beginning},
    setup, skills,
};

const REVIEW: &str = "review";

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    if !ground.cli.bare {
        draft.parts.surroundings = Arc::new(Around::new(ground));
    }
}

struct Around {
    live: Arc<Live>,
    /// The settings the hooks were made from.
    seen: Mutex<Arc<Config>>,
    found: Arc<Extensions>,
    session_id: String,
    cwd: PathBuf,
    beginning: Beginning,
    /// The day the model knows of.
    day: Mutex<String>,
    /// What each agent was told. The main agent has no name.
    told: Mutex<HashMap<Option<String>, Instructions>>,
    /// Whether anything may be written down about this session.
    remembers: bool,
    /// What the person has heard about skills.
    said: Mutex<HashSet<String>>,
}

impl Around {
    fn new(ground: &Ground<'_>) -> Self {
        let beginning = Beginning::of(ground);
        Self {
            live: Arc::clone(&ground.live),
            seen: Mutex::new(ground.live.now()),
            found: Arc::clone(&ground.found),
            session_id: ground.session_id(),
            cwd: ground.cwd.clone(),
            day: Mutex::new(beginning.opening.date.clone()),
            beginning,
            told: Mutex::new([(None, ground.instructions.clone())].into()),
            remembers: !ground.cli.no_session_persistence,
            said: Mutex::default(),
        }
    }

    fn config(&self) -> Arc<Config> {
        self.live.now()
    }

    fn told(&self) -> MutexGuard<'_, HashMap<Option<String>, Instructions>> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A line when the day is another one than the model knows of.
    fn new_day(&self, today: String) -> String {
        let mut day = self.day.lock().unwrap_or_else(PoisonError::into_inner);
        if *day == today {
            return String::new();
        }
        let line = format!("The date is {today} now.\n");
        *day = today;
        line
    }

    /// `/review` is a skill of our own, unless the person has one with this name.
    fn review(&self, asked: &str) -> Result<SkillText, String> {
        let find = changes::to_review(&self.cwd, asked, self.config().trust().trusted);
        // The engine asks on a thread that may wait.
        let text = tokio::runtime::Handle::current().block_on(find)?;
        Ok(SkillText { text, fork: Some(Some(REVIEW.into())), ..SkillText::default() })
    }

    fn fill(&self, skill: &Skill, arguments: &str) -> Result<SkillText, String> {
        let plugin = skill.entry.plugin.as_ref();
        let plugin = plugin.and_then(|id| self.found.plugins().iter().find(|plugin| plugin.id == *id));
        let context = FillContext { args: arguments, session_id: &self.session_id, effort: "" };
        let config = self.config();
        let filled = config.fill(skill, plugin, context).map_err(|error| error.to_string())?;
        let name = skill.entry.name.replace('"', "'");
        let mut text = format!("<skill name=\"{name}\" folder=\"{}\">\n", skill.folder.display());
        for part in &filled.parts {
            match part {
                FilledPart::Text(part) => text.push_str(part),
                FilledPart::Shell { command, .. } => {
                    text.push_str(&format!(
                        "[Not run yet: {command}. Run it with Bash if you need what it prints.]"
                    ));
                }
            }
        }
        text.push_str("\n</skill>");
        // One beside the skill is meant before one of the project.
        let beside = |name: String| {
            let path = skill.folder.join(&name);
            if path.is_file() { path.display().to_string() } else { name }
        };
        let files = filled.files.into_iter().map(beside).collect();
        if self.remembers {
            // It only decides which descriptions stay whole.
            config.skill_was_used(skill).ok();
        }
        let (hooks, mut says) = extensions::hooks_of_skill(&config, &self.found, &self.cwd, skill);
        let model = skill.model.clone().and_then(extensions::own_model);
        if let (Some(asked), None) = (&skill.model, &model) {
            says.push(format!(
                "{} asks for the model {asked}, which isn't here. It gets yours.",
                skill.entry.name
            ));
        }
        // The first time is enough.
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        says.retain(|text| said.insert(text.clone()));
        Ok(SkillText {
            text,
            files,
            fork: skill.fork.then(|| skill.agent.clone()),
            model,
            effort: skill.effort,
            hooks,
            allow: filled.allow,
            deny: filled.deny,
            says,
        })
    }
}

impl Surroundings for Around {
    fn skill(&self, name: &str, arguments: &str, by_person: bool) -> Option<Result<SkillText, String>> {
        let Some(skill) = self.found.skill(name) else {
            if by_person && name == REVIEW {
                return Some(self.review(arguments));
            }
            // What a person types after a slash may be a path, or anything else.
            return (!by_person).then(|| Err(skills::not_there(&self.found, name)));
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
            .or_insert_with(|| Instructions::load(&self.config(), &|_| false));
        let new = own.touch(paths, &|_| false);
        Some(render_instructions(&new)).filter(|text| !text.is_empty())
    }

    fn changed(&self, agent_id: Option<&str>) -> Option<String> {
        let mut told = self.told();
        let own = told.get_mut(&agent_id.map(str::to_owned))?;
        let (mut files, mut gone) = (Vec::new(), String::new());
        // The date at the beginning stays as it was sent, or nothing after it would be cached.
        if agent_id.is_none() {
            gone.push_str(&self.new_day(facts::today()));
        }
        for change in own.refresh(&self.config(), &|_| false) {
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

    fn hooks(&self) -> Option<HooksNow> {
        let now = self.config();
        let before = {
            let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
            if Arc::ptr_eq(&seen, &now) {
                return None;
            }
            std::mem::replace(&mut *seen, Arc::clone(&now))
        };
        let notes = Notes::new(true);
        for held in now.held_back().iter().filter(|held| !before.held_back().contains(held)) {
            notes.add(format!(
                "{} {} is new or changed. It is off until you say yes to it.",
                held.kind, held.name
            ));
        }
        let net = Net::new(blinkcode_net::Settings::from_env());
        let hooks = extensions::hooks(&now, &self.found, &self.cwd, net, false, &notes);
        Some(HooksNow { list: hooks.list, notes: notes.into_kept() })
    }

    fn opening(&self) -> Option<String> {
        let mut text = {
            let told = self.told();
            self.beginning.text(told.get(&None)?, &self.config())
        };
        // The engine asks on a thread that may wait.
        let config = self.config();
        let state = facts::repository(&self.cwd, &config.settings().attribution);
        if let Some(state) = tokio::runtime::Handle::current().block_on(state) {
            text.push_str("\n\n");
            text.push_str(&state);
        }
        Some(text)
    }

    fn tells_setup(&self, tokens: u64) -> bool {
        let config = self.config();
        setup::is_news(&config.paths().data, &config.project().main, tokens)
    }

    fn forgotten(&self, agent_id: Option<&str>) {
        if let Some(own) = self.told().get_mut(&agent_id.map(str::to_owned)) {
            own.forget_touched(&self.config(), &|_| false);
        }
    }
}
