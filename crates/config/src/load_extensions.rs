//! Finds skills, commands, agents and output styles, and decides which one a name means.
//!
//! Finding them reads the top of each file only, on several threads when there are many, and
//! happens the first time somebody asks: the first frame never waits for it.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use crate::{
    Agent, Config, Customization, Entry, HeldBack, Hook, HookGroup, Kind as Thing, Level, McpEntry,
    MemoryScope, Origin, OutputStyle, Plugin, Problem, Severity, Skill, State, Switch,
    check::{Check, clean, distance, fields_of, is_hidden, nearest},
    files::{self, Stamp, Unread},
    front,
    instructions::{holds_login, markdown_in},
    jsonc::{Kind, Node},
    plugins::{Named, named_places, place_in},
    runs::{Line, lines_of_hook, lines_of_server},
    shape::{Field, Shaped, settings},
    start::Hashes,
    text,
    tool_names::{misspelled, part_of, with_our_name},
    trust::fingerprint,
};

/// Enough for any front matter. The rest of a skill is read when it is used.
const TOP: u64 = 72 * 1024;
/// A longer definition would fill the context before work begins.
const LARGEST: u64 = 256 * 1024;
const LONGEST_NAME: usize = 64;
const MOST: usize = 20_000;

settings! {
    /// The front matter of a skill or command.
    struct SkillHeader {
        /// Its name in lists.
        name "name": Option<String> = Replace, Anyone;
        /// What it does, for the model and the menu.
        description "description": Option<String> = Replace, Anyone;
        /// When the model should use it.
        when_to_use "when_to_use": Option<String> = Replace, Anyone;
        /// What to type after the name.
        argument_hint "argument-hint": Option<String> = Replace, Anyone;
        /// Names for the arguments.
        arguments "arguments": Vec<String> = Replace, Anyone;
        /// Only the person may start it.
        disable_model_invocation "disable-model-invocation": bool = Replace, Anyone;
        /// Whether the person sees it in the menu.
        user_invocable "user-invocable": Option<bool> = Replace, Anyone;
        /// Permission rules that hold while it runs.
        allowed_tools "allowed-tools": Vec<String> = Replace, Anyone;
        /// Tools it may not use.
        disallowed_tools "disallowed-tools": Vec<String> = Replace, Anyone;
        /// The model for its turn.
        model "model": Option<String> = Replace, Anyone;
        /// How hard the model thinks in its turn.
        effort "effort": Option<blinkcode_protocol::model::Effort> = Replace, Anyone;
        /// `fork` runs it in an agent of its own.
        context "context": Option<String> = Replace, Anyone;
        /// The type of that agent.
        agent "agent": Option<String> = Replace, Anyone;
        /// Don't wait for that agent.
        background "background": Option<bool> = Replace, Anyone;
        /// Files it is for.
        paths "paths": Vec<String> = Replace, Anyone;
        /// The shell for its command lines.
        shell "shell": Option<String> = Replace, Anyone;
        /// Hooks that run while it is in use.
        hooks "hooks": BTreeMap<String, Vec<HookGroup>> = Replace, Anyone;
        /// For people.
        license "license": Option<Value> = Replace, Anyone;
        /// For people.
        compatibility "compatibility": Option<Value> = Replace, Anyone;
        /// For other programs.
        metadata "metadata": Option<Value> = Replace, Anyone;
        /// For people.
        version "version": Option<Value> = Replace, Anyone;
    }

    /// The front matter of an agent.
    struct AgentHeader {
        /// What to call it.
        name "name": Option<String> = Replace, Anyone;
        /// When to use it.
        description "description": Option<String> = Replace, Anyone;
        /// The only tools it has.
        tools "tools": Option<Vec<String>> = Replace, Anyone;
        /// Tools it does not have.
        disallowed_tools "disallowedTools": Vec<String> = Replace, Anyone;
        /// Its model, or `inherit`.
        model "model": Option<String> = Replace, Anyone;
        /// How hard it thinks.
        effort "effort": Option<blinkcode_protocol::model::Effort> = Replace, Anyone;
        /// The mode it would like. It never gets more than its parent has.
        permission_mode "permissionMode": Option<blinkcode_protocol::PermissionMode> = Replace, Anyone;
        /// How many turns it may take.
        max_turns "maxTurns": Option<u64> = Replace, Anyone;
        /// Skills it knows from the start.
        skills "skills": Vec<String> = Replace, Anyone;
        /// MCP servers, by name or written out.
        mcp_servers "mcpServers": Option<Value> = Replace, Anyone;
        /// Hooks that run while it works.
        hooks "hooks": BTreeMap<String, Vec<HookGroup>> = Replace, Anyone;
        /// Whether it keeps notes: user, project or local.
        memory "memory": Option<String> = Replace, Anyone;
        /// `worktree` gives it a copy of the project.
        isolation "isolation": Option<String> = Replace, Anyone;
        /// Don't wait for it.
        background "background": bool = Replace, Anyone;
        /// Leave the instruction files out.
        omit_instructions "omitClaudeMd": bool = Replace, Anyone;
        /// Its color in lists.
        color "color": Option<String> = Replace, Anyone;
        /// The first prompt when a session starts as this agent.
        initial_prompt "initialPrompt": Option<String> = Replace, Anyone;
    }

    /// The front matter of an output style.
    struct StyleHeader {
        /// What to call it.
        name "name": Option<String> = Replace, Anyone;
        /// What answers look like with it.
        description "description": Option<String> = Replace, Anyone;
        /// Keep the program's own instructions for writing code.
        keep_coding_instructions "keep-coding-instructions": bool = Replace, Anyone;
    }
}

/// Everything that adds to what the program can do.
#[derive(Debug, Clone, Default)]
pub struct Extensions {
    pub(crate) skills: Vec<Skill>,
    pub(crate) agents: Vec<Agent>,
    pub(crate) styles: Vec<OutputStyle>,
    pub(crate) plugins: Vec<Plugin>,
    pub(crate) problems: Vec<Problem>,
    pub(crate) held: Vec<HeldBack>,
    /// Files and folders to look at for changes.
    pub(crate) stamps: Vec<(PathBuf, Option<Stamp>)>,
    /// The real folders of skills, by where they were found.
    pub(crate) real_folders: HashMap<OsString, PathBuf>,
    /// The real folders of [`Config::readable_folders`], asked from the disk once.
    pub(crate) readable: OnceLock<HashMap<OsString, PathBuf>>,
}

impl Extensions {
    /// Skills and custom commands, sorted by name, also those that are off or held back.
    pub fn skills(&self) -> &[Skill] {
        &self.skills
    }

    pub fn agents(&self) -> &[Agent] {
        &self.agents
    }

    /// Output styles, the built-in ones included.
    pub fn output_styles(&self) -> &[OutputStyle] {
        &self.styles
    }

