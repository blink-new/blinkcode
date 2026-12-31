//! Skills, the person's own commands, and the instructions of folders, in the form the engine
//! asks for.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_config::{
    Config, Extensions, FillContext, FilledPart, InstructionChange, InstructionFile, InstructionState,
    Instructions, Level, Skill, State, render_instructions,
};
use blinkcode_engine::{HooksNow, News, SkillText, Surroundings};
use blinkcode_net::Net;
use serde_json::{Value, json};

use super::{
    Draft, Ground, Live, Notes, changes,
    draft::Refuses,
    extensions,
    facts::{self, Beginning},
    setup, used_skills,
};

const REVIEW: &str = "review";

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
    /// The name of the provider that answers.
    provider: String,
    /// A session that leaves nothing behind doesn't say which skills it used either.
    remembers: bool,
    beginning: Beginning,
    /// The day the model knows of.
    day: Mutex<String>,
    /// What hooks may want to hear about, and have not yet.
    news: Mutex<Vec<News>>,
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
            provider: ground.provider.name.clone(),
            remembers: !ground.cli.no_session_persistence,
            day: Mutex::new(beginning.opening.date.clone()),
            beginning,
            news: Mutex::new(read(ground.instructions.files(), "session_start", None)),
            told: Mutex::new([(None, ground.instructions.clone())].into()),
        }
    }

    fn tell(&self, news: Vec<News>) {
        self.news.lock().unwrap_or_else(PoisonError::into_inner).extend(news);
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
        Ok(SkillText { text, fork: Some(Some(REVIEW.into())), source: String::new() })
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
        let source = source_name(skill.entry.origin.level).to_owned();
        Ok(SkillText { text, fork: skill.fork.then(|| skill.agent.clone()), source })
    }
}

/// For `InstructionsLoaded`: the files among these that count now.
fn read(files: &[InstructionFile], reason: &str, touched: Option<&PathBuf>) -> Vec<News> {
    let loaded = files.iter().filter(|file| file.state == InstructionState::Loaded);
    let news = loaded.map(|file| {
        let reason = match (&file.imported_by, touched) {
            (Some(_), _) => "include",
            (None, Some(_)) if !file.paths.is_empty() => "path_glob_match",
            (None, Some(_)) => "nested_traversal",
            (None, None) => reason,
        };
        let kind = match file.origin.level {
            Level::Company => "Managed",
            Level::Project => "Project",
            Level::ProjectLocal => "Local",
            _ => "User",
        };
        let mut fields = json!({"file_path": file.origin.file, "memory_type": kind, "load_reason": reason});
        let more: [(&str, Option<Value>); 3] = [
            ("parent_file_path", file.imported_by.as_ref().map(|by| json!(by))),
            ("trigger_file_path", touched.map(|path| json!(path))),
            ("globs", (reason == "path_glob_match").then(|| json!(file.paths))),
        ];
        for (name, value) in more {
            if let Some(value) = value {
                fields[name] = value;
            }
        }
        News { event: "InstructionsLoaded", subject: reason.into(), fields }
    });
    news.collect()
}

/// Where a skill or a command comes from, in the words of Claude Code.
fn source_name(level: Level) -> &'static str {
    match level {
        Level::BuiltIn => "builtin",
        Level::Plugin => "plugin",
        Level::Project => "projectSettings",
        Level::ProjectLocal => "localSettings",
        Level::Company => "policySettings",
        Level::User | Level::Environment | Level::CommandLine => "userSettings",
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
        self.tell(read(&new, "nested_traversal", paths.first()));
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
        let changed = now.changed_files(&before).into_iter().map(|(level, file)| {
            let source = match level {
                Level::Company => "policy_settings",
                Level::Project => "project_settings",
                Level::ProjectLocal => "local_settings",
                _ => "user_settings",
            };
            let fields = json!({"source": source, "file_path": file});
            News { event: "ConfigChange", subject: source.into(), fields }
        });
        self.tell(changed.collect());
        let notes = Notes::new(true);
        for held in now.held_back().iter().filter(|held| !before.held_back().contains(held)) {
            notes.add(format!(
                "{} {} is new or changed. It is off until you say yes to it.",
                held.kind, held.name
            ));
        }
        let net = Net::new(blinkcode_net::Settings::from_env());
        // Only the list counts from now on. The variables stay those of the start.
        let with =
            extensions::With { folder: &self.cwd, bare: false, provider: &self.provider, own: &Vec::new() };
        let hooks = extensions::hooks(&now, &self.found, net, &with, &notes);
        Some(HooksNow { list: hooks.list, notes: notes.into_kept() })
    }

    fn news(&self) -> Vec<News> {
        std::mem::take(&mut *self.news.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn opening(&self, window: u64) -> Option<String> {
        let mut text = {
            let told = self.told();
            let own = told.get(&None)?;
            // It is asked for when a summary takes the place of the conversation.
            self.tell(read(own.files(), "compact", None));
            self.beginning.text(own, &self.config(), window).0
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
            own.forget_touched(&self.config(), &*self.refuses);
        }
    }
}
