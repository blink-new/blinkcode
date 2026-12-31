//! Skills, the person's own commands, and the instructions of folders, in the form the engine
//! asks for.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_config::{
    Config, Extensions, FillContext, FilledPart, InstructionChange, Instructions, Skill, State,
    render_instructions,
};
use blinkcode_engine::{Hook, HooksNow, SkillText, Surroundings};
use blinkcode_net::Net;

use super::{
    Draft, Ground, Live, Notes, changes,
    draft::Refuses,
    extensions,
    facts::{self, Beginning},
    used_skills,
};

const REVIEW: &str = "review";
/// The moment that is over before somebody can say yes to a hook for it.
pub const SESSION_START: &str = "SessionStart";

/// A wrong name is no reason to fill the context.
const MOST_NAMES: usize = 100;
/// So many skills are described to a model that looks for one by words.
const MOST_FOUND: usize = 5;

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    if !ground.cli.bare {
        draft.parts.surroundings = Arc::new(Around::new(ground, draft));
    }
}

struct Around {
    live: Arc<Live>,
    /// The settings the hooks were made from.
    seen: Mutex<Arc<Config>>,
    /// Files that a rule keeps from being read.
    refuses: Refuses,
    found: Arc<Extensions>,
    session_id: String,
    cwd: PathBuf,
    /// A session that leaves nothing behind doesn't say which skills it used either.
    remembers: bool,
    beginning: Beginning,
    /// The day the model knows of.
    day: Mutex<String>,
    /// What each agent was told. The main agent has no name.
    told: Mutex<HashMap<Option<String>, Instructions>>,
}

impl Around {
    fn new(ground: &Ground<'_>, draft: &Draft) -> Self {
        let beginning = Beginning::of(ground);
        Self {
            live: Arc::clone(&ground.live),
            seen: Mutex::new(ground.live.now()),
            refuses: Arc::clone(&draft.refuses),
            found: Arc::clone(&ground.found),
            session_id: ground.session_id(),
            cwd: ground.cwd.clone(),
            remembers: !ground.cli.no_session_persistence,
            day: Mutex::new(beginning.opening.date.clone()),
            beginning,
            told: Mutex::new([(None, ground.instructions.clone())].into()),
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
        Ok(SkillText { text, fork: Some(Some(REVIEW.into())) })
    }

    /// For a name that no skill has, which may be words about the task.
    fn no_skill(&self, name: &str) -> String {
        let found = self.found.find_skills(name, MOST_FOUND);
        if !found.is_empty() {
            return format!(
                "No skill has the name {name}. Load one of these by its name if it fits:\n- {}",
                found.join("\n- ")
            );
        }
        let skills = self.found.skills().iter();
        let usable = skills.filter(|skill| skill.for_model && skill.entry.state != State::PersonOnly);
        let names: Vec<&str> = usable.map(|skill| skill.entry.name.as_str()).take(MOST_NAMES).collect();
        format!("There is no skill named {name}. There are: {}.", names.join(", "))
    }

    fn fill(&self, skill: &Skill, arguments: &str) -> Result<SkillText, String> {
        let plugin = skill.entry.plugin.as_ref();
        let plugin = plugin.and_then(|id| self.found.plugins().iter().find(|plugin| plugin.id == *id));
        let context = FillContext { args: arguments, session_id: &self.session_id, effort: "" };
        let filled = self.config().fill(skill, plugin, context).map_err(|error| error.to_string())?;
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
        if !filled.files.is_empty() {
            text.push_str(&format!("\nIt names these files. Read them first: {}", filled.files.join(", ")));
        }
        Ok(SkillText { text, fork: skill.fork.then(|| skill.agent.clone()) })
    }
}

impl Surroundings for Around {
    fn skill(&self, name: &str, arguments: &str, by_person: bool) -> Option<Result<SkillText, String>> {
        let Some(skill) = self.found.skill(name) else {
            if by_person && name == REVIEW {
                return Some(self.review(arguments));
            }
            // What a person types after a slash may be a path, or anything else.
            return (!by_person).then(|| Err(self.no_skill(name)));
        };
        let name = &skill.entry.name;
        if by_person && !skill.for_person {
            return Some(Err(format!("{name} is only for the model to use.")));
        }
        if !by_person && (!skill.for_model || skill.entry.state == State::PersonOnly) {
            return Some(Err(format!("Only the person can start {name}.")));
        }
        let filled = self.fill(skill, arguments);
        if filled.is_ok() && self.remembers {
            used_skills::add(&self.config().paths().data, name);
        }
        Some(filled)
    }

    fn touched(&self, agent_id: Option<&str>, paths: &[PathBuf]) -> Option<String> {
        let mut told = self.told();
        let own = told
            .entry(agent_id.map(str::to_owned))
            .or_insert_with(|| Instructions::load(&self.config(), &*self.refuses));
        let new = own.touch(paths, &*self.refuses);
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
        for change in own.refresh(&self.config(), &*self.refuses) {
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
        let now_held = now.held_back().to_vec();
        let notes = Notes::new(true);
        for held in now.held_back().iter().filter(|held| !before.held_back().contains(held)) {
            let what = format!("{} {}", held.kind, held.name);
            self.live.waits_for_a_yes(what.clone(), held.sum(), &what);
        }
        for held in before.held_back() {
            if !now.held_back().iter().any(|now| (&now.kind, &now.name) == (&held.kind, &held.name)) {
                self.live.waits_no_more(&format!("{} {}", held.kind, held.name));
            }
        }
        let hooks = |config: &Config, notes: &Notes| {
            let net = Net::new(blinkcode_net::Settings::from_env());
            // Only the list counts from now on. The variables stay those of the start.
            extensions::hooks(config, &self.found, &self.cwd, net, false, &Vec::new(), (notes, &self.live))
        };
        let said_before = Notes::new(true);
        let list_before = hooks(&before, &said_before).list;
        let said_before = said_before.into_kept();
        let hooks = hooks(&now, &notes);
        let new = notes.into_kept().into_iter().filter(|note| !said_before.contains(note));
        let (now, later): (Vec<_>, Vec<_>) = new.partition(|note| note.speaks_up);
        later.into_iter().for_each(|note| self.live.take(note));
        // Only a yes makes up for a start that was missed, and no change of a file.
        let got_a_yes = before
            .held_back()
            .iter()
            .any(|held| held.kind == "hooks" && held.name == SESSION_START && !now_held.contains(held));
        let is_late = |hook: &&Hook| got_a_yes && hook.event == SESSION_START && !list_before.contains(hook);
        let late = hooks.list.iter().filter(is_late).cloned().collect();
        let notes = now.into_iter().map(|note| note.text).collect();
        Some(HooksNow { list: hooks.list, notes, late })
    }

    fn opening(&self, window: u64) -> Option<String> {
        let mut text = {
            let told = self.told();
            self.beginning.text(told.get(&None)?, &self.config(), window).0
        };
        // The engine asks on a thread that may wait.
        let config = self.config();
        let state = facts::repository(&self.cwd, &config);
        if let Some(state) = tokio::runtime::Handle::current().block_on(state) {
            text.push_str("\n\n");
            text.push_str(&state);
        }
        Some(text)
    }

    fn keeps_note(&self, text: &str) -> bool {
        self.live.keeps(text)
    }

    fn forgotten(&self, agent_id: Option<&str>) {
        if let Some(own) = self.told().get_mut(&agent_id.map(str::to_owned)) {
            own.forget_touched(&self.config(), &*self.refuses);
        }
    }
}