    pub fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }

    /// Files that could not be used and why, clashes of names, and unknown keys.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// What of the project waits for a yes.
    pub fn held_back(&self) -> &[HeldBack] {
        &self.held
    }

    /// The skill or command a typed or called name means, if it is on. A plugin's `p:name` is
    /// also found as `name` when nothing else has that name.
    pub fn skill(&self, name: &str) -> Option<&Skill> {
        SkillNames::of(&self.skills).get(name)
    }

    /// All names of the skill that each name means. A rule for one of them is a rule for the skill.
    pub fn names_of_skills(&self) -> BTreeMap<String, Vec<String>> {
        let names_of = |skill: &Skill| {
            let name = &skill.entry.name;
            let (plugin, bare) =
                name.rsplit_once(':').map_or((None, &**name), |(plugin, bare)| (Some(plugin), bare));
            let bare = [Some(bare), skill.called.as_deref()].into_iter().flatten().map(str::to_owned);
            let bare: Vec<String> = bare.collect();
            let with_plugin = bare.iter().filter_map(|name| Some(format!("{}:{name}", plugin?)));
            with_plugin.chain(bare.iter().cloned()).collect::<Vec<_>>()
        };
        let meant = SkillNames::of(&self.skills);
        let all = self.skills.iter().flat_map(names_of);
        all.filter_map(|name| Some((key_of(&name), names_of(meant.get(&name)?)))).collect()
    }

    /// Two skills that say they have the same name. Their folders' names still work.
    fn say_claimed_twice(&mut self) {
        let mut problems = Vec::new();
        let meant = SkillNames::of(&self.skills);
        let names: std::collections::BTreeSet<String> =
            self.skills.iter().filter_map(|skill| skill.called.as_deref().map(key_of)).collect();
        for name in names {
            let claims = meant.called.get(&name).map_or(&[][..], Vec::as_slice);
            let counts = meant.own.get(&name).or(claims.first()).copied();
            for other in claims.iter().filter(|other| counts.is_some_and(|one| !std::ptr::eq(one, **other))) {
                let message = format!(
                    "`/{name}` starts {}. This one says it has that name too; type `/{}`.",
                    counts.map(|one| one.entry.origin.file.display().to_string()).unwrap_or_default(),
                    other.entry.name
                );
                problems.push(Problem {
                    severity: Severity::Warning,
                    origin: other.entry.origin.clone(),
                    message,
                });
            }
        }
        self.problems.append(&mut problems);
    }

    pub fn agent(&self, name: &str) -> Option<&Agent> {
        pick(&self.agents, name.trim_start_matches('@'), |agent| &agent.entry)
    }

    pub fn output_style(&self, name: &str) -> Option<&OutputStyle> {
        pick(&self.styles, name, |style| &style.entry)
    }

    /// Whether a file changed, came or went since these were found.
    pub fn is_current(&self) -> bool {
        self.stamps.iter().all(|(path, stamp)| Stamp::of(path) == *stamp)
    }

    /// The skills that the model may start by itself.
    fn for_model(&self) -> impl Iterator<Item = &Skill> {
        self.skills
            .iter()
            .filter(|skill| skill.for_model && matches!(skill.entry.state, State::On | State::NameOnly))
    }

    /// The list of skills for the model, in about `room` bytes. Every name is in it. When not all
    /// descriptions fit, those of the skills in `used` do, the first of them before the others, and
    /// whole: half a sentence says little. Also gives how many have only their name.
    pub fn skill_list(&self, room: usize, used: &[String]) -> (String, usize) {
        let skills: Vec<&Skill> = self.for_model().filter(|skill| skill.paths.is_empty()).collect();
        let mut left = room.saturating_sub(skills.iter().map(|skill| skill.entry.name.len() + 2).sum());
        let mut fits = |line: &str| {
            let is_in = line.len() <= left;
            left -= if is_in { line.len() } else { 0 };
            is_in
        };
        let whole: usize = skills.iter().map(|skill| about(skill).len() + 5).sum();
        let shown: HashSet<&str> = if whole <= room {
            skills.iter().map(|skill| skill.entry.name.as_str()).collect()
        } else {
            let find = |name: &String| skills.iter().find(|skill| skill.entry.name == *name);
            let used = used.iter().filter_map(find).filter(|skill| fits(&about(skill)));
            used.map(|skill| skill.entry.name.as_str()).collect()
        };
        // Always in one order, or nothing after a skill that was used would be read from the cache.
        let (told, named): (Vec<&Skill>, Vec<&Skill>) =
            skills.into_iter().partition(|skill| shown.contains(skill.entry.name.as_str()));
        let mut out: String = told.iter().map(|skill| format!("- {}\n", about(skill))).collect();
        if !named.is_empty() {
            let names: Vec<&str> = named.iter().map(|skill| skill.entry.name.as_str()).collect();
            out.push_str(&format!("Only by name: {}\n", names.join(", ")));
        }
        (out, named.len())
    }

    /// Up to `most` skills for the model that these words are about, the best first, each with its
    /// name and description. A word that few skills have says more than one that many have.
    pub fn find_skills(&self, words: &str, most: usize) -> Vec<String> {
        let texts: Vec<(&Skill, Vec<String>, Vec<String>)> = self
            .for_model()
            .map(|skill| (skill, words_of(&skill.entry.name), words_of(&about(skill))))
            .collect();
        let asked: HashSet<String> = words_of(words).into_iter().collect();
        let mut worth = vec![0.0; texts.len()];
        for word in &asked {
            let has = |all: &[String]| all.iter().any(|other| is_like(word, other));
            let hits: Vec<(bool, bool)> =
                texts.iter().map(|(_, name, about)| (has(name), has(about))).collect();
            let count = hits.iter().filter(|(name, about)| *name || *about).count();
            let rare = ((texts.len() + 1) as f64 / (count + 1) as f64).ln();
            for (worth, (name, about)) in worth.iter_mut().zip(hits) {
                *worth += rare * (f64::from(u8::from(name)) * 2.0 + f64::from(u8::from(about)));
            }
        }
        let mut found: Vec<_> = texts.iter().zip(worth).filter(|(_, worth)| *worth > 0.0).collect();
        found.sort_by(|(_, one), (_, other)| other.total_cmp(one));
        found.into_iter().take(most).map(|((skill, ..), _)| about(skill)).collect()
    }
}

/// `release: How we publish a version.`
fn about(skill: &Skill) -> String {
    const LONGEST: usize = 1536;
    let name = &skill.entry.name;
    let when = skill.when_to_use.as_deref().map(|when| format!(" {when}")).unwrap_or_default();
    let mut text = format!("{}{when}", skill.entry.description).replace('\n', " ");
    let end = (0..=LONGEST.min(text.len())).rev().find(|at| text.is_char_boundary(*at));
    text.truncate(end.unwrap_or(0));
    if text.is_empty() || skill.entry.state == State::NameOnly {
        name.clone()
    } else {
        format!("{name}: {text}")
    }
}

fn words_of(text: &str) -> Vec<String> {
    let words = text.split(|letter: char| !letter.is_alphanumeric());
    words.filter(|word| word.chars().count() > 1).map(str::to_lowercase).collect()
}

/// `invoice` and `invoices`, `test` and `testing`, `document` and `documentation`.
fn is_like(one: &str, other: &str) -> bool {
    let (short, long) = if one.len() <= other.len() { (one, other) } else { (other, one) };
    short == long || (short.chars().count() > 3 && long.starts_with(short) && long.len() - short.len() <= 5)
}

fn pick<'a, T>(all: &'a [T], name: &str, entry: impl Fn(&T) -> &Entry) -> Option<&'a T> {
    let key = key_of(name);
    let on = |item: &&T| entry(item).state.is_on();
    if let Some(found) = all.iter().find(|item| key_of(&entry(item).name) == key) {
        return Some(found).filter(on);
    }
    let mut short = all.iter().filter(on).filter(|item| {
        entry(item).plugin.is_some()
            && entry(item).name.split_once(':').is_some_and(|(_, own)| key_of(own) == key)
    });
    short.next().filter(|_| short.next().is_none())
}

/// Whatever has a `SKILL.md` in it: not a whole home, and no place where logins are kept. `ours` are the real
/// folders of the person and of ours.
fn is_harmless(folder: &Path, ours: &[PathBuf]) -> bool {
    if folder.parent().is_none()
        || ours.iter().any(|place| place.starts_with(folder))
        || holds_login(&folder.join("x"))
    {
        return false;
    }
    // A skill's own `.env` is refused by itself, and the rest of the skill still works.
    let mut entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    !entries.any(|entry| {
        let path = entry.path();
        let is_env = path.file_name().is_some_and(|name| name.to_string_lossy().contains(".env"));
        // The list says what it is. Only a link has to be followed.
        let is_folder =
            || entry.file_type().is_ok_and(|kind| kind.is_dir() || kind.is_symlink() && path.is_dir());
        !is_env && (holds_login(&path) || is_folder() && holds_login(&path.join("x")))
    })
}

/// Which skill each name means. Made once for all names, because looking through all skills for each
/// of them takes longer than the whole start when there are a thousand.
#[derive(Default)]
struct SkillNames<'a> {
    /// The first that has the name, on or off.
    own: HashMap<String, &'a Skill>,
    /// A plugin's, without the plugin. Nothing where two have it.
    short: HashMap<String, Option<&'a Skill>>,
    /// Those with this name in their head, the one that counts first. With and without the plugin.
    called: HashMap<String, Vec<&'a Skill>>,
}

