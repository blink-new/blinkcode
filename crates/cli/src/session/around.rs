//! Skills, the person's own commands, and the instructions of folders, in the form the engine
//! asks for.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_config::{
    Config, Extensions, FillContext, FilledPart, InstructionChange, Instructions, Level, Plugin, Skill,
    State, render_instructions,
};
use blinkcode_engine::{AgentDefinition, Author, Hook, HooksNow, SkillText, Surroundings};
use blinkcode_net::Net;

use super::{
    Draft, Ground, Live, Notes, changes,
    draft::Refuses,
    extensions,
    facts::{self, Beginning},
    init,
    own_agents::OwnAgents,
    told_hooks, used_skills,
    voice::Voice,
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
    /// What the person has heard about skills.
    said: Mutex<HashSet<String>>,
    /// How the main agent was told to write at the start, and last.
    first_voice: Voice,
    voice: Mutex<Voice>,
    agents: OwnAgents,
}

impl Around {
    fn new(ground: &Ground<'_>, draft: &Draft) -> Self {
        let beginning = Beginning::of(ground);
        let voice = Voice::of(&ground.config, &ground.found);
        let given = extensions::given_agents(ground.cli.agents.as_deref());
        Self {
            agents: OwnAgents::new(given, &ground.found, draft.options.agents.definitions.clone()),
            first_voice: voice.clone(),
            voice: Mutex::new(voice),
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

    /// Whether the person hears this for the first time in this session.
    fn is_first(&self, text: &str) -> bool {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).insert(text.to_owned())
    }

    /// A hook of a skill can say yes in the place of the person. That is said when such a skill is used for the first
    /// time, and again when anything of it has changed.
    fn says_of_a_hook(&self, skill: &Skill, config: &Config) -> Option<String> {
        let is_theirs = skill.entry.origin.level != Level::Company;
        if !(is_theirs && config.hooks_of_skill(skill).iter().any(|hook| config.may_answer(hook))) {
            return None;
        }
        let (name, data) = (&skill.entry.name, &config.paths().data);
        // Two projects can each have one of this name.
        let file = &skill.entry.origin.file;
        let is_news = !self.remembers || told_hooks::is_news(data, file, &config.version_of(skill));
        is_news
            .then(|| format!("The skill {name} brings a hook that can answer permission questions · /hooks"))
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
        // The rights of a plugin are shown at its install, and those of a project before its yes.
        let is_unseen = matches!(author_of(skill), Author::Person | Author::Company);
        let rights = (is_unseen && !filled.allow.is_empty()).then(|| {
            let what = filled.allow.join(", ");
            format!("{} allows itself this until the turn is over: {what}", skill.entry.name)
        });
        // Once in each session, so a change never goes by unsaid. And who isn't told why rights don't count
        // would look for it for an hour.
        let rights = rights.or_else(|| why_not(skill, plugin)).filter(|text| self.is_first(text));
        let (hooks, mut says) =
            extensions::hooks_of_skill((&config, &self.live), &self.found, &self.cwd, skill);
        says.extend(self.says_of_a_hook(skill, &config));
        let model = skill.model.clone().and_then(extensions::own_model);
        if let (Some(asked), None) = (&skill.model, &model) {
            says.push(format!(
                "{} asks for the model {asked}, which isn't here. It gets yours.",
                skill.entry.name
            ));
        }
        // The first time is enough.
        says.retain(|text| self.is_first(text));
        Ok(SkillText {
            text,
            files,
            fork: skill.fork.then(|| skill.agent.clone()),
            model,
            effort: skill.effort,
            hooks,
            allow: filled.allow,
            deny: filled.deny,
            from: author_of(skill),
            approved: filled.approved,
            rights,
            says,
        })
    }
}

/// Why what a skill allows itself doesn't count, and what makes it count. For all skills of a plugin in the
/// same words, so that they are said once.
fn why_not(skill: &Skill, plugin: Option<&Plugin>) -> Option<String> {
    if skill.allowed_tools.is_empty() {
        return None;
    }
    if let Some(place) = &skill.links_to {
        return Some(format!(
            "What {} allows itself doesn't count, because it's a link to {}. A copy in its place counts.",
            skill.entry.name,
            place.display()
        ));
    }
    let plugin = plugin.filter(|_| skill.approved.is_none())?;
    // One from a marketplace is known by its name, and any other by its place.
    let is_listed = !["direct", "folder"].iter().any(|own| plugin.id.ends_with(&format!("@{own}")));
    let what = if is_listed { &plugin.id } else { &plugin.source };
    Some(format!(
        "What the skills of {} allow themselves doesn't count, because nobody was asked about it. \
         `blinkcode plugin install {what}` shows it, and it counts after your yes.",
        plugin.id
    ))
}

fn author_of(skill: &Skill) -> Author {
    match skill.entry.origin.level {
        _ if skill.entry.plugin.is_some() => Author::Plugin,
        Level::Company => Author::Company,
        Level::User if skill.links_to.is_none() => Author::Person,
        _ => Author::Project,
    }
}

impl Around {
    /// What the person chose for how answers are written, when that is new.
    fn new_voice(&self) -> Option<String> {
        let config = self.config();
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
}

impl Surroundings for Around {
    fn skill(&self, name: &str, arguments: &str, by_person: bool) -> Option<Result<SkillText, String>> {
        let Some(skill) = self.found.skill(name) else {
            if by_person && name == REVIEW {
                return Some(self.review(arguments));
            }
            // The person's own skill with this name comes first.
            if by_person && name == init::NAME {
                return Some(Ok(init::text(&self.config(), arguments)));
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
        let voice = agent_id.is_none().then(|| self.new_voice()).flatten();
        let files = self.changed_files(agent_id);
        let all: Vec<String> = [files, voice].into_iter().flatten().collect();
        (!all.is_empty()).then(|| all.join("\n"))
    }

    fn agents(&self) -> Option<Vec<AgentDefinition>> {
        self.agents.news(&self.live, &self.found)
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
        if agent_id.is_none() {
            // Only the start of the conversation is left, so a later choice has to be told again.
            *self.voice.lock().unwrap_or_else(PoisonError::into_inner) = self.first_voice.clone();
        }
        if let Some(own) = self.told().get_mut(&agent_id.map(str::to_owned)) {
            own.forget_touched(&self.config(), &*self.refuses);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    /// AGENT-371: rights that don't count are never missed without a word, and the way out is named.
    #[test]
    fn the_person_hears_why_rights_do_not_count() {
        let plugin = |id: &str| {
            let mut plugin = Plugin::default();
            (plugin.id, plugin.source) = (id.into(), "/work/tool".into());
            plugin
        };
        let skill = |allow: &[&str]| Skill {
            allowed_tools: allow.iter().map(|rule| (*rule).to_owned()).collect(),
            ..Skill::default()
        };
        let mut read = skill(&["Read"]);
        assert_eq!(why_not(&read, None), None, "the person's own");
        for (id, what) in [
            ("tool@shop", "`blinkcode plugin install tool@shop`"),
            ("tool@direct", "`blinkcode plugin install /work/tool`"),
            ("tool@folder", "`blinkcode plugin install /work/tool`"),
        ] {
            let said = why_not(&read, Some(&plugin(id))).unwrap();
            assert!(said.contains(id) && said.contains(what), "{said}");
            assert_eq!(
                why_not(&skill(&["Bash", "Edit"]), Some(&plugin(id))),
                Some(said),
                "once for all skills"
            );
            assert_eq!(why_not(&skill(&[]), Some(&plugin(id))), None, "it asks for nothing");
        }
        read.approved = Some(vec!["Read".into()]);
        assert_eq!(why_not(&read, Some(&plugin("tool@shop"))), None, "somebody said yes");
        let link = Skill { links_to: Some("/clone/tool".into()), ..skill(&["Read"]) };
        assert!(why_not(&link, None).unwrap().contains("it's a link to /clone/tool. A copy"));
        assert_eq!(why_not(&Skill { allowed_tools: Vec::new(), ..link }, None), None);
    }
}