impl<'a> SkillNames<'a> {
    fn of(skills: &'a [Skill]) -> Self {
        let mut names = Self::default();
        for skill in skills {
            let name = &skill.entry.name;
            names.own.entry(key_of(name)).or_insert(skill);
            if !skill.entry.state.is_on() {
                continue;
            }
            if let (Some(_), Some((_, short))) = (&skill.entry.plugin, name.split_once(':')) {
                names.short.entry(key_of(short)).and_modify(|one| *one = None).or_insert(Some(skill));
            }
            if let Some(called) = &skill.called {
                let whole = name.rsplit_once(':').map(|(before, _)| key_of(&format!("{before}:{called}")));
                for key in whole.into_iter().chain([key_of(called)]) {
                    names.called.entry(key).or_default().push(skill);
                }
            }
        }
        for found in names.called.values_mut() {
            found.sort_by_key(|skill| std::cmp::Reverse(skill.entry.origin.level));
        }
        names
    }

    fn get(&self, name: &str) -> Option<&'a Skill> {
        let key = key_of(name.trim_start_matches('/'));
        // A name somebody has isn't free for others, also when that one is off.
        if let Some(skill) = self.own.get(&key) {
            return Some(*skill).filter(|skill| skill.entry.state.is_on());
        }
        let short = self.short.get(&key).copied().flatten();
        short.or_else(|| self.called.get(&key)?.first().copied())
    }
}

/// Names are the same in any case and any way to write an accent.
fn key_of(name: &str) -> String {
    if name.is_ascii() {
        name.to_ascii_lowercase()
    } else {
        name.nfc().collect::<String>().to_lowercase().nfc().collect()
    }
}

/// Where to look, and what counts as a match there.
struct Place {
    folder: PathBuf,
    level: Level,
    /// The plugin's id and short name.
    plugin: Option<(String, String)>,
    /// Its files as they were installed.
    hashes: Hashes,
    /// The rights of its skills that a yes named.
    approved: Option<BTreeMap<String, Vec<String>>>,
    /// A larger number wins inside one level.
    rank: usize,
    /// The folder inside the project, for skills of a package.
    package: Option<String>,
    /// What a plugin names in its manifest.
    named: Named,
}

impl Place {
    fn of(plugin: &Plugin) -> Self {
        let name = plugin.id.split('@').next().unwrap_or_default().to_owned();
        Self {
            folder: plugin.folder.clone(),
            level: Level::Plugin,
            plugin: Some((plugin.id.clone(), name)),
            hashes: plugin.hashes.clone(),
            approved: plugin.approved.clone(),
            rank: 0,
            package: None,
            named: named_places(&plugin.folder),
        }
    }
}

/// One file with its top read.
struct Found {
    file: PathBuf,
    place: usize,
    kind: Thing,
    /// Nobody has looked yet whether it is there.
    is_a_guess: bool,
    /// The true path of a skill's folder.
    real_folder: Option<PathBuf>,
    /// The name its place gives it.
    name: String,
    text: Result<String, String>,
    /// The true path, with links followed.
    real: PathBuf,
    stamp: Option<Stamp>,
}

impl Config {
    /// Finds everything. Takes time with thousands of files, so call it away from the screen's
    /// thread. `reserved` are names of commands that come with the program.
    pub fn find_extensions(&self, reserved: &[&str]) -> Extensions {
        self.find_extensions_for(reserved, &[])
    }

    /// The same, with the skills and agents of packages that work has touched. Those have the
    /// name `folder:name`, so that `/deploy` never means the wrong package.
    pub fn find_extensions_for(&self, reserved: &[&str], touched: &[PathBuf]) -> Extensions {
        let mut out = Extensions::default();
        let plugins = self.load_plugins(&mut out);
        let places = self.places(&plugins, touched);
        self.gather(out, plugins, &places, reserved)
    }

    /// What one plugin would bring, before it is installed.
    pub(crate) fn extensions_of(&self, plugin: Plugin) -> Extensions {
        let places = [Place::of(&plugin)];
        self.gather(Extensions::default(), vec![plugin], &places, &[])
    }

    fn gather(
        &self,
        mut out: Extensions,
        plugins: Vec<Plugin>,
        places: &[Place],
        reserved: &[&str],
    ) -> Extensions {
        let mut found = Vec::new();
        for (index, place) in places.iter().enumerate() {
            find(index, place, &mut found, &mut out);
        }
        read_all(&mut found);
        out.stamps.extend(found.iter().map(|found| (found.file.clone(), found.stamp)));
        let known =
            found.iter().filter_map(|found| Some((found.file.parent()?.into(), found.real_folder.clone()?)));
        out.real_folders.extend(known);
        let own = self.own_folders();
        let mut builder = Builder { config: self, places, own, out, seen: HashSet::new() };
        let mut skills = Vec::new();
        let mut agents = Vec::new();
        let mut styles: Vec<(usize, OutputStyle)> =
            built_in_styles().into_iter().map(|style| (0, style)).collect();
        // The strongest place first, so that a file reached twice counts there.
        for found in found.into_iter().rev() {
            let rank = places[found.place].rank;
            match found.kind {
                Thing::Agent => agents.extend(builder.agent(found).map(|agent| (rank, agent))),
                Thing::OutputStyle => styles.extend(builder.style(found).map(|style| (rank, style))),
                _ => skills.extend(builder.skill(found, reserved).map(|skill| (rank, skill))),
            }
        }
        let mut out = builder.out;
        // At one level a skill wins over a command.
        out.skills = settle(
            skills,
            |skill| &mut skill.entry,
            |skill| usize::from(!skill.is_command),
            &mut out.problems,
        );
        out.agents = settle(agents, |agent| &mut agent.entry, |_| 0, &mut out.problems);
        out.styles = settle(styles, |style| &mut style.entry, |_| 0, &mut out.problems);
        out.plugins = plugins;
        out.say_claimed_twice();
        out.count_parts();
        self.hold_changed(&mut out);
        self.say_missing_here(&mut out);
        out
    }

    /// Git leaves ignored folders out of a new worktree. They may also be gone on purpose, so this
    /// only says it.
    fn say_missing_here(&self, out: &mut Extensions) {
        let project = self.read_project();
        if project.main == project.root || !self.levels().project {
            return;
        }
        for hidden in [".blinkcode", ".agents", ".claude"] {
            for part in ["skills", "agents", "commands", "output-styles"] {
                let inside = Path::new(hidden).join(part);
                let main = project.main.join(&inside);
                if main.is_dir() && !files::is_there(&project.root.join(&inside)) {
                    let message = format!(
                        "The main folder has {} and this worktree doesn't. If Git ignores it, link it here.",
                        inside.display()
                    );
                    let origin = Origin { level: Level::Project, file: main, line: 0 };
                    out.problems.push(Problem { severity: Severity::Hint, origin, message });
                }
            }
        }
    }

    /// Folders whose files may be read without a question, because a skill or a plugin in them is on
    /// as the settings are now: the person's own, the company's, and those of installed plugins. The
    /// real folders, so a link inside one of them leads nowhere else.
    ///
    /// A project's skills aren't here. In the project they can be read anyway, and one that leads
    /// out of it stays a question.
    pub fn readable_folders(&self, found: &Extensions) -> Vec<PathBuf> {
        let on = |kind: Thing, name: &str| !matches!(self.switch(kind, name), Some((Switch::Off, _)));
        let plugins = found.plugins.iter().filter(|plugin| plugin.state.is_on());
        let plugins = plugins.filter(|plugin| on(Thing::Plugin, &plugin.id)).map(|plugin| &plugin.folder);
        let skills = found.skills.iter().filter(|skill| {
            let (entry, level) = (&skill.entry, skill.entry.origin.level);
            // Of a plugin's skill the whole plugin is here. A command has no folder of its own.
            let own = entry.plugin.is_none() && !level.is_project() && !skill.is_command;
            own && entry.state.is_on() && on(Thing::Skill, &entry.name)
        });
        let resolved = found.readable.get_or_init(|| self.resolved_folders(found));
        let folders = plugins.chain(skills.map(|skill| &skill.folder));
        let real = folders.filter_map(|folder| resolved.get(folder.as_os_str()));
        // As plain text: Windows compares paths part by part, which takes long for a thousand.
        let mut real: Vec<PathBuf> = real.cloned().collect();
        real.sort_unstable_by(|one, other| one.as_os_str().cmp(other.as_os_str()));
        real.dedup_by(|one, other| one.as_os_str() == other.as_os_str());
        real
    }

    /// Where the folders of plugins and skills really are, of those that may be read. What they are when
    /// they are first asked for counts for as long as these are used, wherever a command makes them lead.
    fn resolved_folders(&self, found: &Extensions) -> HashMap<OsString, PathBuf> {
        let plugins = found.plugins.iter().filter(|plugin| plugin.state.is_on()).map(|plugin| &plugin.folder);
        let skills = found.skills.iter().filter(|skill| {
            skill.entry.plugin.is_none() && !skill.entry.origin.level.is_project() && !skill.is_command
        });
        let folders: Vec<&PathBuf> = plugins.chain(skills.map(|skill| &skill.folder)).collect();
        // Asked once for all. On Windows threads that look up the same folder wait for each other.
        let paths = self.paths();
        let ours = [paths.home.as_ref(), Some(&paths.config), Some(&paths.data)].into_iter().flatten();
        let ours: Vec<PathBuf> = ours.filter_map(|place| files::canonical(place).ok()).collect();
        // Side by side, because each asks the disk several times and a start waits for all.
        let real = |folder: &PathBuf| match found.real_folders.get(folder.as_os_str()) {
            Some(known) => Some(known.clone()),
            None => files::canonical(folder).ok(),
        };
        let look = |folders: &[&PathBuf]| -> Vec<(OsString, PathBuf)> {
            let all =
                folders.iter().filter_map(|folder| Some((folder.as_os_str().to_owned(), real(folder)?)));
            all.filter(|(_, real)| is_harmless(real, &ours)).collect()
        };
        std::thread::scope(|scope| {
            let shares: Vec<_> =
                folders.chunks(share(folders.len())).map(|share| scope.spawn(|| look(share))).collect();
            // A folder whose look fell over isn't readable.
            shares.into_iter().filter_map(|share| share.join().ok()).flatten().collect()
        })
    }

    /// The real folders in which only the person puts things for us.
    fn own_folders(&self) -> Vec<PathBuf> {
        let paths = self.paths();
        let home = paths.home.iter().flat_map(|home| [home.join(".agents"), home.join(".claude")]);
        let own = home.chain([paths.config.clone()]);
        own.filter_map(|folder| files::canonical(&folder).ok()).collect()
    }

    /// The output style the settings name, or the standard one and why.
    pub fn output_style(&self, extensions: &Extensions) -> (Option<OutputStyle>, Option<String>) {
        let Some(name) =
            self.settings().output_style.as_deref().filter(|name| !name.eq_ignore_ascii_case("default"))
        else {
            return (None, None);
        };
        match extensions.output_style(name) {
            Some(style) if !style.text.trim().is_empty() => (Some(style.clone()), None),
            _ => (
                None,
                Some(format!("There is no output style `{}`, so the standard one is used.", clean(name))),
            ),
        }
    }

    fn places(&self, plugins: &[Plugin], touched: &[PathBuf]) -> Vec<Place> {
        let mut places = Vec::new();
        let claude = self.settings().claude_files != Some(false);
        let (paths, levels) = (self.paths(), self.levels());
        for plugin in plugins.iter().filter(|plugin| plugin.state.is_on()) {
            places.push(Place::of(plugin));
        }
        let mut add = |folder: PathBuf, level: Level, package: Option<&str>| {
            if !levels.has(level) {
                return;
            }
            let rank = places.len() + 1;
            places.push(Place {
                folder,
                level,
                plugin: None,
                hashes: Hashes::default(),
                approved: None,
                rank,
                package: package.map(str::to_owned),
                named: Named::default(),
            });
        };
        let hidden = |folder: &Path| {
            let claude = claude.then(|| folder.join(".claude"));
            claude.into_iter().chain([folder.join(".agents"), folder.join(".blinkcode")])
        };
        // A home folder can lie in the checkout of a pull request, whose author has no say here.
        let seen = |folder: PathBuf| self.view().map_or_else(|| folder.clone(), |view| view.seen(&folder));
        if let Some(home) = &paths.home {
            claude.then(|| add(seen(home.join(".claude")), Level::User, None));
            add(seen(home.join(".agents")), Level::User, None);
        }
        add(seen(paths.config.clone()), Level::User, None);
        let project = self.read_project();
        let folders = project.folders();
        // Whoever works in the home folder has their own files there, and none of a project.
        let persons = if self.view().is_none() { paths.persons() } else { Vec::new() };
        let level_in = |folder: &PathBuf| match persons.contains(folder) {
            true => Level::User,
            false => Level::Project,
        };
        for folder in &folders {
            hidden(folder).for_each(|hidden| add(hidden, level_in(folder), None));
        }
        for path in touched {
            let path = self.view().map_or_else(|| path.clone(), |view| view.seen(path));
            let path = crate::instructions::normal(&project.cwd.join(path));
            for folder in crate::project::folders_between(&project.root, path.parent().unwrap_or(&path)) {
                let inside = folder
                    .strip_prefix(&project.root)
                    .unwrap_or(&folder)
                    .to_string_lossy()
                    .replace('\\', "/");
                if !folders.contains(&folder) && !inside.split('/').any(crate::instructions::is_dependency) {
                    hidden(&folder).for_each(|hidden| add(hidden, level_in(&folder), Some(&inside)));
                }
            }
        }
        for folder in &paths.company {
            add(folder.clone(), Level::Company, None);
        }
        // Also when one of the two is reached through a link, as with the dotfiles of many people.
        let mut known = HashSet::new();
        places.retain(|place| {
            let real = files::canonical(&place.folder).unwrap_or_else(|_| place.folder.clone());
            known.insert((real, place.plugin.is_some()))
        });
        places
    }
}

/// Lists the files of one place.
fn find(index: usize, place: &Place, found: &mut Vec<Found>, out: &mut Extensions) {
    let mut look = |folder: PathBuf| {
        let stamp = Stamp::of(&folder);
        let there = stamp.is_some();
        out.stamps.push((folder.clone(), stamp));
        there.then_some(folder)
    };
    let new = |file: PathBuf, kind: Thing, name: String| Found {
        file,
        place: index,
        kind,
        is_a_guess: false,
        real_folder: None,
        name,
        text: Err(String::new()),
        real: PathBuf::new(),
        stamp: None,
    };
    let mut push = |new: Found| {
        if found.len() < MOST {
            found.push(new);
        }
    };
    // The usual folder, unless the manifest lists others in its place, and what it lists.
    let folders = |part: &str, kind: Thing| {
        let usual = (!place.named.instead.contains(&kind)).then(|| (place.folder.join(part), None));
        let more = place.named.places.iter().filter(move |(there, ..)| *there == kind);
        usual.into_iter().chain(more.map(|(_, path, name)| (path.clone(), name.clone())))
    };
    for (folder, _) in folders("skills", Thing::Skill) {
        let Some(folder) = look(folder) else { continue };
        if folder.join("SKILL.md").is_file() {
            // At the top of a plugin the folder is only a version of it.
            let name = match &place.plugin {
                Some((_, plugin)) if folder == place.folder => plugin.clone(),
                _ => folder.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            };
            push(new(folder.join("SKILL.md"), Thing::Skill, name));
            continue;
        }
        // Windows takes long to say where something really is, and there can be a thousand. What is no link lies where
        // the folder around it really is, under the name that the list gives it.
        let around = files::canonical(&folder).ok();
        let entries = std::fs::read_dir(&folder).into_iter().flatten().take(MOST).flatten();
        let mut skills: Vec<(String, Option<PathBuf>)> = entries
            .filter_map(|entry| {
                let is_link = entry.file_type().map_or(true, |kind| kind.is_symlink());
                let name = entry.file_name().into_string().ok()?;
                let real = around.as_ref().filter(|_| !is_link).map(|around| around.join(&name));
                Some((name, real))
            })
            .collect();
        skills.sort_unstable();
        for (name, real_folder) in skills.into_iter().filter(|(name, _)| !name.starts_with('.')) {
            // A folder without the file holds something else. The threads that read it look.
            let file = folder.join(&name).join("SKILL.md");
            push(Found { is_a_guess: true, real_folder, ..new(file, Thing::Skill, name) });
        }
    }
    for (part, kind) in
        [("commands", Thing::Command), ("agents", Thing::Agent), ("output-styles", Thing::OutputStyle)]
    {
        for (folder, given) in folders(part, kind) {
            let Some(folder) = look(folder) else { continue };
            let files = if folder.is_file() { vec![folder.clone()] } else { markdown_in(&folder, 6) };
            for file in files {
                let inside = file
                    .strip_prefix(folder.parent().filter(|_| folder == file).unwrap_or(&folder))
                    .unwrap_or(&file)
                    .with_extension("");
                let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy().into_owned()).collect();
                // `git/commit.md` is the command `git:commit`. Folders of agents only sort them.
                let name = match &given {
                    Some(given) => given.clone(),
                    None if kind == Thing::Command => parts.join(":"),
                    None => parts.last().cloned().unwrap_or_default(),
                };
                push(new(file, kind, name));
            }
        }
    }
}

/// How many of them one thread takes.
fn share(count: usize) -> usize {
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get()).min(8);
    count.div_ceil(threads).max(32)
}

/// Reads the tops of all files, side by side when there are many. Those that aren't there are left out.
fn read_all(found: &mut Vec<Found>) {
    let share = share(found.len());
    std::thread::scope(|scope| {
        let mut shares = found.chunks_mut(share);
        let own = shares.next();
        for part in shares {
            scope.spawn(|| part.iter_mut().for_each(read_top));
        }
        own.into_iter().flatten().for_each(read_top);
    });
    found.retain(|found| !found.is_a_guess);
}

fn read_top(found: &mut Found) {
    let mut is_link = true;
    if found.is_a_guess {
        let Some(link) = files::there_as_link(&found.file) else { return };
        (found.is_a_guess, is_link) = (false, link);
        if found.real_folder.is_none() {
            found.real_folder = found.file.parent().and_then(|folder| files::canonical(folder).ok());
        }
    }
    let name = found.file.file_name().filter(|_| !is_link);
    found.real = match found.real_folder.as_ref().zip(name) {
        Some((folder, name)) => folder.join(name),
        None => files::canonical(&found.file).unwrap_or_else(|_| found.file.clone()),
    };
    let whole = matches!(found.kind, Thing::Agent | Thing::OutputStyle);
    let content = files::read(&found.file, if whole { LARGEST } else { TOP });
    found.stamp = content.as_ref().map_or_else(|_| Stamp::of(&found.file), |content| Some(content.stamp));
    found.text = match content {
        Ok(content) if content.length > LARGEST => {
            Err(format!("It is {} KB. The limit is {} KB.", content.length / 1024, LARGEST / 1024))
        }
        Ok(content) => {
            let bytes = if content.is_cut() { text::cut(&content.bytes) } else { &content.bytes };
            text::decode(bytes).map(|(text, _)| text).map_err(|why| format!("It can't be read: {why}."))
        }
        Err(Unread::Missing) => Err("It is gone.".into()),
        Err(Unread::Unusable(why)) => Err(format!("It can't be read: {why}.")),
    };
}

struct Builder<'a> {
    config: &'a Config,
    places: &'a [Place],
    /// See [`Config::own_folders`].
    own: Vec<PathBuf>,
    out: Extensions,
    /// True paths, to load a file once that is found through a link too.
    seen: HashSet<(PathBuf, Thing)>,
}

/// What every definition has once its file was read.
struct Read<H> {
    entry: Entry,
    header: H,
    body: String,
    /// The true path of the file, with links followed.
    real: PathBuf,
}

impl Builder<'_> {
    fn problem(&mut self, origin: &Origin, severity: Severity, line: u32, message: String) {
        // The person heard of it when they installed the plugin, and can't change it.
        let severity = if origin.level == Level::Plugin { Severity::Hint } else { severity };
        self.out.problems.push(Problem { severity, origin: Origin { line, ..origin.clone() }, message });
    }

    /// A name nobody has in a list of tools, when it is almost one of ours.
    fn say_misspelled(&mut self, origin: &Origin, tools: &[String], is_limit: bool) {
        for (name, near) in tools.iter().filter_map(|tool| misspelled(tool)) {
            let so =
                if is_limit { format!("{near} stays allowed.") } else { format!("It doesn't get {near}.") };
            let message = format!("No tool is called `{name}`. Did you mean `{near}`? {so}");
            self.problem(origin, Severity::Warning, 0, message);
        }
        for (theirs, ours) in tools.iter().filter(|_| is_limit).filter_map(|tool| part_of(tool)) {
            let message = format!(
                "There is no tool `{theirs}` here, so this takes nothing away. `{ours}` does that work, among other things."
            );
            self.problem(origin, Severity::Warning, 0, message);
        }
    }

    fn read<H: Shaped + DeserializeOwned>(
        &mut self,
        found: Found,
        own_name: impl Fn(&H) -> Option<String>,
    ) -> Option<Read<H>> {
        let place = &self.places[found.place];
        let kind = found.kind;
        let origin = Origin { level: place.level, file: found.file.clone(), line: 0 };
        // Something else outside the project can be reached only by a link.
        let real = found.real;
        if self.seen.contains(&(real.clone(), found.kind)) {
            return None;
        }
        let text = match found.text {
            Ok(text) => text,
            Err(why) => {
                self.problem(&origin, Severity::Warning, 0, why);
                return None;
            }
        };
        let read = front::read(&text);
        if let Some(fault) = read.fault {
            self.problem(
                &origin,
                Severity::Warning,
                fault.line,
                format!("{} It is not loaded.", fault.message),
            );
            return None;
        }
        let node = read.node.unwrap_or_else(|| Node::new(Kind::Object(Vec::new())));
        let mut node = translated(node, kind);
        if let Some((line, why)) = misspelled_limit(&node, kind, fields_of(&H::SHAPE)) {
            self.problem(&origin, Severity::Warning, line, format!("{why} It is not loaded."));
            return None;
        }
        if let Some(line) = tools_of_a_skill(&mut node, kind) {
            let message = "`tools` has no effect in a skill. To take tools away, write `disallowed-tools`.";
            self.problem(&origin, Severity::Hint, line, message.into());
        }
        if let Some(line) = empty_tools(&node) {
            self.problem(&origin, Severity::Warning, line, "`tools:` has nothing behind it. Write `tools: []` for none, or take the line out for the usual ones. It is not loaded.".into());
            return None;
        }
        let mut check = Check::new(origin.clone(), None);
        check.loose = true;
        let node = check.object(node, fields_of(&H::SHAPE), "");
        let wrong = !names_tools(&node)
            || check
                .problems
                .iter()
                .any(|problem| problem.message.contains("should be") && problem.message.contains("ools`"));
        for problem in check.problems.drain(..) {
            self.problem(&origin, problem.severity, problem.origin.line, problem.message);
        }
        if wrong {
            self.problem(
                &origin,
                Severity::Warning,
                0,
                "Its list of tools can't be read, so it is not loaded.".into(),
            );
            return None;
        }
        let header: H = serde_json::from_value(node.to_value()).ok()?;
        let body = read.body.trim().to_owned();
        let mut name = own_name(&header).unwrap_or(found.name);
        if matches!(found.kind, Thing::Skill | Thing::Command) {
            // It is typed as one word.
            name = name.split_whitespace().collect::<Vec<_>>().join("-");
        }
        if let Err(why) = check_name(&name, found.kind) {
            self.problem(
                &origin,
                Severity::Warning,
                0,
                format!("The name `{}` can't be used: {why}. It is not loaded.", clean(&name)),
            );
            return None;
        }
        if looks_like_another(&name) {
            self.problem(
                &origin,
                Severity::Warning,
                0,
                format!("The name `{name}` mixes letters of two alphabets that look the same."),
            );
        }
        let place = &self.places[found.place];
        if let Some(package) = &place.package {
            name = format!("{package}:{name}");
        }
        if let Some((_, plugin)) = &place.plugin {
            name = format!("{plugin}:{name}");
        }
        let plugin = place.plugin.as_ref().map(|(id, _)| id.clone());
        let project = self.config.read_project();
        let inside = real.starts_with(&project.root) || real.starts_with(&project.main);
        let outside = place.level.is_project() && !inside;
        let state = self.state(&origin, found.kind, &name, plugin.as_deref(), outside, &real);
        // Something held back must not take the place of the same file found elsewhere.
        if state != State::Held {
            self.seen.insert((real.clone(), kind));
        }
        let entry = Entry { name, description: String::new(), origin, plugin, state, hides: Vec::new() };
        Some(Read { entry, header, body, real })
    }

    fn state(
        &mut self,
        origin: &Origin,
        kind: Thing,
        name: &str,
        plugin: Option<&str>,
        outside: bool,
        real: &Path,
    ) -> State {
        let customization = match kind {
            Thing::Agent => Some(Customization::Agents),
            Thing::Skill | Thing::Command => Some(Customization::Skills),
            _ => None,
        };
        let own = plugin.is_none() && !matches!(origin.level, Level::Company | Level::BuiltIn);
        if own && customization.is_some_and(|kind| !self.config.policy().may_customize(kind)) {
            return State::Refused("Your company allows only its own and those of plugins.".into());
        }
        if origin.level.is_project() && (outside || !self.config.trust().trusted) {
            let trust = self.config.trust();
            let key = format!("{}.{name}", kind.key());
            let node = Node::new(Kind::Text(real.to_string_lossy().into_owned()));
            let print = fingerprint(&key, &node);
            if !trust.has(&print) {
                let what = if outside {
                    format!("a link to {}, outside the project", real.display())
                } else {
                    origin.file.display().to_string()
                };
                self.out.held.push(HeldBack {
                    kind: kind.key().into(),
                    name: name.into(),
                    what,
                    origin: origin.clone(),
                    fingerprint: print,
                    ..HeldBack::default()
                });
                return State::Held;
            }
        }
        match self.config.switch(kind, name) {
            Some((Switch::On, _)) | None => State::On,
            Some((Switch::NameOnly, _)) => State::NameOnly,
            Some((Switch::PersonOnly, _)) => State::PersonOnly,
            Some((Switch::Off, by)) => State::Off(by),
        }
    }

    /// Rights and hooks that a project's file gives itself count only after a yes to them.
    fn may_have(&mut self, entry: &Entry, key: &str, what: &Value) -> bool {
        if !entry.origin.level.is_project()
            || what.as_array().is_some_and(Vec::is_empty)
            || what.as_object().is_some_and(|map| map.is_empty())
        {
            return true;
        }
        let name = format!("{} {key}", entry.name);
        let print = fingerprint(&name, &Node::new(Kind::Text(what.to_string())));
        if self.config.trust().has(&print) {
            return true;
        }
        let shown = match what {
            Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            other => other.to_string(),
        };
        let shown = clean(&shown);
        self.out.held.push(HeldBack {
            kind: "rights".into(),
            name,
            what: shown,
            origin: entry.origin.clone(),
            fingerprint: print,
            lines: lines_of_rights(key, what),
            ..HeldBack::default()
        });
        false
    }

    fn skill(&mut self, found: Found, reserved: &[&str]) -> Option<Skill> {
        let is_command = found.kind == Thing::Command;
        let kind = found.kind;
        let folder = found.file.parent().unwrap_or(Path::new("")).to_owned();
        let place_name = found.name.clone();
        let place = &self.places[found.place];
        let Read { mut entry, header, body, real } = self.read::<SkillHeader>(found, |_| None)?;
        if entry.plugin.is_none() && reserved.iter().any(|name| key_of(name) == key_of(&entry.name)) {
            let origin = entry.origin.clone();
            self.problem(
                &origin,
                Severity::Warning,
                0,
                format!(
                    "`/{}` comes with the program and can't be replaced. Give this one another name.",
                    entry.name
                ),
            );
            return None;
        }
        let called = header.name.filter(|name| kind == Thing::Skill && key_of(name) != key_of(&place_name));
        if let Some(name) = &called {
            let origin = entry.origin.clone();
            let both = match check_name(name, kind) {
                Ok(()) => "Both work.".to_owned(),
                Err(why) => format!("Only the folder's name works. The other one can't be typed: {why}."),
            };
            let message = format!("Its folder is `{place_name}` and its name `{}`. {both}", clean(name));
            self.problem(&origin, Severity::Hint, 0, message);
        }
        let called = called.filter(|name| check_name(name, kind).is_ok());
        entry.description = shown(header.description.unwrap_or_else(|| summary(&body)));
        let ours = |list: Vec<String>| rules(list).iter().map(|rule| with_our_name(rule)).collect::<Vec<_>>();
        let (allowed_tools, disallowed_tools) = (ours(header.allowed_tools), ours(header.disallowed_tools));
        self.say_misspelled(&entry.origin, &disallowed_tools, true);
        let allowed = serde_json::to_value(&allowed_tools).unwrap_or_default();
        let hooks = serde_json::to_value(&header.hooks).unwrap_or_default();
        // Another model or more thinking can cost the person more.
        let model = header.model.filter(|model| model != "inherit");
        let effort = header.effort.map(|effort| json!(effort).as_str().unwrap_or_default().to_owned());
        let costs: Vec<String> = [("model", model.clone()), ("effort", effort)]
            .into_iter()
            .filter_map(|(what, value)| Some(format!("{what} {}", value?)))
            .collect();
        let may_cost = self.may_have(&entry, "model", &json!(costs));
        let on = entry.state.is_on();
        let allowed_tools =
            if self.may_have(&entry, "allowed-tools", &allowed) && on { allowed_tools } else { Vec::new() };
        let approved = match (&place.plugin, entry.origin.level.is_project() && !allowed_tools.is_empty()) {
            (Some(_), _) => place.approved.as_ref().map(|all| {
                all.get(&place_in(&place.folder, &entry.origin.file)).cloned().unwrap_or_default()
            }),
            (None, true) => Some(allowed_tools.clone()),
            (None, false) => None,
        };
        let is_link = place.plugin.is_none()
            && entry.origin.level == Level::User
            && !self.own.iter().any(|own| real.starts_with(own));
        let links_to = is_link.then(|| real.parent().unwrap_or(&real).to_owned());
        let hooks = if self.may_have(&entry, "hooks", &hooks) && on {
            let plugin = place.plugin.as_ref().map(|(id, _)| (id.clone(), place.folder.clone()));
            let mut hooks = hooks_of(header.hooks, &entry);
            for hook in &mut hooks {
                (hook.plugin, hook.hashes) = (plugin.clone(), place.hashes.clone());
            }
            hooks
        } else {
            Vec::new()
        };
        let for_model = !header.disable_model_invocation && entry.state != State::PersonOnly;
        Some(Skill {
            is_command,
            folder,
            called,
            when_to_use: header.when_to_use.map(shown),
            argument_hint: header.argument_hint.map(shown),
            argument_names: rules(header.arguments),
            for_person: header.user_invocable != Some(false),
            for_model,
            allowed_tools,
            approved,
            disallowed_tools,
            links_to,
            model: model.filter(|_| may_cost),
            effort: header.effort.filter(|_| may_cost),
            fork: header.context.as_deref() == Some("fork"),
            agent: header.agent,
            background: header.background,
            paths: header.paths,
            shell: header.shell,
            hooks,
            entry,
        })
    }

    fn agent(&mut self, found: Found) -> Option<Agent> {
        let has_front = found
            .text
            .as_ref()
            .is_ok_and(|text| text.trim_start_matches('\u{feff}').trim_start().starts_with("---"));
        let Read { mut entry, header, body, .. } =
            self.read::<AgentHeader>(found, |header| header.name.clone())?;
        if body.is_empty() && header.description.is_none() || !has_front {
            let origin = entry.origin.clone();
            self.problem(
                &origin,
                Severity::Warning,
                0,
                "It has no front matter with a description, so it is not an agent.".into(),
            );
            return None;
        }
        entry.description = shown(header.description.clone().unwrap_or_else(|| summary(&body)));
        let on = entry.state.is_on();
        let hooks_value = serde_json::to_value(&header.hooks).unwrap_or_default();
        let hooks = if self.may_have(&entry, "hooks", &hooks_value) && on {
            hooks_of(header.hooks, &entry)
        } else {
            Vec::new()
        };
        let mut mcp_servers = servers_of(header.mcp_servers);
        let inline: Value = mcp_servers
            .iter()
            .filter_map(|(name, entry)| Some((name.clone(), serde_json::to_value(entry.as_ref()?).ok()?)))
            .collect::<serde_json::Map<_, _>>()
            .into();
        if !(self.may_have(&entry, "mcpServers", &inline) && on) {
            mcp_servers.retain(|_, entry| entry.is_none());
        }
        let opens = matches!(
            header.permission_mode,
            Some(
                blinkcode_protocol::PermissionMode::Bypass
                    | blinkcode_protocol::PermissionMode::Auto
                    | blinkcode_protocol::PermissionMode::AcceptEdits
            )
        );
        let mode = serde_json::to_value(header.permission_mode).unwrap_or_default();
        let permission_mode =
            header.permission_mode.filter(|_| !opens || self.may_have(&entry, "permissionMode", &mode) && on);
        let tools = header.tools.map(|tools| {
            let mut seen = HashSet::new();
            tools
                .iter()
                .map(|tool| with_our_name(tool))
                .filter(|tool| seen.insert(tool.clone()))
                .collect::<Vec<_>>()
        });
        let disallowed_tools: Vec<String> =
            header.disallowed_tools.iter().map(|tool| with_our_name(tool)).collect();
        self.say_misspelled(&entry.origin, &disallowed_tools, true);
        self.say_misspelled(&entry.origin, tools.as_deref().unwrap_or_default(), false);
        Some(Agent {
            tools,
            disallowed_tools,
            model: header.model.filter(|model| model != "inherit"),
            effort: header.effort,
            permission_mode,
            max_turns: header.max_turns,
            skills: header.skills,
            mcp_servers,
            hooks,
            memory: header
                .memory
                .map(|scope| if scope == "user" { MemoryScope::User } else { MemoryScope::Project }),
            worktree: header.isolation.as_deref() == Some("worktree"),
            background: header.background,
            omit_instructions: header.omit_instructions,
            color: header.color,
            initial_prompt: header.initial_prompt,
            prompt: text::show_hidden(&body).0,
            entry,
        })
    }

    fn style(&mut self, found: Found) -> Option<OutputStyle> {
        let Read { mut entry, header, body, .. } =
            self.read::<StyleHeader>(found, |header| header.name.clone())?;
        entry.description = shown(header.description.unwrap_or_else(|| summary(&body)));
        Some(OutputStyle {
            entry,
            keep_coding_instructions: header.keep_coding_instructions,
            text: text::show_hidden(&body).0,
        })
    }
}

/// `Read Bash(git add *)` is two rules, also without a comma: the open format writes them so.
fn rules(listed: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for text in listed {
        let (mut depth, mut rule) = (0i32, String::new());
        for letter in text.chars() {
            depth += i32::from(letter == '(') - i32::from(letter == ')');
            if letter.is_whitespace() && depth <= 0 {
                out.push(std::mem::take(&mut rule));
            } else {
                rule.push(letter);
            }
        }
        out.push(rule);
    }
    out.retain(|rule| !rule.is_empty());
    out
}

/// Keys that say which tools there are. Whoever writes one wants it to hold.
fn keys_for_tools(kind: Thing) -> &'static [&'static str] {
    match kind {
        Thing::Agent => &["tools", "disallowedTools"],
        Thing::Skill | Thing::Command => &["allowed-tools", "disallowed-tools"],
        _ => &[],
    }
}

/// A key without what people write in different ways: capitals, `-` and `_`.
fn bare(key: &str) -> String {
    key.chars().filter(|letter| !matches!(letter, '-' | '_')).flat_map(char::to_lowercase).collect()
}

/// Keys of other tools that mean the same.
fn translated(mut node: Node, kind: Thing) -> Node {
    if let Kind::Object(members) = &mut node.kind {
        for member in members {
            let bare = bare(&member.key);
            let ours = match bare.as_str() {
                "whentouse" => "when_to_use",
                "argumenthint" => "argument-hint",
                "disablemodelinvocation" => "disable-model-invocation",
                _ => match keys_for_tools(kind).iter().find(|key| self::bare(key) == bare) {
                    Some(key) => key,
                    None => continue,
                },
            };
            member.key = ours.into();
        }
    }
    node
}

/// A key that is almost one of those for tools, or there twice in two spellings. As an unknown field it
/// would be a limit that doesn't hold. One that [`Check`] reads as what is taken away does hold.
fn misspelled_limit(node: &Node, kind: Thing, fields: &[Field]) -> Option<(u32, String)> {
    let right = keys_for_tools(kind);
    let mut seen = HashSet::new();
    // The second could take the place of the first, and nobody would hear that a limit is gone.
    let mut twice = |key: &str, line| {
        (!seen.insert(key.to_owned())).then(|| (line, format!("`{key}` is here twice, in two spellings.")))
    };
    for member in node.members() {
        let key = member.key.as_str();
        if right.contains(&key) {
            if let Some(why) = twice(key, member.line) {
                return Some(why);
            }
            continue;
        }
        let written = bare(key);
        let meant = right.iter().find(|right| {
            let right = bare(right);
            // Short words are close to many others: `tool` is meant, and `roles` isn't.
            distance(&written, &right) <= if right.len() > 6 { 2 } else { 1 }
        });
        let meant = match (meant, kind) {
            (Some(meant), _) => meant,
            (None, _) if written.starts_with("disallow") => right.last()?,
            // The list of an agent has another name than that of a skill.
            (None, Thing::Agent) if written == "allowedtools" => &"tools",
            _ => continue,
        };
        let is_read = meant.starts_with("disallowed")
            && nearest(key, fields.iter().map(|field| field.key)) == Some(*meant);
        if is_read {
            if let Some(why) = twice(meant, member.line) {
                return Some(why);
            }
            continue;
        }
        return Some((member.line, format!("`{}` isn't a field here. Write `{meant}`.", clean(key))));
    }
    None
}

/// Whether the lists of tools hold names, or rules that begin with one. `disallowedTools: [Bash` without
/// its end is text in other places, and here it would be a limit that nobody hears of.
fn names_tools(node: &Node) -> bool {
    let is_name = |item: &Node| match &item.kind {
        Kind::Text(text) => {
            let name = text.split('(').next().unwrap_or_default().trim();
            !name.is_empty()
                && name.chars().all(|letter| letter.is_alphanumeric() || "_-*:./ ".contains(letter))
        }
        _ => true,
    };
    ["tools", "allowed-tools", "disallowed-tools", "disallowedTools"].iter().all(|key| {
        let list = node.get(key).map(|list| &list.kind);
        !matches!(list, Some(Kind::List(items)) if !items.iter().all(is_name))
    })
}

/// Takes the field out that only an agent has, and gives its line.
fn tools_of_a_skill(node: &mut Node, kind: Thing) -> Option<u32> {
    let Kind::Object(members) = &mut node.kind else { return None };
    let at = members.iter().position(|member| kind != Thing::Agent && bare(&member.key) == "tools")?;
    Some(members.remove(at).line)
}

/// `tools:` with nothing behind it could mean none or all, so it means neither.
fn empty_tools(node: &Node) -> Option<u32> {
    let line = |member: &&crate::jsonc::Member| {
        matches!(member.key.as_str(), "tools") && member.value.kind == Kind::Null
    };
    node.members().iter().find(line).map(|member| member.line)
}

/// The command lines in the hooks and servers of a skill or agent.
fn lines_of_rights(key: &str, what: &Value) -> Vec<Line> {
    match key {
        "hooks" => {
            let groups: BTreeMap<String, Vec<HookGroup>> =
                serde_json::from_value(what.clone()).unwrap_or_default();
            groups.values().flatten().flat_map(|group| &group.hooks).flat_map(lines_of_hook).collect()
        }
        "mcpServers" => {
            let servers: BTreeMap<String, McpEntry> =
                serde_json::from_value(what.clone()).unwrap_or_default();
            servers.values().flat_map(lines_of_server).collect()
        }
        _ => Vec::new(),
    }
}

fn hooks_of(groups: BTreeMap<String, Vec<HookGroup>>, entry: &Entry) -> Vec<Hook> {
    let mut hooks = Vec::new();
    for (event, groups) in groups {
        for group in groups {
            hooks.extend(group.hooks.into_iter().map(|handler| Hook {
                event: event.clone(),
                matcher: group.matcher.clone(),
                handler,
                origin: entry.origin.clone(),
                ..Hook::default()
            }));
        }
    }
    hooks
}

/// `[github, {db: {command: x}}]`, or an object with the servers.
fn servers_of(value: Option<Value>) -> BTreeMap<String, Option<McpEntry>> {
    let read = |(name, entry): (String, Value)| {
        let mut entry = entry;
        words_to_numbers(&mut entry);
        (name, serde_json::from_value(entry).ok())
    };
    match value {
        Some(Value::String(names)) => names
            .split(',')
            .map(|name| (name.trim().to_owned(), None))
            .filter(|(name, _)| !name.is_empty())
            .collect(),
        Some(Value::Object(servers)) => servers.into_iter().map(read).collect(),
        Some(Value::Array(items)) => items
            .into_iter()
            .flat_map(|item| match item {
                Value::String(name) => vec![(name, None)],
                Value::Object(servers) => servers.into_iter().map(read).collect(),
                _ => Vec::new(),
            })
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// Front matter holds text only; these three fields hold something else.
fn words_to_numbers(entry: &mut Value) {
    for key in ["timeout", "startupTimeout", "alwaysLoad"] {
        if let Some(value) = entry.get_mut(key)
            && let Some(parsed) = value.as_str().and_then(|text| text.parse::<Value>().ok())
        {
            *value = parsed;
        }
    }
}

fn check_name(name: &str, kind: Thing) -> Result<(), &'static str> {
    if name.trim().is_empty() {
        return Err("it is empty");
    }
    if name.chars().count() > LONGEST_NAME {
        return Err("it is longer than 64 letters");
    }
    if name.contains(['/', '\\', '\0']) || name.split(':').any(|part| matches!(part, "" | "." | "..")) {
        return Err("it is a path");
    }
    if name.contains(':') && kind != Thing::Command {
        return Err("a colon stands between a plugin and a name");
    }
    if name.starts_with('-') {
        return Err("it starts with a dash");
    }
    if kind != Thing::OutputStyle && name.contains(char::is_whitespace) {
        return Err("it has a space, and could not be typed. Use a dash");
    }
    if name.chars().any(|letter| is_hidden(letter) || letter == '*') {
        return Err("it has a sign that can't be typed");
    }
    Ok(())
}

/// `rеview` with a Cyrillic letter looks like `review` and is another name.
fn looks_like_another(name: &str) -> bool {
    let latin = name.chars().any(|letter| letter.is_ascii_alphabetic());
    let other = name.chars().any(|letter| matches!(letter, '\u{370}'..='\u{3ff}' | '\u{400}'..='\u{52f}'));
    latin && other
}

/// The first line of the text, for a file without a description.
fn summary(body: &str) -> String {
    let line = body
        .lines()
        .map(|line| line.trim_start_matches('#').trim())
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    line.chars().take(200).collect()
}

fn shown(text: String) -> String {
    text::show_hidden(&text).0
}

/// Puts the ones with the same name in order: the first counts, and knows whom it hides.
fn settle<T>(
    all: Vec<(usize, T)>,
    entry: impl Fn(&mut T) -> &mut Entry,
    first: impl Fn(&T) -> usize,
    problems: &mut Vec<Problem>,
) -> Vec<T> {
    let mut named: BTreeMap<String, Vec<(usize, T)>> = BTreeMap::new();
    for (rank, mut item) in all {
        let key = key_of(&entry(&mut item).name);
        named.entry(key).or_default().push((rank, item));
    }
    let mut out = Vec::with_capacity(named.len());
    for mut same in named.into_values() {
        // What is held back or off can't hide what works.
        same.sort_by_cached_key(|(rank, item)| (*rank, first(item)));
        same.reverse();
        let usable = same
            .iter_mut()
            .position(|(_, item)| !matches!(entry(item).state, State::Held | State::Refused(_)));
        let (rank, mut best) = same.remove(usable.unwrap_or(0));
        for (other_rank, mut other) in same {
            let hidden = entry(&mut other).origin.clone();
            let best = entry(&mut best);
            if other_rank == rank && rank > 0 {
                let message = format!(
                    "`{}` is here twice; the other one is {}. This one counts.",
                    best.name,
                    hidden.file.display()
                );
                problems.push(Problem { severity: Severity::Warning, origin: best.origin.clone(), message });
            }
            best.hides.push(hidden);
        }
        out.push(best);
    }
    out
}

fn built_in_styles() -> Vec<OutputStyle> {
    let style = |name: &str, description: &str, text: &str| OutputStyle {
        entry: Entry { name: name.into(), description: description.into(), ..Entry::default() },
        keep_coding_instructions: true,
        text: text.into(),
    };
    vec![
        style(
            "concise",
            "The result first, in few words",
            "Write as little as the person needs. Say the result in the first sentence. Leave out what you are about to do, what you just did, and any closing summary. Keep errors, risks and questions complete.",
        ),
        style(
            "explanatory",
            "Explains the choices in the code along the way",
            "Teach while you work. Before and after you write code, explain in two or three short points why it is done this way in this project: the pattern it follows, the choice you made, what would break otherwise. Speak about this code and not about programming in general.",
        ),
        style(
            "learning",
            "Leaves small, interesting parts for you to write",
            "Help the person learn by doing. When a part of the work holds a real decision and takes five to ten lines, prepare everything around it, mark the place with `TODO(you)`, say what it must do and what to weigh, and ask the person to write it. Then wait, and review what they wrote. Write routine code yourself.",
        ),
        style(
            "proactive",
            "Acts on sensible guesses and asks less",
            "Go ahead without asking when a sensible person would guess the same. State a guess in one line and go on. Ask only when a wrong guess would lose work, cost money or be hard to undo.",
        ),
    ]
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "only tests use this")]
mod tests {
    use std::{fs, sync::atomic::Ordering};

    use super::*;
    use crate::{Options, Paths};

    /// Every start waits for it, and on Windows each takes long.
    #[test]
    fn many_skills_ask_for_no_more_real_paths_than_few() {
        let asked = |skills: usize| {
            let folder = tempfile::tempdir().unwrap();
            let at = |name: &str| folder.path().join(name);
            for number in 0..skills {
                let skill = at(&format!("home/.claude/skills/skill-{number}"));
                fs::create_dir_all(&skill).unwrap();
                fs::write(skill.join("SKILL.md"), "---\ndescription: x\n---\nDo it.").unwrap();
            }
            fs::create_dir(at("project")).unwrap();
            let (company, managed) = (Vec::new(), Vec::new());
            let paths =
                Paths { config: at("config"), data: at("data"), home: Some(at("home")), company, managed };
            let config = Config::load(Options::new(paths, at("project"))).unwrap();
            let before = files::REAL_PATHS.load(Ordering::Relaxed);
            let found = config.find_extensions(&[]);
            assert_eq!(config.readable_folders(&found).len(), skills);
            files::REAL_PATHS.load(Ordering::Relaxed) - before
        };
        assert_eq!(asked(150), asked(5));
    }
}
