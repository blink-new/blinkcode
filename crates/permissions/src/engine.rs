//! The decision.

mod online;
mod whole;

use online::Permitted;
pub use online::{Busy, Listener, Listeners, Opens, Variables};

use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    ffi::{OsStr, OsString},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_config::{Behavior, Config, Level, Origin, has_secret};
use blinkcode_protocol::{Access, AnsweredBy, McpName, PermissionMode, ScriptSum};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization as _;

use crate::{
    Made, Places, RuleSet, ShellParser, compose,
    deeds::{self, Deed, Facts, host},
    facts::{CommandFacts, Word},
    folders::{Folders, Mark, Most, Wanted, fewer},
    glob::{HostPattern, Pattern, ReadyPattern},
    ignored,
    judge::{
        Effect, FileUse, GOES_ONLINE, Judged, Via, Where, judge, runs_anything, shown_word, starts_anything,
        tool_of_a_package,
    },
    made::clock,
    paths::{self, Device, Guard, Names, Spot, in_small_letters},
    rules::{
        Applies, CommandRule, Covers, NotTaken, ReadyPath, Rule, Unchanged, file_name, has_value, name_in,
        names_of_agent, new_rule, while_unchanged,
    },
    starts::starts,
    sums,
    syntax::Unreadable,
    table::{Starts, Way, table},
    ways::{self, Outside, listed},
    windows,
};

/// A tool call, before it runs.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub tool: &'a str,
    pub input: &'a Value,
    /// What the tool says it needs.
    pub access: &'a Access,
    pub mode: PermissionMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    Allow,
    Ask,
    Deny,
}

/// The answer, with everything a question on the screen needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    pub action: Action,
    /// For a person: why. A refusal is told to the model too.
    pub reason: String,
    /// The rule that decided. Its `origin` is the file and line.
    pub rule: Option<Rule>,
    /// Where a command runs, now or after a yes. Nothing else has one.
    pub hold: Option<Hold>,
    /// What "don't ask again" would add. It allows exactly this call, or it isn't offered.
    pub offer: Option<Offer>,
    /// It can destroy a lot, so a yes should take more than one careless key.
    pub destructive: bool,
    /// Who may say yes to a question, at the least.
    pub answered_by: AnsweredBy,
    /// Only the mode asks: no rule does, and nothing about the call itself.
    pub by_mode: bool,
    /// What it does, for a judge that answers in the place of the person. Only for a question in
    /// the mode `auto`.
    pub facts: Option<Facts>,
}

/// What holds a command when it runs. The program makes the `Confinement` from it, together with
/// the mode, the folders and [`PermissionEngine::refused_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hold {
    Sandbox {
        /// Files it may write besides, because they are what the question was about. One that is
        /// a protected place opens that place alone.
        also_writable: Vec<PathBuf>,
        /// Hosts and ports it may reach.
        opens: Opens,
    },
    /// Nothing holds it: a person, a rule of theirs or `bypass` said yes to that, or there is no
    /// sandbox on this computer.
    Outside,
}

impl Hold {
    /// In the sandbox, with nothing opened besides.
    pub fn sandbox() -> Self {
        Self::Sandbox { also_writable: Vec::new(), opens: Opens::default() }
    }
}

/// A rule for "don't ask again".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// As it is written to the settings.
    pub rule: String,
    /// What it allows, to go on after "Yes, and don't ask again for": `commands that start with
    /// cargo test`.
    pub covers: String,
}

/// Which language commands are written in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Shell {
    /// Bash, Zsh or `sh`.
    #[default]
    Posix,
    PowerShell,
    Cmd,
}

/// What the sandbox of this computer can hold, and what the person wants of it.
#[derive(Debug, Clone)]
pub struct Sandbox {
    /// It is switched on, and this computer can enforce it.
    pub works: bool,
    /// Run nothing when it doesn't work, and nothing outside it.
    pub required: bool,
    /// What it holds needs no question. Off, only `auto` relies on it.
    pub auto_allow: bool,
    /// A command may run outside it, after a yes.
    pub may_leave: bool,
    /// Without that, those of `excluded` still may.
    pub excluded_may: bool,
    /// The company says so, and nobody here can change it.
    pub by_company: bool,
    /// Commands always run outside it, as in rules: `docker` or `npm run dev:*`.
    pub excluded: Vec<String>,
    /// More folders to write to.
    pub writable: Vec<PathBuf>,
    /// Hosts that every command may reach and that none may, as [`Opens::hosts`] names them.
    pub allowed_hosts: Vec<String>,
    pub denied_hosts: Vec<String>,
    /// What becomes of a host that nobody has allowed for every command.
    pub other_hosts: OtherHosts,
}

/// Hosts that aren't allowed for every command.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OtherHosts {
    /// A yes can open one, and full access opens all.
    #[default]
    Asked,
    /// Nobody opens one: `sandbox.network.onlyAllowed`.
    Refused,
    /// Nobody does, and only what the company allows is allowed: `sandbox.network.onlyCompany`.
    RefusedByCompany,
}

impl OtherHosts {
    pub(crate) fn from_config(config: &Config) -> Self {
        let network = &config.settings().sandbox.network;
        match (network.only_company, network.only_allowed) {
            (true, _) => Self::RefusedByCompany,
            (false, true) => Self::Refused,
            (false, false) => Self::Asked,
        }
    }
}

impl Default for Sandbox {
    fn default() -> Self {
        Self {
            works: false,
            required: false,
            auto_allow: true,
            may_leave: true,
            excluded_may: false,
            by_company: false,
            excluded: Vec::new(),
            writable: Vec::new(),
            allowed_hosts: Vec::new(),
            denied_hosts: Vec::new(),
            other_hosts: OtherHosts::Asked,
        }
    }
}

impl Sandbox {
    /// `can_confine`: whether this computer can enforce it.
    pub fn from_config(config: &Config, can_confine: bool) -> Self {
        let settings = &config.settings().sandbox;
        let root = &config.project().root;
        let nothing_may = settings.allow_unconfined == Some(false) || settings.required;
        let of_company = |key: &str, closed: bool| {
            let found = config.explain_at(&["sandbox", key]);
            config.policy().sandbox_required()
                || found
                    .iter()
                    .any(|one| one.origin.level == Level::Company && one.value.as_bool() == Some(closed))
        };
        // Whoever lets nothing leave it, or whose settings can't be read, can't switch it off.
        let is_on = settings.enabled.unwrap_or(true) || nothing_may || config.cautious();
        Self {
            works: can_confine && is_on,
            required: settings.required,
            auto_allow: settings.auto_allow.unwrap_or(true),
            may_leave: !nothing_may && !settings.only_excluded_leave,
            excluded_may: !nothing_may,
            by_company: of_company("allowUnconfined", false) || of_company("required", true),
            excluded: settings.excluded_commands.clone(),
            writable: settings.writable.iter().map(|text| config.paths().resolve(root, text)).collect(),
            allowed_hosts: [online::domains(&open_hosts(config)), hosts_of_pages(config)].concat(),
            denied_hosts: online::domains(&settings.network.denied_domains),
            other_hosts: OtherHosts::from_config(config),
        }
    }
}

/// The hosts of `sandbox.network.allowedDomains`. Only the person and the company open one for every command: a
/// project that somebody trusts may still change with the next `git pull`, and a plugin with its next version.
pub fn open_hosts(config: &Config) -> Vec<String> {
    let path = ["sandbox", "network", "allowedDomains"];
    let only_company = OtherHosts::from_config(config) == OtherHosts::RefusedByCompany;
    let found = config.explain_at(&path).into_iter();
    let own = found.filter(|found| opens_hosts(found.origin.level, only_company));
    let own: Vec<String> = own
        .flat_map(|found| found.value.as_array().cloned().unwrap_or_default())
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect();
    let counts = config.settings().sandbox.network.allowed_domains.iter();
    counts.filter(|name| own.contains(name)).cloned().collect()
}

/// Whether a file of this level can open a host for every command.
fn opens_hosts(level: Level, only_company: bool) -> bool {
    level == Level::Company
        || !only_company && matches!(level, Level::User | Level::Environment | Level::CommandLine)
}

/// The hosts whose pages the person or the company allows with `WebFetch(domain:…)`. As in Claude Code such a rule opens
/// them for commands, too. One in a file of a project is for the tool alone.
fn hosts_of_pages(config: &Config) -> Vec<String> {
    rules_for_pages(config)
        .into_iter()
        .filter(|(_, is_own)| *is_own)
        .filter_map(|(rule, _)| page(&rule))
        .collect()
}

/// The permissions for pages of certain hosts, each with whether it is the person's or the company's.
fn rules_for_pages(config: &Config) -> Vec<(Rule, bool)> {
    let only_company = OtherHosts::from_config(config) == OtherHosts::RefusedByCompany;
    let found = config.explain_at(&["permissions", "allow"]).into_iter();
    let own: Vec<String> = found
        .filter(|found| opens_hosts(found.origin.level, only_company))
        .flat_map(|found| found.value.as_array().cloned().unwrap_or_default())
        .filter_map(|text| text.as_str().map(|text| text.trim().to_owned()))
        .collect();
    let rules = RuleSet::from_config(config).rules.into_iter();
    let for_pages = rules.filter(|rule| rule.behavior == Behavior::Allow && is_for_pages(rule));
    for_pages.map(|rule| (own.contains(&rule.text), rule)).map(|(is_own, rule)| (rule, is_own)).collect()
}

fn is_for_pages(rule: &Rule) -> bool {
    matches!(&rule.covers, Covers::Site { tool, .. } if tool == "WebFetch")
}

/// The host of such a rule as the sandbox names it: alone, or with all below it. None for a star elsewhere, which no
/// list of hosts can say.
fn page(rule: &Rule) -> Option<String> {
    let Covers::Site { host, .. } = &rule.covers else { return None };
    let has_star = |text: &str| HostPattern(text.to_owned()).has_wildcard();
    let text = host.0.as_str();
    let is_plain = text == "*" || !has_star(text.strip_prefix("*.").unwrap_or(text));
    is_plain.then(|| text.trim_matches(['[', ']']).to_owned())
}

/// Rules for pages that open no host for commands, in sentences for `doctor`: one for each file of the project.
pub fn only_for_pages(config: &Config) -> Vec<String> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut told = Vec::new();
    for (rule, is_own) in rules_for_pages(config) {
        let (text, origin) = (&rule.text, &rule.origin);
        if is_own && page(&rule).is_none() {
            told.push(format!(
                "{origin}: `{text}` is for WebFetch alone, and opens no host for commands. A name such as `example.com` \
                 or `*.example.com` opens both."
            ));
        } else if origin.level.is_project() && !is_own && !files.contains(&origin.file) {
            files.push(origin.file.clone());
            told.push(format!(
                "{origin}: a rule for pages in a file of the project, such as `{text}`, is for WebFetch alone. Commands \
                 reach that host with the same rule in your own settings."
            ));
        }
    }
    told
}

/// The hosts that a rule refuses to every command, also one that refuses their pages. The sandbox has to know them: a
/// script can name one where nobody sees it before it runs.
pub fn refused_hosts(config: &Config) -> Vec<String> {
    let rules = RuleSet::from_config(config).rules.into_iter().filter(|rule| rule.behavior == Behavior::Deny);
    let hosts = rules.map(|rule| match &rule.covers {
        Covers::Hosts(names) => names.clone(),
        _ if is_for_pages(&rule) => page(&rule).into_iter().collect(),
        _ => Vec::new(),
    });
    hosts.flatten().collect()
}

/// Rules, folders and the sandbox, ready to decide.
#[derive(Debug, Clone)]
pub struct PermissionEngine {
    /// Patterns for what no command changes.
    kept: Vec<Ready>,
    rules: Vec<Ready>,
    careful: bool,
    company_is_careful: bool,
    /// Full access removes a critical path without a question.
    skips_critical: bool,
    places: Places,
    sandbox: Sandbox,
    excluded: Vec<CommandRule>,
    shell: Shell,
    /// The folders that were looked through for files that nobody may read, and for those that nobody may change. Each
    /// remembers what it found, so they are two.
    folders: [Arc<Mutex<Folders>>; 2],
    /// The same for files with keys.
    with_keys: Arc<Mutex<Folders>>,
    /// What was made of it the last time. It is asked for before every command, and nearly always the same.
    last: [Arc<Mutex<(Looked, RefusedFiles)>>; 2],
    /// What nobody may read of what each repository has, by the folder it begins in.
    in_git: Arc<Mutex<HashMap<PathBuf, InIndex>>>,
    /// What commands of this session made for a while.
    made: Arc<Made>,
    listeners: Listeners,
    busy: Busy,
    variables: Variables,
    /// All names of the skill that each name means.
    skills: Arc<BTreeMap<String, Vec<String>>>,
}

/// A rule with the folders it speaks of.
#[derive(Debug, Clone)]
struct Ready {
    rule: Rule,
    path: Option<ReadyPath>,
    /// It was given for this project or this session, not for all projects.
    here: bool,
    /// It lets anything run, or any file be changed.
    broad: bool,
    /// A permission to change files that whoever wrote the project can have brought.
    is_of_project: bool,
}

impl Ready {
    fn new(rule: Rule, places: &Places) -> Self {
        let broad = is_broad(&rule) || opens_every_folder(&rule, places);
        Self { broad, ..Self::unweighed(rule, places) }
    }

    fn unweighed(rule: Rule, places: &Places) -> Self {
        let path = match &rule.covers {
            Covers::File { path, .. } => Some(path.ready(rule.behavior, &rule.origin, places)),
            _ => None,
        };
        // Git is asked about no other.
        let allows_changes =
            rule.behavior == Behavior::Allow && matches!(rule.covers, Covers::File { changes: true, .. });
        let is_of_project = allows_changes && rule.origin.is_of_project();
        Self { here: rule.origin.level > Level::User, broad: false, is_of_project, rule, path }
    }

    fn given_here(rule: Rule, places: &Places) -> Self {
        Self { here: true, ..Self::new(rule, places) }
    }

    /// When several decide the same, the company's is named first. One of the project comes last, because it opens less
    /// than the same one of the person.
    fn place(&self) -> (bool, bool) {
        let level = self.rule.origin.level;
        (level != Level::Company, level.is_project())
    }
}

/// The tools that change files by their names.
const CHANGE_FILES: [&str; 5] = ["Edit", "Write", "MultiEdit", "NotebookEdit", "apply_patch"];

/// Whether with this permission alone a file can be changed in a folder that it doesn't name, of the disk or of the
/// person: then also where programs lie that others start.
fn opens_every_folder(rule: &Rule, places: &Places) -> bool {
    const NOBODY_NAMES: &str = "a-folder-that-no-rule-names/x";
    let may_change = matches!(rule.covers, Covers::File { changes: true, .. } | Covers::Tool(_));
    if rule.behavior != Behavior::Allow || !may_change {
        return false;
    }
    let (engine, ready) =
        (PermissionEngine::new(RuleSet::new(), places.clone()), Ready::unweighed(rule.clone(), places));
    // With a rule to try, nothing is offered. An offer would be weighed here again.
    let view = engine.view(Some(&ready));
    let disk = PathBuf::from(if cfg!(windows) { r"C:\" } else { "/" });
    let folders = places.home.iter().chain([&disk]);
    folders.map(|folder| Access::Write { paths: vec![folder.join(NOBODY_NAMES)] }).any(|access| {
        CHANGE_FILES.iter().any(|tool| {
            let call = Call { tool, input: &Value::Null, access: &access, mode: PermissionMode::Default };
            view.answer(&call).action == Action::Allow
        })
    })
}

/// `Bash`, `Bash(python3 *)`: whoever has this needs no other permission. `Bash(python3 x.py)`
/// names what runs.
fn is_broad(rule: &Rule) -> bool {
    let command = match &rule.covers {
        Covers::Command(command) => command,
        // Every host is as much as no question about any.
        Covers::Hosts(names) => return names.iter().any(|name| name == "*"),
        _ => return false,
    };
    let starts = |name: &String| starts_anything(name.rsplit('/').next().unwrap_or(name));
    rule.behavior == Behavior::Allow
        && (command.everything
            || (command.more || command.pattern.is_some())
                && (command.words.first().is_none_or(starts) || runs_anything(&command.words)))
}

/// What came out for one part of a call.
#[derive(Debug, Clone)]
struct Finding {
    level: Answer,
    why: String,
    rule: Option<Rule>,
    destructive: bool,
    answered_by: AnsweredBy,
    by_mode: bool,
    /// It is asked in full access too. What isn't, can't be: see [`View::ends`].
    stays: bool,
    /// What a judge reads in the place of `why`: without a reason in the agent's words, and of a line only its first
    /// part that needs a yes. It knows the others by what they do.
    for_judge: Option<Cow<'static, str>>,
    /// The file it is about, for the rule that is offered.
    file: Option<FileUse>,
    /// The hosts and ports it is about, for the same.
    opens: Opens,
    /// A rule is there for it and isn't enough: which one, and what allows it.
    help: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Answer {
    Fine,
    Ask,
    Deny,
}

impl Finding {
    fn new(level: Answer, why: impl Into<String>) -> Self {
        Self {
            level,
            why: why.into(),
            rule: None,
            destructive: false,
            answered_by: AnsweredBy::Judge,
            by_mode: false,
            stays: false,
            for_judge: None,
            file: None,
            opens: Opens::default(),
            help: None,
        }
    }

    fn that_stays(self, stays: bool) -> Self {
        Self { stays, ..self }
    }

    fn at_least(self, answered_by: AnsweredBy) -> Self {
        Self { answered_by: self.answered_by.max(answered_by), ..self }
    }

    /// Two that weigh the same. The first one is told, unless only the mode asks there: that everybody knows, and what
    /// else asks has to be read. A yes is one to both: whoever answers has to be good enough for both, and it keeps
    /// what each of them destroys and opens.
    fn beside(self, other: Self) -> Self {
        let (first, second) = (self.answered_by, other.answered_by);
        let destructive = self.destructive || other.destructive;
        let stays = self.stays || other.stays;
        let mut opens = self.opens.clone();
        opens.join(&other.opens);
        let told = if self.by_mode && !other.by_mode { other } else { self };
        Self { destructive, stays, opens, ..told }.at_least(first).at_least(second)
    }

    fn by(level: Answer, why: impl Into<String>, rule: &Rule) -> Self {
        Self { rule: Some(rule.clone()), ..Self::new(level, why) }
    }

    fn about(self, file: &FileUse) -> Self {
        Self { file: Some(file.clone()), ..self }
    }
}

impl PermissionEngine {
    pub fn new(rules: RuleSet, places: Places) -> Self {
        let (careful, company_is_careful) = (rules.careful(), rules.company_is_careful());
        let kept = rules.kept.into_iter().map(|rule| Ready::unweighed(rule, &places)).collect();
        let mut ready: Vec<Ready> = rules.rules.into_iter().map(|rule| Ready::new(rule, &places)).collect();
        ready.sort_by_key(Ready::place);
        Self {
            kept,
            rules: ready,
            careful,
            company_is_careful,
            skips_critical: false,
            places,
            sandbox: Sandbox::default(),
            excluded: Vec::new(),
            shell: Shell::default(),
            folders: Default::default(),
            with_keys: Arc::default(),
            last: Default::default(),
            in_git: Default::default(),
            made: Arc::default(),
            listeners: Listeners::default(),
            busy: Busy::default(),
            variables: Variables::default(),
            skills: Arc::default(),
        }
    }

    /// Who listens on a port of this computer, for a command that goes there.
    #[must_use]
    pub fn with_listeners(self, listeners: Listeners) -> Self {
        Self { listeners, ..self }
    }

    #[must_use]
    pub fn with_busy(self, busy: Busy) -> Self {
        Self { busy, ..self }
    }

    #[must_use]
    pub fn with_variables(self, variables: Variables) -> Self {
        Self { variables, ..self }
    }

    /// The same one for each engine of a session, so that nothing is forgotten with new settings.
    #[must_use]
    pub fn with_made(self, made: Arc<Made>) -> Self {
        Self { made, ..self }
    }

    /// A command that was allowed starts now. What it makes for a while it may delete again.
    pub fn begins(&self, line: &str, cwd: &Path) {
        let names_one = |temp: &PathBuf| line.contains(&*temp.to_string_lossy());
        if !line.contains("tmp") && !self.places.temps().iter().any(names_one) {
            return;
        }
        let Ok(facts) = ShellParser.parse(line, &paths::real(cwd), &self.places) else { return };
        let judged = judge(&facts, &self.places);
        let of_each = judged.iter().filter(|part| part.effect != Effect::Harmless);
        let named =
            of_each.flat_map(|part| &part.files).filter(|file| file.writes || file.via == Via::Perhaps);
        let places = named.filter_map(|file| match &file.place {
            Where::At(spots) => Some(spots.iter().map(|spot| spot.real.clone())),
            _ => None,
        });
        // `mkdir -p` makes the folders above it too.
        let in_temp = |place: &PathBuf| self.places.in_temp(place);
        let places: Vec<PathBuf> = places
            .flatten()
            .flat_map(|place| {
                place.ancestors().map(Path::to_path_buf).take_while(in_temp).collect::<Vec<_>>()
            })
            .collect();
        if !places.is_empty() {
            self.made.begins(places, clock());
        }
    }

    /// Somebody switched off the last question of ours in full access.
    #[must_use]
    pub fn skipping_critical_paths(self) -> Self {
        Self { skips_critical: true, ..self }
    }

    /// Where a command may make something: the places that it names, and the folders that it runs in.
    pub fn may_make(&self, line: &str, cwd: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let Ok(facts) = ShellParser.parse(line, &paths::real(cwd), &self.places) else {
            return (Vec::new(), vec![paths::real(cwd)]);
        };
        let judged = judge(&facts, &self.places);
        let of_each = || judged.iter().filter(|part| part.effect != Effect::Harmless);
        let files = of_each().flat_map(|part| &part.files);
        let named = files.filter(|file| file.writes || file.via == Via::Perhaps);
        let spots =
            named.filter_map(|file| if let Where::At(spots) = &file.place { Some(spots) } else { None });
        let places = spots.flatten().map(|spot| spot.real.clone()).collect();
        let mut folders: Vec<PathBuf> = of_each().filter_map(|part| part.cwds.0.clone()).flatten().collect();
        folders.sort();
        folders.dedup();
        (places, folders)
    }

    /// Rules and the wishes about the sandbox from the settings. `can_confine`: whether this
    /// computer can enforce one.
    pub fn from_config(config: &Config, places: Places, can_confine: bool) -> Self {
        let engine = Self::new(RuleSet::from_config(config), places);
        let sandbox = Sandbox::from_config(config, can_confine);
        // A refusal that can't be read may be one that relies on it, so nothing switches it off then.
        let works = sandbox.works || can_confine && engine.careful;
        engine.with_sandbox(Sandbox { works, ..sandbox })
    }

    #[must_use]
    pub fn with_sandbox(mut self, sandbox: Sandbox) -> Self {
        let bare = |text: &String| RuleSet::new().with(Behavior::Allow, &format!("Bash({text})")).rules;
        self.excluded = sandbox
            .excluded
            .iter()
            .flat_map(bare)
            .filter_map(|rule| if let Covers::Command(rule) = rule.covers { Some(rule) } else { None })
            .collect();
        self.sandbox = sandbox;
        self
    }

    /// All names of the skill that each name means, so that a rule holds whichever the model uses.
    #[must_use]
    pub fn with_names_of_skills(self, skills: BTreeMap<String, Vec<String>>) -> Self {
        Self { skills: Arc::new(skills), ..self }
    }

    #[must_use]
    pub fn with_shell(mut self, shell: Shell) -> Self {
        self.shell = shell;
        self
    }

    /// This `PATH` without the folders that commands in the sandbox can write to, and without those that depend on
    /// where a command runs. Outside, a `git` that a command has put there would run with every right of the
    /// person. With direnv or a virtual environment such a folder stands in their own `PATH`.
    pub fn path_outside(&self, path: &OsStr) -> OsString {
        let view = self.view(None);
        let is_safe = |folder: &PathBuf| {
            folder.is_absolute() && !view.can_write(folder) && !view.can_write(&paths::real(folder))
        };
        let kept: Vec<PathBuf> = std::env::split_paths(path).filter(is_safe).collect();
        if kept.is_empty() {
            // An empty one means the folder where the command runs.
            return if cfg!(windows) { r"C:\Windows\System32;C:\Windows" } else { "/usr/bin:/bin" }.into();
        }
        // They were one text before, so they can be one again.
        std::env::join_paths(kept).unwrap_or_default()
    }

    /// Whether commands run in a sandbox here, unless one is let out.
    pub fn has_sandbox(&self) -> bool {
        self.sandbox.works
    }

    /// The same rules for an agent that works in a folder of its own, such as a worktree.
    #[must_use]
    pub fn in_folder(&self, folder: impl Into<PathBuf>) -> Self {
        let places = self.places.clone().with_folder(folder);
        let same = |ready: &Ready| Ready { here: ready.here, ..Ready::new(ready.rule.clone(), &places) };
        let rules = self.rules.iter().map(same).collect();
        let kept = self.kept.iter().map(same).collect();
        let (folders, last, in_git) = Default::default();
        Self { rules, kept, places, folders, last, in_git, ..self.clone() }
    }

    /// Adds a permission the person has just given, for this session. The text comes from
    /// [`Offer::rule`].
    pub fn allow(&mut self, text: &str, origin: Origin) -> Result<(), String> {
        let mut set = RuleSet::new();
        set.add(Behavior::Allow, text, origin);
        if set.rules.is_empty() {
            return Err(set.problems().first().map(|problem| problem.message.clone()).unwrap_or_default());
        }
        self.rules.extend(set.rules.into_iter().map(|rule| Ready::given_here(rule, &self.places)));
        self.rules.sort_by_key(Ready::place);
        Ok(())
    }

    /// The files with code that a command runs, with a sum of what is in each, and those that they
    /// start in turn as far as that can be followed. `Err`: nobody can tell which ones it runs.
    pub fn scripts(&self, line: &str, cwd: &Path) -> Result<Vec<ScriptSum>, String> {
        sums::of(line, cwd, &self.places)
    }

    /// Whether a line only reads, as far as the table of commands knows, and it knows every word of it. What
    /// can't be read may do anything.
    pub fn only_reads(&self, line: &str, cwd: &Path) -> bool {
        let is_harmless = |part: &Judged| {
            part.effect == Effect::Harmless
                && part.destroys.is_none()
                && !part.files.iter().any(|file| file.writes)
        };
        self.judged(line, cwd).is_ok_and(|judged| !judged.is_empty() && judged.iter().all(is_harmless))
    }

    /// Whether a part of the line can destroy a lot, such as `rm -rf`.
    pub fn destroys(&self, line: &str, cwd: &Path) -> bool {
        self.judged(line, cwd).is_ok_and(|judged| judged.iter().any(|part| part.destroys.is_some()))
    }

    /// Whether the settings let this line run outside the sandbox. They name commands, so every command of the line has
    /// to be one of them, and nothing else may be in it that could do more:
    /// <https://code.claude.com/docs/en/settings-reference#sandbox-excludedcommands>.
    fn excludes(&self, facts: &[CommandFacts], judged: &[Judged]) -> bool {
        let is_plain = |fact: &CommandFacts| {
            let place = fact.place;
            // What these start, or where the next one runs, is never what the settings name.
            let stays = matches!(
                fact.words.first().and_then(Word::literal),
                Some("cd" | "pushd" | "popd" | "sudo" | "eval" | "xargs" | "unshare")
            );
            !(place.substitution || place.block || place.function || stays || self.fills_a_folder(fact))
                && fact.redirects.is_empty()
                && fact.words.iter().all(|word| word.unknown().is_none_or(|unknown| !unknown.is_printed()))
        };
        let folder = self.places.roots.first().map(PathBuf::as_path);
        // `/opt/x/docker` is another program than `docker`, unless the settings name it by that path.
        let is_path = |word: Option<&str>| word.is_some_and(|word| word.contains(['/', '\\']));
        let is_named = |part: &Judged| {
            let by_path = is_path(part.words.first().map(Word::start));
            let by_this = |rule: &&CommandRule| !by_path || is_path(rule.words.first().map(String::as_str));
            self.excluded.iter().filter(by_this).any(|rule| rule.allows(part, folder).is_some())
        };
        // `xargs` and `sudo` start another one, which the settings would have to name as well.
        !self.excluded.is_empty()
            && !judged.is_empty()
            && facts.iter().all(is_plain)
            && judged.iter().all(|part| part.outer.is_none() && is_named(part))
    }

    /// `git clone <url> ~/tools` and its like write a whole tree of files, programs too, wherever a path points.
    fn fills_a_folder(&self, fact: &CommandFacts) -> bool {
        let names: Vec<&str> = fact.words.iter().map(Word::start).collect();
        let has = |wanted: &[&str]| wanted.iter().all(|name| names.contains(name));
        let makes_one =
            [&["clone"][..], &["init"], &["worktree", "add"], &["worktree", "move"], &["bundle", "create"]];
        if !names.first().is_some_and(|name| file_name(name) == "git")
            || !makes_one.iter().any(|made| has(made))
        {
            return false;
        }
        let leads_away = |word: &Word| {
            let Some(text) = word.literal() else { return true };
            // `--separate-git-dir=/x`
            let path =
                if text.starts_with('-') { text.split_once('=').map_or("", |(_, path)| path) } else { text };
            let has_drive = path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic();
            let is_inside = |cwd: &PathBuf| self.places.in_project(&paths::real(&cwd.join(path)));
            path.starts_with(['/', '~', '\\'])
                || has_drive
                || path.split(['/', '\\']).any(|name| name == "..")
                || !fact.cwds.0.as_ref().is_some_and(|cwds| cwds.iter().all(is_inside))
        };
        fact.words[1..].iter().chain(fact.assignments.iter().map(|(_, value)| value)).any(leads_away)
    }

    fn judged(&self, line: &str, cwd: &Path) -> Result<Vec<Judged>, Unreadable> {
        match self.shell {
            Shell::Posix => ShellParser.parse(line, &paths::real(cwd), &self.places).map(|facts| {
                let mut judged = judge(&facts, &self.places);
                if self.excludes(&facts, &judged) {
                    judged.iter_mut().for_each(|part| part.is_excluded = true);
                }
                judged
            }),
            Shell::PowerShell => windows::powershell(line, cwd, &self.places),
            Shell::Cmd => windows::cmd(line, cwd, &self.places),
        }
    }

    /// Whether somebody may write this rule into their settings now.
    pub fn may_add(&self, behavior: Behavior, text: &str) -> Result<(), NotTaken> {
        let rule = new_rule(behavior, text)?;
        if Ready::new(rule, &self.places).broad { Err(NotTaken::TooWide) } else { Ok(()) }
    }

    /// Permissions that don't count in the mode `auto`, because they let anything run, or any file be changed.
    pub fn too_broad_for_auto(&self) -> Vec<&Rule> {
        self.rules.iter().filter(|ready| ready.broad).map(|ready| &ready.rule).collect()
    }

    /// Asks about every call, for as long as something that protects the person can't be read.
    #[must_use]
    pub fn asking_about_all(self) -> Self {
        Self { careful: true, ..self }
    }

    /// The same while the rules of the company can't be read. They would count in full access too.
    #[must_use]
    pub fn without_company_rules(self) -> Self {
        Self { careful: true, company_is_careful: true, ..self }
    }

    /// Whether a rule speaks about this call, for the condition of a hook. One that nobody can
    /// read does, so that a guard with a mistake in it still guards.
    pub fn speaks_about(&self, rule: &str, call: &Call<'_>) -> bool {
        // A misspelled one would count as a refusal, and gives no permission.
        if RuleSet::new().with(Behavior::Allow, rule).rules().is_empty() {
            return true;
        }
        // As one of the company, so that it counts in full access too where it only may be meant.
        let mut set = RuleSet::new();
        set.add(Behavior::Deny, rule, Origin { level: Level::Company, ..Origin::default() });
        let [found] = set.rules() else { return true };
        let same_kind = match (&found.covers, call.access) {
            (Covers::File { changes, .. }, Access::Read { .. }) => !changes,
            (Covers::File { changes, .. }, Access::Write { .. }) => *changes,
            _ => true,
        };
        if !same_kind {
            return false;
        }
        // Nobody can take such a line apart, so this rule may be about something in it.
        if let Access::Execute { command, cwd, .. } = call.access
            && matches!(found.covers, Covers::Command(_) | Covers::File { .. })
            && self.judged(command, cwd).is_err()
        {
            return true;
        }
        let mode = PermissionMode::Bypass;
        let alone = Self::new(set, self.places.clone()).with_shell(self.shell);
        alone.decide(&Call { mode, ..*call }).rule.is_some()
    }

    /// For a search through a folder: whether it passes over a file or folder it meets, whose
    /// path is real. A rule can refuse a file deep in a folder that may be searched, and what is
    /// in a file with keys is shown only when the call names it.
    pub fn passes_over(
        self: &Arc<Self>,
        root: &Path,
        shows_text: bool,
    ) -> impl Fn(&Path) -> bool + Send + Sync + use<> {
        let engine = Arc::clone(self);
        let root = paths::real(root);
        let has_private = engine.places.closes_below(&root);
        let has_closed = engine.places.shut_by_company_below(&root).is_some();
        let refuses = engine.rules.iter().any(|ready| {
            ready.rule.behavior == Behavior::Deny
                && matches!(ready.rule.covers, Covers::File { changes: false, .. })
        });
        move |path| {
            let spot = || Spot::from_both(path.to_path_buf(), path.to_path_buf());
            let is_shut = has_private && engine.places.is_private_to_read(path)
                || shows_text
                    && path.file_name().is_some_and(|name| paths::is_secret(Path::new(name)))
                    && !engine.places.is_opened_itself(path);
            refuses && engine.refusal(&spot(), false).is_some()
                || has_closed && engine.view(None).closes(&spot(), false).is_some()
                || is_shut && engine.view(None).file_rule(Behavior::Allow, &spot(), false, true).is_none()
        }
    }

    pub fn places(&self) -> &Places {
        &self.places
    }

    /// Whether a rule or the company keeps a file from being read, for whoever reads files without a call:
    /// instructions, and what they name with `@`.
    pub fn refuses_reading(&self, path: &Path) -> bool {
        let spot = Spot::new(path);
        self.refusal(&spot, false).is_some() || self.view(None).closes(&spot, false).is_some()
    }

    /// The rule at which a command failed that printed this, with the file: one that no command reads or changes, in a
    /// line that says it was refused.
    pub fn kept_from(&self, said: &str) -> Option<(&Rule, PathBuf)> {
        const SIGNS: [&str; 7] = [
            "read-only file system",
            "permission denied",
            "operation not permitted",
            "resource busy",
            "erofs",
            "eacces",
            "eperm",
        ];
        let lines: Vec<&str> =
            said.lines().filter(|line| SIGNS.iter().any(|sign| line.to_lowercase().contains(sign))).collect();
        if lines.is_empty() {
            return None;
        }
        let is_part = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.');
        let is_named = |path: &Path| {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else { return false };
            lines.iter().any(|line| {
                let found = line.match_indices(name);
                found.into_iter().any(|(at, _)| {
                    !line[..at].ends_with(is_part) && !line[at + name.len()..].starts_with(is_part)
                })
            })
        };
        let of = |files: Vec<PathBuf>, writes: bool| {
            let path = files.into_iter().find(|path| is_named(path))?;
            let rule = self.refusal(&Spot::from_both(path.clone(), path.clone()), writes)?;
            Some((rule, path))
        };
        of(self.unchangeable_files().files, true).or_else(|| of(self.refused_files().files, false))
    }

    /// What may happen with this call. The same call can get another answer later: the mode,
    /// a rule or a link in the file system may have changed.
    pub fn decide(&self, call: &Call<'_>) -> Evaluation {
        self.view(None).decide(call)
    }

    fn view<'e>(&'e self, extra: Option<&'e Ready>) -> View<'e> {
        View {
            engine: self,
            extra,
            leaves: false,
            goes_out: false,
            mode: PermissionMode::Default,
            shows_edit: false,
            is_command: false,
            is_excluded: false,
        }
    }

    fn refusal(&self, spot: &Spot, writes: bool) -> Option<&Rule> {
        self.view(None).file_rule(Behavior::Deny, spot, writes, false)
    }

    /// Whether the settings keep it from being changed by a command, by its place or by a star that fits.
    fn keeps(&self, spot: &Spot) -> bool {
        spot.both().any(|path| self.places.is_kept(path)) || self.stars_on(spot).next().is_some()
    }

    fn stars_on<'e>(&'e self, spot: &'e Spot) -> impl Iterator<Item = &'e Ready> {
        let fits = |path: &ReadyPath| spot.names().iter().any(|names| path.covers(names, true));
        self.kept.iter().filter(move |ready| ready.path.as_ref().is_some_and(fits))
    }

    fn has_closed_by_company(&self) -> bool {
        self.places.has_closed_by_company()
            || self.kept.iter().any(|ready| ready.rule.origin.level == Level::Company)
    }

    /// Files that rules refuse to read and that are there now, for the sandbox to hide: a command
    /// can open more than its line says.
    pub fn refused_files(&self) -> RefusedFiles {
        self.few_enough(false)
    }

    /// The same for files that rules refuse to change, for the sandbox to keep as they are. A folder that a rule refuses
    /// as a whole stands for all in it, also for what isn't there yet.
    pub fn unchangeable_files(&self) -> RefusedFiles {
        self.few_enough(true)
    }

    /// With too many of them no command would start, so some folders are closed as a whole.
    fn few_enough(&self, writes: bool) -> RefusedFiles {
        let looked = self.look_for_refused(&self.places.roots, true, writes);
        let mut last = self.last[usize::from(writes)].lock().unwrap_or_else(PoisonError::into_inner);
        if last.0 != looked {
            let holds_work = |folder: &Path| self.places.holds_everything(folder);
            let all = looked.clone().without_those_around(&self.places.roots);
            let (mut files, mut whole) = fewer(all, MOST_PLACES, holds_work);
            let left_out = (files.len() > MOST_PLACES).then(|| files.split_off(MOST_PLACES).swap_remove(0));
            whole.retain(|folder| files.binary_search(folder).is_ok());
            let unseen = looked.unseen.clone().or(left_out);
            *last = (looked, RefusedFiles { files, whole, unseen });
        }
        last.1.clone()
    }

    /// Files and folders outside the project that a rule lets our tools change, for the sandbox to open as well: a script
    /// says less than a line that names the file. Only what a rule names as a whole, because nothing in between can be
    /// opened. A place with a question or a refusal in it stays closed, and so does one that starts programs. A project
    /// opens none.
    pub fn changeable(&self) -> Vec<PathBuf> {
        let named = |behavior: Behavior| {
            let of_it = move |ready: &&Ready| {
                ready.rule.behavior == behavior
                    && matches!(ready.rule.covers, Covers::File { changes: true, .. })
            };
            self.rules.iter().filter(of_it).filter_map(|ready| ready.path.as_ref())
        };
        let kept = self.kept.iter().filter_map(|ready| ready.path.as_ref());
        let others = named(Behavior::Deny).chain(named(Behavior::Ask)).chain(kept);
        let others = others.flat_map(|path| &path.patterns);
        let others: Vec<PathBuf> = others.map(|pattern| paths::path_of(&pattern.fixed.exact)).collect();
        let is_whole = |path: &&ReadyPath| !path.except;
        let allowed = self.rules.iter().filter(|ready| {
            ready.rule.behavior == Behavior::Allow
                && matches!(ready.rule.covers, Covers::File { changes: true, .. })
                && !ready.is_of_project
        });
        let whole = allowed.filter_map(|ready| ready.path.as_ref());
        let whole = whole.filter(is_whole).flat_map(|path| &path.patterns);
        let whole = whole.filter(|pattern| {
            pattern.fixed.exact.len() > 1 && matches!(pattern.rest.0.as_slice(), [] | [None])
        });
        let mut places: Vec<PathBuf> = whole.map(|pattern| paths::path_of(&pattern.fixed.exact)).collect();
        places.sort();
        places.dedup();
        places.retain(|path| {
            let spot = Spot::new(path);
            let is_free = spot.real == *path
                && !spot.both().any(paths::is_elsewhere)
                && paths::guarded(&spot, &self.places).is_none()
                && !others.iter().any(|other| other.starts_with(path) || path.starts_with(other));
            let places = &self.places;
            let is_closed = places.is_private(path) || places.is_kept(path) || places.closes(path);
            is_free
                && !is_closed
                && !places.in_project(path)
                && !places.holds_everything(path)
                && path.exists()
        });
        places
    }

    /// The files that nobody may read, of those that the repository at `top` has, with the ones that belong to it. `None`:
    /// nobody can tell. They are looked for again when an index has changed: another time of change, which no program can
    /// set back, another number of the file, or another size. Git puts a new file in its place each time. One that
    /// changed a moment ago is looked at every time, because two changes in one tick of the clock look like one.
    fn refused_in_index(&self, top: &Path) -> Option<Arc<Refused>> {
        let mut known = self.in_git.lock().unwrap_or_else(PoisonError::into_inner);
        let is_same =
            |(index, stamp): &(PathBuf, Option<Stamp>)| stamp.is_some() && Stamp::of(index) == *stamp;
        let is_current = |found: &&InIndex| {
            found.stamps.iter().all(is_same) && !found.absent.iter().any(|git| git.exists())
        };
        if let Some(found) = known.get(top).filter(is_current) {
            return found.refused.clone();
        }
        let (mut found, mut refused) = (InIndex::default(), Refused::default());
        let can_tell = self.look_in_index(top, 0, &mut found, &mut refused).is_some();
        found.refused = can_tell.then(|| Arc::new(refused));
        let refused = found.refused.clone();
        known.insert(top.to_owned(), found);
        refused
    }

    fn look_in_index(
        &self,
        top: &Path,
        depth: usize,
        found: &mut InIndex,
        refused: &mut Refused,
    ) -> Option<()> {
        const MOST: usize = 10_000;
        const DEEPEST: usize = 5;
        let git = ignored::git_folder(top).filter(|_| depth < DEEPEST)?;
        // Taken before it is read, so that a change meanwhile isn't missed.
        let index = git.join("index");
        let stamp = Stamp::of(&index);
        found.stamps.push((index, stamp));
        // A file of this name says where the repository is, and can say something else from now on.
        let says_where = top.join(".git");
        if says_where.is_file() {
            found.stamps.push((says_where.clone(), Stamp::of(&says_where)));
        }
        let entries = ignored::entries_in(&git)?;
        let (wanted, is_any) = self.names_refused_in(top);
        let mut known: HashMap<&str, bool> = HashMap::new();
        let mut may_be = |name| *known.entry(name).or_insert_with(|| wanted.may_be(name));
        for entry in &entries {
            let path = top.join(&entry.name);
            if entry.is_repository {
                // One that isn't here yet has nothing to show.
                let git = path.join(".git");
                if git.exists() {
                    self.look_in_index(&path, depth + 1, found, refused)?;
                } else {
                    found.absent.push(git);
                }
            } else if (is_any || entry.name.split('/').any(&mut may_be)) && wanted.is(&path) {
                refused.are_more = refused.files.len() == MOST;
                if refused.are_more {
                    break;
                }
                refused.files.push(path);
            }
        }
        Some(())
    }

    /// The names of which each refused path has one, and whether all in this folder can be refused.
    fn names_refused_in(&self, top: &Path) -> (RefusedOnes<'_>, bool) {
        let low = |path: &Path| PathBuf::from(in_small_letters(&path.to_string_lossy()));
        let (low_top, mut is_any, mut names) = (low(top), false, LookedFor::default());
        for pattern in self.refusing(false) {
            let start = paths::path_of(&pattern.fixed.exact);
            match pattern.rest.0.iter().rev().flatten().next() {
                Some(name) => names.add(name),
                // `/work/secrets/**` refuses what has `secrets` in its path.
                None => {
                    is_any |= low_top.starts_with(low(&start));
                    names
                        .exact
                        .extend(start.file_name().map(|name| in_small_letters(&name.to_string_lossy())));
                }
            }
        }
        // A repository in `/work/secrets/lib` lies in such a folder itself, and no name in it says so.
        is_any |= top.iter().any(|name| names.fit(&name.to_string_lossy()));
        (RefusedOnes { engine: self, names, writes: false }, is_any)
    }

    /// What the rules name that refuse reading, or with `writes` changing.
    fn refusing(&self, writes: bool) -> impl Iterator<Item = &ReadyPattern> {
        self.rules
            .iter()
            .filter(|ready| ready.rule.behavior == Behavior::Deny)
            .filter(
                move |ready| matches!(ready.rule.covers, Covers::File { changes, .. } if changes == writes),
            )
            .chain(self.kept.iter().filter(move |_| writes))
            .filter_map(|ready| ready.path.as_ref())
            .filter(|path| !path.except)
            .flat_map(|path| &path.patterns)
    }

    /// The files below these folders that nobody may read.
    fn refused_in(&self, folders: &[PathBuf]) -> RefusedFiles {
        let looked = self.look_for_refused(folders, false, false);
        let unseen = looked.unseen.clone();
        RefusedFiles { files: looked.without_those_around(folders), unseen, ..RefusedFiles::default() }
    }

    /// A file with keys in the project, as the person knows it. Where there is too much to look through, the first folder
    /// that wasn't: nobody knows that there are no keys in it, so for the person that is the same question.
    fn file_with_keys(&self) -> Option<String> {
        let mut folders = self.with_keys.lock().unwrap_or_else(PoisonError::into_inner);
        let (found, unseen) = folders.walk(&self.places.roots, MOST, &WithKeys);
        let path = found.into_iter().next().or(unseen)?;
        let inside = self.places.roots.iter().find_map(|root| path.strip_prefix(root).ok());
        Some(inside.unwrap_or(&path).display().to_string())
    }

    /// Looks for refused files below these folders, and with `outside` also for those that a rule names by their place
    /// anywhere else. `writes`: for those that nobody may change.
    fn look_for_refused(&self, folders: &[PathBuf], outside: bool, writes: bool) -> Looked {
        let counts = |path: &Path| outside || folders.iter().any(|folder| path.starts_with(folder));
        let mut patterns = self.refusing(writes).peekable();
        if patterns.peek().is_none() {
            return Looked::default();
        }
        // The last name of each pattern: of `**/keys/**` it is `keys`, and the folder fits too.
        let mut names = LookedFor::default();
        let mut files = Vec::new();
        let mut tops: Vec<PathBuf> = Vec::new();
        for pattern in patterns {
            let start = paths::path_of(&pattern.fixed.exact);
            match pattern.rest.0.as_slice() {
                // `/work/secrets/**` or a single file.
                [] | [None] if pattern.fixed.exact.len() > 1 => files.extend(counts(&start).then_some(start)),
                // `.env` in any folder: not on the whole disk, only here.
                rest => {
                    rest.iter().rev().flatten().next().into_iter().for_each(|name| names.add(name));
                    tops.extend(folders.iter().filter(|folder| folder.starts_with(&start)).cloned());
                    tops.extend((start.parent().is_some() && counts(&start)).then_some(start));
                }
            }
        }
        // The project first, and no folder twice.
        tops.sort_by_key(|top| !self.places.in_project(top));
        let mut apart: Vec<PathBuf> = Vec::new();
        for top in tops {
            if !apart.iter().any(|before| top.starts_with(before)) {
                apart.push(top);
            }
        }
        let wanted = RefusedOnes { engine: self, names, writes };
        let (found, unseen) = {
            let mut folders =
                self.folders[usize::from(writes)].lock().unwrap_or_else(PoisonError::into_inner);
            folders.walk(&apart, MOST, &wanted)
        };
        files.retain(|path| path.symlink_metadata().is_ok());
        Looked { named: files, found, unseen }
    }
}

/// What a look through the folders brought: places that a rule names as a whole and that are there, and files that fit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Looked {
    named: Vec<PathBuf>,
    found: Vec<PathBuf>,
    unseen: Option<PathBuf>,
}

impl Looked {
    /// Each once, in order, and none around these folders.
    fn without_those_around(mut self, folders: &[PathBuf]) -> Vec<PathBuf> {
        self.named.append(&mut self.found);
        self.named.retain(|path| !folders.iter().any(|folder| folder.starts_with(path)));
        self.named.sort();
        self.named.dedup();
        self.named
    }
}

/// Whether all it makes are files, and it writes into one that is there already, because an empty one stands there
/// before it starts. `mv` and `mkdir` want nothing to be there, and `cp -r` makes folders. `cp -n` and `cp -u` would
/// leave the empty one as it is and say that all went well. So only flags count that are known here.
fn makes_files(part: &Judged) -> bool {
    let flags = match part.path.first().map(String::as_str) {
        Some("cp" | "gcp") => "fpvdHLPTt",
        Some("tee") => "aip",
        // With `-a` alone it would look as if nobody had touched it.
        Some("touch" | "gtouch") => "mdrtf",
        _ => return false,
    };
    let is_known = |word: &str| match word.strip_prefix('-') {
        Some(letters) => word == "--" || letters.chars().all(|letter| flags.contains(letter)),
        None => true,
    };
    part.words.iter().filter_map(Word::literal).all(is_known)
}

/// How far a project is looked through for files that rules refuse.
const MOST: Most = Most { folders: 6_000, names: 300_000 };

/// Each place costs every command time: 300 a tenth of a second, 2,000 three seconds, and with 4,500 `bwrap` refuses to
/// start.
const MOST_PLACES: usize = 300;

/// Files that a rule refuses to read, or to change.
struct RefusedOnes<'e> {
    engine: &'e PermissionEngine,
    names: LookedFor<'e>,
    writes: bool,
}

/// Names that are looked for, in any case. Most rules name one without a star, and those are found at once, however
/// many there are.
#[derive(Default)]
struct LookedFor<'e> {
    exact: HashSet<String>,
    patterns: Vec<&'e Pattern>,
}

impl<'e> LookedFor<'e> {
    fn add(&mut self, name: &'e Pattern) {
        match name.text() {
            Some(text) => drop(self.exact.insert(in_small_letters(&text))),
            None => self.patterns.push(name),
        }
    }

    fn fit(&self, name: &str) -> bool {
        self.exact.contains(&in_small_letters(name))
            || self.patterns.iter().any(|wanted| wanted.matches(name, true))
    }
}

/// When an index changed, which file it is, and its size.
#[derive(Debug, PartialEq, Eq)]
struct Stamp(Mark, u64);

impl Stamp {
    /// `None` for one that changed a moment ago, or that isn't there. On Windows any program can set the time back, so
    /// there none counts.
    fn of(file: &Path) -> Option<Self> {
        let about = std::fs::metadata(file).ok().filter(|_| cfg!(unix))?;
        Some(Self(Mark::of(&about).filter(Mark::is_settled)?, about.len()))
    }
}

/// What nobody may read of what a repository has.
#[derive(Debug, Default)]
struct Refused {
    files: Vec<PathBuf>,
    are_more: bool,
}

/// That, for as long as each index that it comes from stays the same.
#[derive(Debug, Default)]
struct InIndex {
    stamps: Vec<(PathBuf, Option<Stamp>)>,
    /// Repositories that belong to it and weren't there.
    absent: Vec<PathBuf>,
    /// `None`: nobody can tell.
    refused: Option<Arc<Refused>>,
}

impl Wanted for RefusedOnes<'_> {
    fn may_be(&self, name: &str) -> bool {
        self.names.fit(name)
    }

    fn is(&self, path: &Path) -> bool {
        let spot = Spot::from_both(path.to_path_buf(), path.to_path_buf());
        self.engine.refusal(&spot, self.writes).is_some() || self.writes && self.engine.keeps(&spot)
    }
}

/// Files that hold keys by their name.
struct WithKeys;

impl Wanted for WithKeys {
    fn may_be(&self, name: &str) -> bool {
        paths::is_secret(Path::new(name))
    }

    fn is(&self, path: &Path) -> bool {
        path.is_file()
    }
}

/// What the sandbox hides because a rule refuses to read it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefusedFiles {
    pub files: Vec<PathBuf>,
    /// Those of them that are folders with many such files, and others beside them.
    pub whole: Vec<PathBuf>,
    /// The first folder that wasn't looked through, because there are too many files. A program
    /// could read a refused file there, so the person should hear of it once.
    pub unseen: Option<PathBuf>,
}

/// What the rules with a pipe or a chain say about each command of one line, once they were asked.
#[derive(Default)]
struct Chains<'e>(RefCell<Vec<(&'e CommandRule, Vec<Applies>)>>);

/// The engine with one more permission, to try a rule before it is offered.
#[derive(Clone, Copy)]
struct View<'e> {
    engine: &'e PermissionEngine,
    extra: Option<&'e Ready>,
    /// The line gives a reason to run outside the sandbox.
    leaves: bool,
    /// The whole line runs outside the sandbox that is there: for that reason, or because one of its commands works
    /// only there. A sentence about what the sandbox does for one part has to ask this.
    goes_out: bool,
    mode: PermissionMode,
    /// A direct file edit already shows the path and diff beside the question.
    shows_edit: bool,
    /// It is a command, and no tool of ours that shows the change and can take it back.
    is_command: bool,
    /// Every part of the line is one that the settings take out of the sandbox.
    is_excluded: bool,
}

impl<'e> View<'e> {
    /// In `auto` the judge stands where a person would be asked, and a rule that lets anything run would leave it
    /// nothing to judge.
    fn rules(self, behavior: Behavior) -> impl Iterator<Item = &'e Ready> {
        let is_auto = self.mode == PermissionMode::Auto;
        let all = self.engine.rules.iter().chain(self.extra);
        all.filter(move |ready| ready.rule.behavior == behavior && !(is_auto && ready.broad))
    }

    /// Something that protects the person can't be read.
    fn careful(self) -> Finding {
        let finding = Finding::new(Answer::Ask, CAREFUL).at_least(AnsweredBy::Hook);
        finding.that_stays(self.engine.company_is_careful)
    }

    /// What is left of several questions in this mode, so that none is told that doesn't count.
    fn counts(self, finding: &Finding) -> bool {
        self.mode != PermissionMode::Bypass || finding.level != Answer::Ask || finding.stays
    }

    /// Every answer comes out here. Full access asks only what a rule of the person surely asks for, before something
    /// critical is removed, and what the company wants asked. All other questions are answered with yes, whatever they
    /// are about: a new one doesn't have to know that.
    fn ends(self, finding: Finding, hold: Option<Hold>, offer: Option<Offer>) -> Evaluation {
        if self.counts(&finding) {
            return evaluation(finding, hold, offer);
        }
        evaluation(Finding::new(Answer::Fine, "nothing is asked in this mode"), hold, None)
    }

    fn decide(self, call: &Call<'_>) -> Evaluation {
        let evaluation = Self { mode: call.mode, ..self }.answer(call);
        if evaluation.action != Action::Ask || call.mode != PermissionMode::DontAsk {
            return evaluation;
        }
        Evaluation {
            action: Action::Deny,
            reason: format!(
                "{} No rule allows this, and Allowed only doesn't ask for approval.",
                sentence(&evaluation.reason)
            ),
            offer: None,
            ..evaluation
        }
    }

    fn answer(self, call: &Call<'_>) -> Evaluation {
        if let Access::Execute { command, cwd, unconfined_reason, hosts } = call.access {
            let view = Self { is_command: true, ..self };
            return view.command(call, (command, cwd), unconfined_reason.as_deref(), hosts);
        }
        let for_tool = self.for_tool(call);
        let rest = match call.access {
            Access::Read { paths } => self.files(call, paths, false),
            Access::Write { paths } => self.files(call, paths, true),
            Access::Network { url } => self.page(call, url),
            // No permission and no mode lifts this one.
            Access::Mcp(tool) if tool.needs_person => {
                let why =
                    format!("the server {} wants a person to agree to every call of this tool", tool.server);
                Finding::new(Answer::Ask, why).at_least(AnsweredBy::Person).that_stays(true)
            }
            Access::Mcp(tool) => {
                self.mode_or_ask(call, format!("a tool from {} needs approval in this mode", tool.server))
            }
            Access::None | Access::Execute { .. } if self.engine.careful => self.careful(),
            Access::None | Access::Execute { .. } => {
                Finding::new(Answer::Fine, "it touches nothing outside this conversation")
            }
        };
        let finding = stricter(for_tool, rest);
        let offer =
            (finding.level == Answer::Ask && call.mode != PermissionMode::DontAsk && self.extra.is_none())
                .then(|| self.offer(call, &finding))
                .flatten();
        let asks_in_auto = call.mode == PermissionMode::Auto && finding.level == Answer::Ask;
        let facts = asks_in_auto
            .then(|| Facts { why: sentence(&finding.why), does: Some(vec![deeds::of_access(call.access)]) });
        Evaluation { facts, ..self.ends(finding, None, offer) }
    }

    /// A refusal or a question for the tool as a whole, or for its arguments.
    fn for_tool(self, call: &Call<'_>) -> Option<Finding> {
        let covers = |ready: &Ready| self.is_for_tool(ready, call);
        if let Some(ready) = self.rules(Behavior::Deny).find(|ready| covers(ready)) {
            return Some(refused(&ready.rule));
        }
        self.rules(Behavior::Ask).find(|ready| covers(ready)).map(|ready| asked(&ready.rule))
    }

    /// Whether a rule is about this tool, and not about files, pages or commands.
    fn is_for_tool(self, ready: &Ready, call: &Call<'_>) -> bool {
        match &ready.rule.covers {
            // A patch makes files and changes them. Making one is what `Write` does, whatever the tool is called.
            Covers::Tool(name)
                if call.tool == "apply_patch"
                    && name.matches("Write", false)
                    && !name.matches(call.tool, false) =>
            {
                let Access::Write { paths } = call.access else { return true };
                let is_new = |path: &PathBuf| !path.exists();
                match ready.rule.behavior {
                    Behavior::Allow => paths.iter().all(is_new),
                    Behavior::Deny | Behavior::Ask => paths.iter().any(is_new),
                }
            }
            Covers::Tool(name) => {
                let whole = || of_server(call).map(|tool| tool.all()).unwrap_or_default();
                name.matches(call.tool, false) || whole().iter().any(|whole| name.matches(whole, false))
            }
            Covers::OfServer { written, with } => of_server(call).is_some_and(|tool| {
                let fits = |pattern: &str, name: &str| Pattern::read(pattern).matches(name, false);
                let is_it = match ready.rule.behavior {
                    Behavior::Allow => tool.is_given(call.tool, written, fits),
                    Behavior::Deny | Behavior::Ask => tool.is_meant(call.tool, written, fits),
                };
                is_it && with.as_ref().is_none_or(|(key, value)| has_value(call.input, key, value, true))
            }),
            Covers::Named { tool, name } => {
                let same = tool == call.tool || tool == "Task" && call.tool == "Agent";
                let fits = |given: &str| name.matches(given, ready.rule.behavior != Behavior::Allow);
                let given = name_in(call.tool, call.input).filter(|_| same);
                given.is_some_and(|given| {
                    match self.engine.skills.get(&given.nfc().collect::<String>().to_lowercase()) {
                        Some(names) if tool == "Skill" => fits(&given) || names.iter().any(|name| fits(name)),
                        _ if tool == "Skill" => fits(&given),
                        _ => names_of_agent(&given).into_iter().any(fits),
                    }
                })
            }
            Covers::Input { tool, key, value } => {
                tool == call.tool && has_value(call.input, key, value, false)
            }
            _ => false,
        }
    }

    /// The permission for this tool as a whole, such as `Write` or `mcp__server`.
    fn tool_allowed(self, call: &Call<'_>) -> Option<&'e Rule> {
        self.rules(Behavior::Allow).find(|ready| self.is_for_tool(ready, call)).map(|ready| &ready.rule)
    }

    fn mode_or_ask(self, call: &Call<'_>, why: String) -> Finding {
        if call.mode == PermissionMode::Bypass && !self.engine.careful {
            return Finding::new(Answer::Fine, "nothing is asked in this mode");
        }
        if self.engine.careful {
            return self.careful();
        }
        self.tool_allowed(call).map_or_else(|| Finding::new(Answer::Ask, why), allowed)
    }

    // ---- Files

    /// The first rule of this kind that covers a file. `!` rules of the same settings file
    /// take files out again, but none in a folder that is refused itself.
    fn file_rule(self, behavior: Behavior, spot: &Spot, writes: bool, named: bool) -> Option<&'e Rule> {
        // A permission must fit where the file really is; a refusal fits either way.
        let names = match behavior {
            Behavior::Allow => &spot.names()[1..],
            _ => &spot.names()[..],
        };
        let fold = behavior != Behavior::Allow || cfg!(windows);
        let fits = |path: &ReadyPath| names.iter().any(|names| path.covers(names, fold));
        let (found, is_taken_out) = self.last_rule(behavior, writes, named, fits);
        // What is taken out of a permission stays out.
        if found.is_some() || !is_taken_out || behavior == Behavior::Allow {
            return found;
        }
        names.iter().find_map(|names| {
            (1..names.exact.len()).find_map(|length| {
                let folder = Names::new(names.exact[..length].to_vec());
                self.last_rule(behavior, writes, named, |path| path.refuses_folder(&folder, fold)).0
            })
        })
    }

    /// The rule that is left in the end, and whether a `!` rule has taken one away.
    fn last_rule(
        self,
        behavior: Behavior,
        writes: bool,
        named: bool,
        fits: impl Fn(&ReadyPath) -> bool,
    ) -> (Option<&'e Rule>, bool) {
        let mut found: Option<&Ready> = None;
        let mut is_taken_out = false;
        for ready in self.rules(behavior) {
            let (Covers::File { changes, .. }, Some(path)) = (&ready.rule.covers, &ready.path) else {
                continue;
            };
            let counts = match behavior {
                // Who may change a file may read it. Who may not read it may not change it.
                Behavior::Allow => *changes || !writes,
                _ => writes || !*changes,
            };
            if !counts || !fits(path) || named && !path.names_a_file {
                continue;
            }
            let reaches = |before: &Ready| {
                let is_anchored = before.path.as_ref().is_some_and(|path| path.is_anchored);
                before.rule.origin.file == ready.rule.origin.file
                    && (behavior == Behavior::Allow || !is_anchored)
            };
            match (path.except, found) {
                (false, None) => found = Some(ready),
                (true, Some(before)) if reaches(before) => (found, is_taken_out) = (None, true),
                _ => {}
            }
        }
        (found.map(|ready| &ready.rule), is_taken_out)
    }

    fn files(self, call: &Call<'_>, paths: &[PathBuf], writes: bool) -> Finding {
        let mut worst: Option<Finding> = None;
        for path in paths {
            let place = Where::At(vec![Spot::new(path)]);
            let file = FileUse {
                shown: path.display().to_string(),
                place,
                writes,
                via: Via::Argument,
                names: matches!(call.tool, "Glob" | "LS"),
                // The tools leave hidden and ignored files out of a search.
                partly: true,
                finds_keys: false,
                veiled: false,
                is_renewed: false,
                only_names: false,
                in_code: false,
            };
            let finding = Self { shows_edit: true, ..self }.file(call.mode, &file, self.tool_allowed(call));
            worst = Some(match worst {
                Some(worst) if finding.level < worst.level => worst,
                Some(worst) if finding.level == worst.level => worst.beside(finding),
                _ => finding,
            });
        }
        worst.unwrap_or_else(|| self.mode_or_ask(call, "it doesn't say which files it touches".into()))
    }

    /// What holds for one file, whoever touches it.
    fn file(self, mode: PermissionMode, file: &FileUse, allowed_by: Option<&Rule>) -> Finding {
        if let Some(finding) = self
            .closed_by_company(file, true)
            .or_else(|| self.never(file))
            .or_else(|| self.outside(file))
            .or_else(|| self.private(mode, file))
        {
            return finding;
        }
        let kept = self.kept(mode, file, false);
        if let Some(finding) = kept.as_ref().filter(|finding| finding.level == Answer::Deny) {
            return finding.clone();
        }
        let careful = self.engine.careful.then(|| self.careful());
        let by_rule = self.any_spot(file, |spot| self.file_rule(Behavior::Ask, spot, file.writes, false));
        let questions = [careful, by_rule.map(|rule| asked(rule).about(file)), kept];
        let questions = questions.into_iter().flatten().filter(|finding| self.counts(finding));
        stricter(together(questions), self.file_by_mode(mode, file, allowed_by))
    }

    fn file_by_mode(self, mode: PermissionMode, file: &FileUse, allowed_by: Option<&Rule>) -> Finding {
        if mode == PermissionMode::Bypass {
            return Finding::new(Answer::Fine, "nothing is asked in this mode");
        }
        if mode == PermissionMode::Plan && file.writes && !self.is_for_the_sandbox(file) {
            return Finding::new(
                Answer::Deny,
                format!("it changes {}, and nothing is changed while a plan is made", file.shown),
            );
        }
        if let Some(finding) = self.guarded(file) {
            return finding;
        }
        let by_rule = allowed_by.or_else(|| {
            self.all_spots(file, |spot| self.file_rule(Behavior::Allow, spot, file.writes, false))
        });
        match by_rule {
            Some(rule) => allowed(rule),
            None => self.by_mode(mode, file),
        }
    }

    /// While a plan is made: what `$TMPDIR/x` is, only the sandbox will know. It lets a plan write to
    /// a folder of its own and nowhere else.
    fn is_for_the_sandbox(self, file: &FileUse) -> bool {
        self.engine.sandbox.works && matches!(file.place, Where::Unknown)
    }

    /// The setting with which the company closed a file, unless a rule of the company itself names that file. Nobody
    /// else opens it: no other rule, no mode and no yes.
    fn closes(self, spot: &Spot, writes: bool) -> Option<&'static str> {
        let by_company = |ready: &&Ready| ready.rule.origin.level == Level::Company;
        let by_star = || {
            let is_kept = writes && self.engine.stars_on(spot).any(|ready| by_company(&ready));
            is_kept.then_some("sandbox.readOnly")
        };
        let closed = |path: &Path| self.engine.places.closed_by_company_with(path, writes);
        let setting = spot.both().find_map(closed).or_else(by_star)?;
        let fold = cfg!(windows);
        let names_it = |ready: &Ready| match (&ready.rule.covers, &ready.path) {
            (Covers::File { changes, .. }, Some(path)) => {
                let is_it = path.names_a_file && !path.except && (*changes || !writes);
                is_it && spot.names()[1..].iter().any(|names| path.covers(names, fold))
            }
            _ => false,
        };
        (!self.rules(Behavior::Allow).filter(by_company).any(names_it)).then_some(setting)
    }

    /// The same for what a command or a tool touches. Outside the sandbox that is also a folder with such a place in it.
    fn closed_by_company(self, file: &FileUse, is_held: bool) -> Option<Finding> {
        if let Some(setting) = self.any_spot(file, |spot| self.closes(spot, file.writes)) {
            let why = format!("it uses {}, and your company closed it (`{setting}`)", file.shown);
            return Some(Finding::new(Answer::Deny, why));
        }
        if is_held || file.writes || file.names || file.via == Via::Perhaps {
            return None;
        }
        let below = |spot: &Spot| {
            let place = self.engine.places.shut_by_company_below(&spot.real)?;
            self.closes(&Spot::new(place), false).map(|setting| (place, setting))
        };
        let (place, setting) = self.any_spot(file, below)?;
        // Alone it finds that place closed.
        let alone = if self.goes_out && !self.leaves { ". Run the commands one by one" } else { "" };
        let why = format!(
            "it goes through {}, and your company closed {} there (`{setting}`){alone}",
            file.shown,
            place.display()
        );
        Some(Finding::new(Answer::Deny, why))
    }

    /// Code that runs outside the sandbox and has the name of such a place in it. A yes would open it.
    fn code_names_what_the_company_closed(self, part: &Judged) -> Option<Finding> {
        let (place, setting) = part.code()?.find_map(|text| {
            let place = self.engine.places.shut_by_company_in(&text)?;
            self.closes(&Spot::new(&place), false).map(|setting| (place, setting))
        })?;
        let why = format!("its code names {}, and your company closed it (`{setting}`)", place.display());
        Some(Finding::new(Answer::Deny, why))
    }

    /// Refusals: they hold in every mode.
    fn never(self, file: &FileUse) -> Option<Finding> {
        if file.names && !file.writes {
            return None;
        }
        // For a command in full access that is a question, which `part` asks.
        if file.writes
            && (self.mode != PermissionMode::Bypass || self.shows_edit)
            && let Some(spot) = self.any_spot(file, |spot| {
                spot.both()
                    .any(|path| matches!(paths::device(path), Some(Device::Disk)))
                    .then(|| spot.clone())
            })
        {
            let why =
                format!("it writes to the disk {} itself, which destroys what is on it", spot.real.display());
            // There a person has to be asked, as before a critical path is removed.
            if self.mode == PermissionMode::Bypass {
                let asks = Finding { destructive: true, ..Finding::new(Answer::Ask, why) };
                return Some(asks.at_least(AnsweredBy::Person).that_stays(true));
            }
            return Some(Finding::new(Answer::Deny, why));
        }
        let listed = match &file.place {
            Where::Listed(files) => files
                .folders
                .iter()
                .find_map(|folder| self.file_rule(Behavior::Deny, &Spot::new(folder), file.writes, false)),
            _ => None,
        };
        let refusal = listed
            .or_else(|| self.any_spot(file, |spot| self.file_rule(Behavior::Deny, spot, file.writes, false)));
        refusal.map(|rule| Finding {
            why: format!("your rule `{}` refuses {}", rule.text, file.shown),
            ..refused(rule)
        })
    }

    /// The settings keep our own tools inside, in every mode. For commands there is the sandbox.
    fn outside(self, file: &FileUse) -> Option<Finding> {
        let is_outside = |spot: &Spot| self.engine.places.is_outside(&spot.real, file.writes).then_some(());
        self.any_spot(file, is_outside)?;
        let (does, setting) = if file.writes {
            ("changes", "blockWritesOutsideWorkingDirectories")
        } else {
            ("reads", "blockReadsOutsideWorkingDirectories")
        };
        let why = format!(
            "it {does} {}, which is outside the project, and your settings close that (`permissions.{setting}`). \
             Only a folder that you add is open, with `--add-dir`",
            file.shown
        );
        Some(Finding::new(Answer::Deny, why))
    }

    /// Keys and logins, which the sandbox hides too. Only a rule that names the file opens one.
    fn private(self, mode: PermissionMode, file: &FileUse) -> Option<Finding> {
        // `bypass` leaves the sandbox on, and that hides them. Where nothing holds a command, or
        // when it gave a reason to leave, there is no wall to go round.
        if mode == PermissionMode::Bypass && (!self.engine.sandbox.works || self.leaves) {
            return None;
        }
        // It can be a text, as in code that writes the settings of SSH. So that is a question, in `guarded`.
        if file.in_code {
            return None;
        }
        let is_blocked =
            |spot: &Spot| spot.both().any(|path| self.engine.places.is_blocked(path)).then_some(());
        if !file.writes && !file.names && self.any_spot(file, is_blocked).is_some() {
            return Some(Finding::new(Answer::Deny, format!("it reads {}, {BLOCKED}", file.shown)));
        }
        self.any_spot(file, |spot| {
            let places = &self.engine.places;
            let is_private =
                |path| if file.writes { places.is_private(path) } else { places.is_private_to_read(path) };
            let inside = spot.both().any(is_private);
            (inside && self.file_rule(Behavior::Allow, spot, file.writes, true).is_none()).then_some(())
        })?;
        let is_shut = |spot: &Spot| spot.both().any(|path| self.engine.places.is_shut(path)).then_some(());
        let why = if self.any_spot(file, is_shut).is_some() {
            format!("it uses {}, which your settings keep from being read (`sandbox.unreadable`)", file.shown)
        } else {
            format!(
                "it uses {}, where keys and logins are kept. No rule of yours names that file, and \
                 `sandbox.readable` doesn't open it",
                file.shown
            )
        };
        Some(Finding::new(Answer::Deny, why))
    }

    /// Places that the settings keep as they are. The sandbox holds commands to that, so one that
    /// says it would change them can't work there. For everything else it takes a yes, in `bypass`
    /// too where there are no walls.
    fn kept(self, mode: PermissionMode, file: &FileUse, in_sandbox: bool) -> Option<Finding> {
        let is_kept = |spot: &Spot| self.engine.keeps(spot).then_some(());
        let is_shut = |spot: &Spot| spot.both().any(|path| self.engine.places.is_shut(path)).then_some(());
        // `private` refuses it everywhere else.
        let is_open = mode == PermissionMode::Bypass && !in_sandbox && !file.names;
        if is_open && self.any_spot(file, is_shut).is_some() {
            let why = format!(
                "it uses {}, which your settings keep from being read (`sandbox.unreadable`)",
                file.shown
            );
            return Some(self.closed_by_settings(why));
        }
        let is_blocked =
            |spot: &Spot| spot.both().any(|path| self.engine.places.is_blocked(path)).then_some(());
        if is_open && !file.writes && self.any_spot(file, is_blocked).is_some() {
            // The one thing that full access asks about because of a setting, as in Claude Code:
            // <https://code.claude.com/docs/en/permission-modes#actions-no-mode-auto-approves>.
            let finding = self.closed_by_settings(format!("it reads {}, {BLOCKED}", file.shown));
            return Some(finding.at_least(AnsweredBy::Person).that_stays(true));
        }
        if !file.writes || self.any_spot(file, is_kept).is_none() {
            return None;
        }
        let why =
            format!("it changes {}, which your settings keep as it is (`sandbox.readOnly`)", file.shown);
        if in_sandbox || mode == PermissionMode::Plan {
            return Some(Finding::new(Answer::Deny, why));
        }
        if mode != PermissionMode::Bypass {
            return Some(Finding::new(Answer::Ask, why).at_least(AnsweredBy::Hook));
        }
        // A tool of ours is no way round the walls.
        let holds = self.engine.sandbox.works && !self.leaves;
        Some(if holds { Finding::new(Answer::Deny, why) } else { self.closed_by_settings(why) })
    }

    /// A place that the settings close, in full access and without walls. Our own tools keep away from it, and a command
    /// runs.
    fn closed_by_settings(self, why: String) -> Finding {
        Finding::new(if self.shows_edit { Answer::Deny } else { Answer::Ask }, why)
    }

    /// Places where a question is asked whatever the rules allow.
    fn guarded(self, file: &FileUse) -> Option<Finding> {
        if self.any_spot(file, |spot| spot.both().any(paths::is_elsewhere).then_some(())).is_some() {
            return Some(Finding::new(
                Answer::Ask,
                format!("it uses {}, which is on another computer", file.shown),
            ));
        }
        let named = |spot: &Spot| self.file_rule(Behavior::Allow, spot, file.writes, true);
        if file.writes {
            let guard = self.any_spot(file, |spot| {
                let guard = paths::guarded(spot, &self.engine.places)?;
                (guard == Guard::Always || named(spot).is_none()).then_some(guard)
            })?;
            let why = match guard {
                Guard::Always => {
                    format!("it changes {}, which can start programs or decide what is allowed", file.shown)
                }
                Guard::UnlessNamed => {
                    format!("it changes {}, which tells the agent what to do", file.shown)
                }
            };
            let finding = Finding::new(Answer::Ask, why).at_least(AnsweredBy::Hook);
            return Some(if guard == Guard::Always { finding } else { finding.about(file) });
        }
        if file.names {
            return None;
        }
        let is_opened =
            |spot: &Spot| self.engine.places.is_opened_itself(&spot.real) || named(spot).is_some();
        self.any_spot(file, |spot| (spot.both().any(paths::is_secret) && !is_opened(spot)).then_some(()))
            .map(|()| {
                if file.in_code {
                    return self.named_in_code(file);
                }
                Finding::new(
                    Answer::Ask,
                    format!("it reads {}, which can hold keys or passwords", file.shown),
                )
                .about(file)
            })
            .or_else(|| self.keys_inside(file))
    }

    /// Whether code names a place of keys and logins that no rule or setting opens.
    fn names_closed(self, file: &FileUse) -> bool {
        let is_closed = |spot: &Spot| {
            let is_private = spot.both().any(|path| self.engine.places.is_private_to_read(path));
            let is_opened = || self.file_rule(Behavior::Allow, spot, false, true).is_some();
            (is_private && !is_opened()).then_some(())
        };
        file.in_code && self.any_spot(file, is_closed).is_some()
    }

    /// A file with keys that stands in code.
    fn named_in_code(self, file: &FileUse) -> Finding {
        let name = &file.shown;
        let finding = if !self.names_closed(file) {
            let why = format!("its code names {name}, which can hold keys or passwords");
            Finding::new(Answer::Ask, why).about(file)
        } else if self.engine.sandbox.works && !self.goes_out {
            let kept = "where keys and logins are kept. The sandbox keeps that closed, also after a yes";
            Finding::new(Answer::Ask, format!("its code names {name}, {kept}"))
        } else {
            let kept = "where keys and logins are kept, and after a yes it can read that";
            // No other model opens such a place.
            Finding::new(Answer::Ask, format!("its code names {name}, {kept}")).at_least(AnsweredBy::Hook)
        };
        // For a judge it is what it always was: the whole command stands beside it.
        let for_judge = Some(format!("it reads {name}, which can hold keys or passwords").into());
        Finding { for_judge, ..finding }
    }

    fn by_mode(self, mode: PermissionMode, file: &FileUse) -> Finding {
        let places = &self.engine.places;
        let held = self.engine.sandbox.works && self.engine.sandbox.auto_allow;
        let fine = |inside: &dyn Fn(&Path) -> bool| match &file.place {
            Where::At(spots) => spots.iter().all(|spot| inside(&spot.real)),
            Where::Below(spots) => !file.writes && spots.iter().all(|spot| inside(&spot.real)),
            Where::Listed(files) => !file.writes && files.folders.iter().all(|folder| inside(folder)),
            Where::Unknown => false,
        };
        if !file.writes {
            // The sandbox hides the folders with keys, and shows these names to any command.
            if held && file.only_names && !self.goes_out {
                return Finding::new(Answer::Fine, "it only shows names");
            }
            if !fine(&|path| places.may_read(path)) {
                let why = match file.place {
                    Where::Unknown => {
                        format!(
                            "it reads {}, but the exact file is unknown until the command runs",
                            file.shown
                        )
                    }
                    _ => format!("it reads {}, which is outside the project", file.shown),
                };
                return Finding::new(Answer::Ask, why).about(file);
            }
            let refused = if self.engine.sandbox.works { None } else { self.refused_below(file) };
            return refused.unwrap_or_else(|| Finding::new(Answer::Fine, "it only reads in the project"));
        }
        let edits = matches!(mode, PermissionMode::AcceptEdits | PermissionMode::Auto);
        let in_reach = |path: &Path| {
            if self.is_command { places.is_for_commands(path) } else { places.in_project(path) }
        };
        if edits && fine(&in_reach) {
            return Finding::new(Answer::Fine, "this mode allows changes in the project");
        }
        if held && file.is_renewed {
            return Finding::new(Answer::Fine, "a tool fills that folder again");
        }
        // A project can lie in there too, and that is no temporary file.
        if (edits || held) && fine(&|path| places.in_temp(path) && !in_reach(path)) {
            return Finding::new(Answer::Fine, "it writes to the folder for temporary files");
        }
        let why = match &file.place {
            Where::Unknown | Where::Below(_) | Where::Listed(_) => {
                format!("it changes {}, but the exact file is unknown until the command runs", file.shown)
            }
            Where::At(_) if fine(&in_reach) && self.shows_edit => {
                let finding = Finding::new(Answer::Ask, "this mode asks before changing files");
                return Finding { by_mode: true, ..finding }.about(file);
            }
            Where::At(_) if fine(&in_reach) => {
                format!("this command changes {}, {BY_MODE}", file.shown)
            }
            Where::At(spots) => match spots.iter().find_map(|spot| places.wide_around(&spot.real)) {
                Some((place, around)) => {
                    format!(
                        "it changes {place}, and in {around} no command changes anything without your yes"
                    )
                }
                None => format!("it changes {}, which is outside the project", file.shown),
            },
        };
        Finding::new(Answer::Ask, why).about(file)
    }

    /// A folder that is read through can hold a file that a rule refuses. The sandbox hides it;
    /// without one, a person has to know.
    fn refused_below(self, file: &FileUse) -> Option<Finding> {
        if file.names || file.via == Via::Perhaps {
            return None;
        }
        let (searched, names) = match &file.place {
            Where::At(spots) | Where::Below(spots) => {
                (spots.iter().map(|spot| spot.real.clone()).collect::<Vec<_>>(), &[][..])
            }
            Where::Listed(files) => (files.folders.clone(), files.names.as_slice()),
            Where::Unknown => return None,
        };
        // A search for `*.rs` doesn't find a refused `.env`.
        let found = |place: &PathBuf| {
            let name = place.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            names.is_empty()
                || place.is_dir()
                || names.iter().any(|wanted| Pattern::read(wanted).matches(&name, true))
        };
        let folders: Vec<PathBuf> = searched.into_iter().filter(|path| path.is_dir()).collect();
        if folders.is_empty() {
            return None;
        }
        let refused = self.engine.refused_in(&folders);
        let inside = refused.files.iter().find(|place| found(place));
        let why = if let Some(inside) = inside {
            let rule = self.engine.refusal(&Spot::new(inside), false);
            let rule = rule.map(|rule| format!(" `{}`", rule.text)).unwrap_or_default();
            format!("it also reads {}, which your rule{rule} refuses", inside.display())
        } else {
            let unseen = refused.unseen?;
            format!(
                "it reads more files than can be checked against your rules, such as those in {}",
                unseen.display()
            )
        };
        Some(Finding::new(Answer::Ask, why))
    }

    /// A refused file that Git has, and that this command can show out of the repository. The sandbox hides only the one
    /// on the disk. Where nobody can tell which repository it is or what that has, it counts as one that has the file.
    fn refused_in_git(self, part: &Judged) -> Option<Finding> {
        let named = part.shows_history.as_ref()?;
        let rule = self.rules(Behavior::Deny).find(|ready| {
            matches!(ready.rule.covers, Covers::File { changes: false, .. }) && ready.path.is_some()
        })?;
        let unclear = |what: &str| {
            let why = format!("{what}, and your rule `{}` refuses files that it may show", rule.rule.text);
            Some(Finding::by(Answer::Ask, why, &rule.rule).at_least(AnsweredBy::Hook))
        };
        let Some(folders) = part.cwds.0.as_ref().filter(|_| !part.takes_another_repository) else {
            return unclear("nobody can tell which repository Git takes here");
        };
        let mut tops: Vec<PathBuf> =
            folders.iter().filter_map(|folder| paths::repository(&paths::real(folder))).collect();
        tops.sort();
        tops.dedup();
        let is_shown =
            |file: &&PathBuf| named.is_empty() || named.iter().any(|place| file.starts_with(place));
        for top in &tops {
            let found = self.engine.refused_in_index(top);
            if let Some(file) = found.as_ref().and_then(|found| found.files.iter().find(is_shown)) {
                let rule = self.engine.refusal(&Spot::new(file), false).unwrap_or(&rule.rule);
                let why = format!(
                    "it can show {} out of the repository, which your rule `{}` refuses",
                    file.display(),
                    rule.text
                );
                return Some(Finding::by(Answer::Ask, why, rule).at_least(AnsweredBy::Hook));
            }
            if found.is_none_or(|found| found.are_more) {
                return unclear("nobody can tell which files the repository has");
            }
        }
        None
    }

    /// A folder whose files are shown, or searched for keys, with a file of keys at its top.
    fn keys_inside(self, file: &FileUse) -> Option<Finding> {
        if file.names || file.via == Via::Perhaps || file.partly && !file.finds_keys {
            return None;
        }
        let spots = match &file.place {
            Where::At(spots) | Where::Below(spots) => spots,
            Where::Listed(files) if !files.secrets => return None,
            Where::Listed(_) => {
                let why = "it shows every file it is given, and files with keys can be among them";
                return Some(Finding::new(Answer::Ask, why));
            }
            Where::Unknown => return None,
        };
        let opened =
            |path: &PathBuf| self.file_rule(Behavior::Allow, &Spot::new(path), false, true).is_some();
        let found =
            spots.iter().filter(|spot| spot.real.is_dir()).find_map(|spot| paths::secret_in(&spot.real))?;
        if opened(&found) {
            return None;
        }
        let name = found.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        Some(Finding::new(
            Answer::Ask,
            format!("it goes through {name} too, which can hold keys or passwords"),
        ))
    }

    fn any_spot<T>(self, file: &FileUse, check: impl Fn(&Spot) -> Option<T>) -> Option<T> {
        match &file.place {
            Where::At(spots) | Where::Below(spots) => spots.iter().find_map(check),
            Where::Listed(_) => None,
            Where::Unknown => None,
        }
    }

    fn all_spots<T>(self, file: &FileUse, check: impl Fn(&Spot) -> Option<T>) -> Option<T> {
        let Where::At(spots) = &file.place else { return None };
        let mut first = None;
        for spot in spots {
            let found = check(spot)?;
            first.get_or_insert(found);
        }
        first
    }

    // ---- Web pages

    fn page(self, call: &Call<'_>, url: &str) -> Finding {
        let host = host(url);
        let site = |behavior: Behavior, named: bool| {
            self.rules(behavior).find(|ready| match &ready.rule.covers {
                Covers::Site { tool, host: wanted } => {
                    tool == call.tool
                        && host.as_ref().is_some_and(|host| wanted.fits(host, behavior != Behavior::Allow))
                        && !(named && wanted.has_wildcard())
                }
                _ => false,
            })
        };
        if let Some(ready) = site(Behavior::Deny, false) {
            return refused(&ready.rule);
        }
        if let Some(ready) = site(Behavior::Ask, false) {
            return asked(&ready.rule);
        }
        if self.engine.careful {
            return self.careful();
        }
        if let Some(ready) = site(Behavior::Allow, true) {
            return allowed(&ready.rule);
        }
        if call.mode != PermissionMode::Bypass
            && host.as_deref().is_none_or(is_private)
            && call.tool != "WebSearch"
        {
            let host = host.unwrap_or_else(|| url.to_owned());
            return Finding::new(
                Answer::Ask,
                format!("it opens {host}, which is on this computer or the local network"),
            );
        }
        if let Some(ready) = site(Behavior::Allow, false) {
            return allowed(&ready.rule);
        }
        let why = match (call.tool, &host) {
            ("WebSearch", _) | (_, None) => "this mode asks before going online".into(),
            (_, Some(host)) => format!("this mode asks before connecting to {host}"),
        };
        self.mode_or_ask(call, why)
    }

    // ---- Commands

    /// `asked_for`: what it was refused in the run before.
    fn command(
        self,
        call: &Call<'_>,
        (line, cwd): (&str, &Path),
        leaves: Option<&str>,
        asked_for: &[String],
    ) -> Evaluation {
        let sandbox = &self.engine.sandbox;
        let refuse = |why: &str| evaluation(Finding::new(Answer::Deny, why), None, None);
        if sandbox.required && !sandbox.works {
            return refuse("commands must run in the sandbox, and it doesn't work on this computer");
        }
        if line.trim().is_empty() {
            return refuse("the command is empty");
        }
        let for_tool = self.for_tool(call);
        if let Some(finding) = for_tool.as_ref().filter(|finding| finding.level == Answer::Deny) {
            return evaluation(finding.clone(), None, None);
        }
        let judged = match self.engine.judged(line, cwd) {
            Ok(judged) => judged,
            Err(why) => return self.unreadable(call, line, leaves, asked_for, &why),
        };
        let is_excluded = !judged.is_empty() && judged.iter().all(|part| self.excluded(part));
        // Where no reason counts, what the settings name leaves without one.
        let leaves =
            leaves.filter(|_| sandbox.works && !(is_excluded && !sandbox.may_leave && sandbox.excluded_may));
        let goes_out = leaves.is_some() || judged.iter().any(|part| self.leaves(part));
        let view = Self { leaves: leaves.is_some(), goes_out, is_excluded, ..self };
        let again = (sandbox.works && leaves.is_none()).then(|| view.again(&judged, asked_for)).flatten();
        let finding = view.line(call.mode, line, &judged, leaves);
        // A rule that asks about the tool doesn't know the hosts that a yes opens.
        let for_tool = for_tool.map(|asks| match view.opening(&judged, finding.opens.clone()) {
            Some(opening) => Finding { why: with_more(asks.why, Some(&opening.why)), ..asks },
            None => asks,
        });
        let finding = stricter(for_tool, finding);
        let finding = stricter(again, finding);
        let hold = view.hold(call.mode, &judged, asked_for);
        let can_offer = finding.level == Answer::Ask
            && !finding.destructive
            && leaves.is_none()
            && call.mode != PermissionMode::DontAsk
            && self.extra.is_none();
        let offer = can_offer.then(|| view.offer_for_command(call.mode, line, &judged)).flatten();
        let facts = self.facts(call, &finding, Some(&judged));
        Evaluation { facts, ..self.ends(finding, Some(hold), offer) }
    }

    /// For the judge. Nothing in them is in the words of the agent, except the names in a command.
    fn facts(self, call: &Call<'_>, finding: &Finding, judged: Option<&[Judged]>) -> Option<Facts> {
        if call.mode != PermissionMode::Auto || finding.level != Answer::Ask {
            return None;
        }
        let deed = |part: &Judged| Deed {
            leaves_sandbox: self.leaves(part),
            outside: self.leaves(part).then(|| sentence(&self.why_outside(part))),
            ..deeds::of(part, judged.unwrap_or_default(), &self.engine.places)
        };
        Some(Facts {
            why: sentence(finding.for_judge.as_deref().unwrap_or(&finding.why)),
            does: judged.map(|judged| judged.iter().map(deed).collect()),
        })
    }

    /// The worst of all parts of a line.
    fn line(self, mode: PermissionMode, line: &str, judged: &[Judged], leaves: Option<&str>) -> Finding {
        let mut worst: Option<Finding> = None;
        let mut asks: Vec<(usize, Finding)> = Vec::new();
        // What someone allowed in all projects says nothing about a program that this one names.
        let whole = self.whole_line(line, judged.iter().any(|part| part.by_project));
        let chains = Chains::default();
        for (index, part) in judged.iter().enumerate() {
            let finding = self.part(mode, judged, index, whole, &chains);
            if finding.level == Answer::Ask {
                asks.push((index, finding.clone()));
            }
            if worst.as_ref().is_none_or(|worst| finding.level > worst.level) {
                worst = Some(if judged.len() > 1 && finding.level == Answer::Deny {
                    Finding { why: name_the_part(&part.shown, &finding.why), ..finding }
                } else {
                    finding
                });
            } else if finding.rule.is_some()
                && worst.as_ref().is_some_and(|worst| worst.level == Answer::Fine)
            {
                // A rule says more than "it only reads".
                worst = Some(finding);
            }
        }
        asks.retain(|(_, finding)| self.counts(finding));
        if asks.is_empty() {
            // No question of this mode is left.
            worst = worst.filter(|worst| worst.level != Answer::Ask);
        }
        // One yes opens all of them, so one question names all of them. Outside everything is open.
        let mut opens = Opens::default();
        if !judged.iter().any(|part| self.leaves(part)) {
            asks.iter().for_each(|(_, finding)| opens.join(&finding.opens));
        }
        // One yes is for all of them, so all of them say what it takes.
        let destructive = asks.iter().any(|(_, finding)| finding.destructive);
        let answered_by = asks.iter().map(|(_, finding)| finding.answered_by).max().unwrap_or_default();
        if worst.as_ref().is_some_and(|worst| worst.level == Answer::Ask) {
            let for_judge = asks.first().map(|(index, first)| {
                let why = first.for_judge.as_deref().unwrap_or(&first.why);
                match judged {
                    [_] => why.to_owned().into(),
                    _ => name_the_part(&judged[*index].shown, why).into(),
                }
            });
            asks.sort_by_key(|(index, finding)| std::cmp::Reverse(self.weight(&judged[*index], finding)));
            let why = self.about_all(mode, judged, &asks, &opens);
            let help = asks.iter().find_map(|(_, finding)| finding.help.as_deref());
            let why = help.map_or(why.clone(), |help| format!("{} {help}", sentence(&why)));
            // A rule that asks isn't forgotten because another part is worse.
            let rule = asks.iter().find_map(|(_, finding)| finding.rule.clone());
            let stays = asks.iter().any(|(_, finding)| finding.stays);
            worst = asks.into_iter().next().map(|(_, first)| Finding {
                why,
                for_judge,
                rule,
                stays,
                opens,
                ..first
            });
        }
        let mut finding = worst.unwrap_or_else(|| Finding::new(Answer::Fine, "it does nothing"));
        if finding.level != Answer::Fine {
            finding.destructive |= destructive;
            finding = finding.at_least(answered_by);
        }
        if finding.level == Answer::Deny || mode == PermissionMode::Bypass && self.engine.sandbox.may_leave {
            return finding;
        }
        if leaves.is_none()
            && let Some(torn) = self.torn(judged).filter(|_| mode != PermissionMode::Bypass)
        {
            return torn;
        }
        let goes_out =
            leaves.is_some() || mode != PermissionMode::Bypass && judged.iter().any(|part| self.leaves(part));
        if !goes_out {
            return finding;
        }
        // One yes lets the whole line out, so it has to be good enough for each part of it.
        let started = judged.iter().find_map(|part| starts(part, &self.engine.places));
        let answered_by = finding.answered_by.max(self.let_out_by(judged));
        if let Some(reason) = leaves {
            let (level, why) = if !self.engine.sandbox.may_leave {
                (Answer::Deny, self.stays().to_owned())
            } else if mode == PermissionMode::Plan {
                (Answer::Deny, PLANS_STAY.to_owned())
            } else {
                let why = format!("{LEAVES}{AND_THERE}: “{}”", reason.trim());
                let more = [started, self.opened_by_a_yes(judged)];
                (Answer::Ask, more.iter().fold(why, |why, more| with_more(why, more.as_deref())))
            };
            let (destructive, for_judge) = (finding.destructive, Some(LEAVES.into()));
            return Finding { destructive, answered_by, for_judge, ..Finding::new(level, why) };
        }
        // A yes, or a rule, to leave the sandbox was for one part. The others would go with it.
        let more_go = judged.iter().any(|part| self.goes_along(part));
        match finding.level {
            _ if more_go && mode == PermissionMode::Plan => Finding::new(Answer::Deny, PLANS_STAY_APART),
            Answer::Fine if more_go => {
                let why = "part of this command must run outside the sandbox, so the rest runs there too";
                Finding::new(Answer::Ask, with_more(why.into(), started.as_deref())).at_least(answered_by)
            }
            Answer::Ask => finding.at_least(answered_by),
            _ => finding,
        }
    }

    /// What a yes to leave the sandbox opens, when code names it.
    fn opened_by_a_yes(self, judged: &[Judged]) -> Option<String> {
        judged.iter().find_map(|part| {
            let file = part.files.iter().find(|file| self.names_closed(file))?;
            let why = self.named_in_code(file).why;
            Some(if judged.len() == 1 { why } else { name_the_part(&part.shown, &why) })
        })
    }

    /// What this command may read although it was never said that it may, because the sandbox hides keys, logins and
    /// what a rule refuses. This line runs outside, so there it would find them.
    fn finds_it_open(self, part: &Judged) -> Option<Finding> {
        // Of the others nobody can say what they read, and a question for them says so.
        if !self.goes_out || self.leaves(part) || part.effect == Effect::Unsure {
            return None;
        }
        let mut read =
            part.files.iter().filter(|file| !file.writes && !file.names && file.via != Via::Perhaps);
        read.find_map(|file| {
            let why = match &file.place {
                Where::Unknown => {
                    format!(
                        "it reads {}, and outside the sandbox that can be a file with keys or logins",
                        file.shown
                    )
                }
                Where::At(spots) | Where::Below(spots) => {
                    let inside = spots.iter().find_map(|spot| self.engine.places.private_below(&spot.real));
                    let Some(inside) = inside else { return self.refused_below(file) };
                    let what = if self.engine.places.is_shut(inside) {
                        "which your settings keep from being read (`sandbox.unreadable`)"
                    } else if self.engine.places.is_blocked(inside) {
                        BLOCKED
                    } else {
                        "where keys and logins are kept"
                    };
                    format!(
                        "it goes through {}, and outside the sandbox that opens {}, {what}",
                        file.shown,
                        inside.display()
                    )
                }
                Where::Listed(_) => return self.refused_below(file),
            };
            Some(Finding::new(Answer::Ask, why))
        })
        // No other model opens such a place.
        .map(|finding| finding.at_least(AnsweredBy::Hook))
    }

    /// Whether this one is the command that leaves the sandbox, or is started by it, as by `sudo`. Every other one
    /// could run by itself.
    fn leaves_itself(self, all: &[Judged], index: usize) -> bool {
        let outer = |part: &&Judged| part.outer.and_then(|(outer, _)| all.get(outer));
        std::iter::successors(all.get(index), outer).take(all.len()).any(|part| self.leaves(part))
    }

    /// Whether this one can only run outside the sandbox that is there.
    fn leaves(self, part: &Judged) -> bool {
        let sandbox = &self.engine.sandbox;
        sandbox.works && (part.needs.outside.is_some() || self.excluded(part) || self.moves_git(part))
    }

    /// Files that say where Git finds its settings. The sandbox never opens them.
    fn moves_git(self, part: &Judged) -> bool {
        part.files
            .iter()
            .filter(|file| file.writes)
            .any(|file| self.any_spot(file, |spot| spot.both().any(paths::moves_git).then_some(())).is_some())
    }

    /// Where the line runs, now or after a yes.
    fn hold(self, mode: PermissionMode, judged: &[Judged], asked_for: &[String]) -> Hold {
        let sandbox = &self.engine.sandbox;
        if !sandbox.works || self.leaves {
            return Hold::Outside;
        }
        let closed: Vec<PathBuf> = judged.iter().flat_map(|part| self.closed(part)).collect();
        // In `bypass` nobody saw the question. Without a reason a line stays in the sandbox,
        // unless all it does has to be outside and changes no place that is closed.
        let goes_out = judged.iter().any(|part| self.leaves(part))
            && (mode != PermissionMode::Bypass
                || closed.is_empty()
                    && !judged.iter().any(|part| self.goes_along(part) || self.moves_git(part)));
        if goes_out {
            return Hold::Outside;
        }
        let mut also_writable = match mode {
            PermissionMode::Plan => Vec::new(),
            // Where nothing may leave, a reason does nothing either, and nobody is asked about a place.
            PermissionMode::Bypass if !self.engine.sandbox.may_leave => Vec::new(),
            // Whoever chose it said yes to what a command names. What destroys is a slip until it has a reason.
            PermissionMode::Bypass => {
                let named = judged.iter().filter(|part| part.destroys.is_none());
                named.flat_map(|part| self.closed(part)).collect()
            }
            _ => closed,
        };
        also_writable.sort();
        also_writable.dedup();
        Hold::Sandbox { also_writable, opens: self.opens(mode, judged, asked_for) }
    }

    /// The files a command names for changing that the sandbox keeps closed.
    fn closed(self, part: &Judged) -> Vec<PathBuf> {
        let places = &self.engine.places;
        let makes_files = makes_files(part);
        let mut closed = Vec::new();
        for file in part.files.iter().filter(|file| file.writes) {
            let Where::At(spots) = &file.place else { continue };
            let is_file = makes_files || matches!(file.via, Via::Redirect | Via::Option);
            for spot in spots {
                let is_guarded = paths::guarded(spot, places) == Some(Guard::Always);
                if is_guarded || !self.can_write(&spot.real) {
                    // Written like a folder, no file is put there for it.
                    let is_open_as_it_is = is_guarded || is_file || spot.real.exists();
                    closed.push(if is_open_as_it_is { spot.real.clone() } else { spot.real.join("") });
                }
            }
        }
        closed
    }

    /// Whether this one would leave the sandbox only because another part of the line does,
    /// though it can do anything, changes files, or reads what the sandbox would hide from it.
    fn goes_along(self, part: &Judged) -> bool {
        !self.leaves(part)
            && (part.effect == Effect::Unsure
                || part.files.iter().any(|file| file.writes)
                || self.finds_it_open(part).is_some())
    }

    /// Whether a command in the sandbox can write here in any case.
    fn can_write(self, real: &Path) -> bool {
        let places = &self.engine.places;
        places.is_for_commands(real)
            || places.in_shared_temp(real)
            || self.engine.sandbox.writable.iter().any(|folder| real.starts_with(folder))
    }

    /// A permission for exactly this line. `here`: only one that was given for this project.
    fn whole_line(self, line: &str, here: bool) -> Option<&'e Rule> {
        let line = line.trim();
        let same = |ready: &&Ready| {
            ready.rule.text.strip_prefix("Bash(").and_then(|text| text.strip_suffix(')')) == Some(line)
        };
        self.rules(Behavior::Allow).filter(|ready| ready.here || !here).find(same).map(|ready| &ready.rule)
    }

    /// One command of a line. `chains` belongs to this line.
    fn part(
        self,
        mode: PermissionMode,
        all: &[Judged],
        index: usize,
        whole: Option<&'e Rule>,
        chains: &Chains<'e>,
    ) -> Finding {
        let part = &all[index];
        let applying = |behavior: Behavior, wanted: Applies| {
            self.rules(behavior).map(|ready| &ready.rule).find(|rule| match &rule.covers {
                Covers::Command(command) => {
                    let counts = self.mode != PermissionMode::Bypass || rule.origin.level == Level::Company;
                    (wanted == Applies::Yes || counts) && self.applies(command, all, index, chains) >= wanted
                }
                _ => false,
            })
        };
        if let Some(rule) = applying(Behavior::Deny, Applies::Yes) {
            return refused(rule);
        }
        let goes_to = self.goes_to(part);
        if let Some(finding) = self.refused_hosts(&goes_to) {
            return finding;
        }
        if let Some(finding) = self.unlisted(&goes_to).filter(|_| self.is_held(part)) {
            return finding;
        }
        let over_a_disk = part.refused.as_ref().map(|why| match mode {
            PermissionMode::Bypass => {
                let asks = Finding { destructive: true, ..Finding::new(Answer::Ask, why) };
                asks.at_least(AnsweredBy::Person).that_stays(true)
            }
            _ => Finding::new(Answer::Deny, why),
        });
        if let Some(finding) = over_a_disk.as_ref().filter(|finding| finding.level == Answer::Deny) {
            return finding.clone();
        }
        let in_sandbox = self.engine.sandbox.works && !self.leaves && !self.leaves(part);
        let is_held = in_sandbox && !self.goes_out;
        if let Some(finding) = self.code_names_what_the_company_closed(part).filter(|_| !is_held) {
            return finding;
        }
        if let Some(finding) = part.files.iter().find_map(|file| {
            self.closed_by_company(file, is_held)
                .or_else(|| self.never(file))
                .or_else(|| self.private(mode, file))
        }) {
            return finding;
        }
        let kept = part.files.iter().find_map(|file| self.kept(mode, file, in_sandbox));
        if let Some(finding) = kept.as_ref().filter(|finding| finding.level == Answer::Deny) {
            return finding.clone();
        }
        // Alone it finds that place closed, so what stands beside it opens none.
        if mode != PermissionMode::Bypass
            && self.goes_out
            && !self.leaves
            && !self.leaves_itself(all, index)
            && let Some(file) = part.files.iter().find(|file| self.names_closed(file))
        {
            let why = format!(
                "its code names {}, where keys and logins are kept. Another part of this command runs outside the \
                 sandbox, where that isn't closed. Run them one by one",
                file.shown
            );
            return Finding::new(Answer::Deny, why);
        }
        let ask_about = |file: &FileUse| {
            self.any_spot(file, |spot| self.file_rule(Behavior::Ask, spot, file.writes, false))
                .filter(|_| !file.names)
        };
        // Questions that no permission and no mode lifts. The first one is told.
        let always = part.always.as_ref().map(|why| {
            let finding = Finding { destructive: true, ..Finding::new(Answer::Ask, why) };
            finding.at_least(AnsweredBy::Person).that_stays(part.critical && !self.engine.skips_critical)
        });
        let perhaps_refused = applying(Behavior::Deny, Applies::Perhaps).map(|rule| {
            let why = format!(
                "it may be what your rule `{}` refuses, and nobody can know before it runs",
                rule.text
            );
            Finding::by(Answer::Ask, why, rule)
                .at_least(AnsweredBy::Hook)
                .that_stays(rule.origin.level == Level::Company)
        });
        let careful = self.engine.careful.then(|| self.careful());
        let found_open = self.finds_it_open(part).filter(|_| mode != PermissionMode::Bypass);
        let unkept = ((part.effect != Effect::Harmless || found_open.is_some())
            && self.nothing_keeps_closed_places(all))
        .then(|| {
            let finding = Finding::new(Answer::Ask, UNKEPT).at_least(AnsweredBy::Person);
            finding.that_stays(self.engine.has_closed_by_company())
        });
        let veiled = part.files.iter().find(|file| file.veiled);
        let veiled = veiled.filter(|_| self.rules(Behavior::Deny).any(|ready| ready.path.is_some()));
        let veiled = veiled.map(|file| {
            let why =
                format!("only the command itself can tell where {} leads. A rule may block it.", file.shown);
            Finding::new(Answer::Ask, why).at_least(AnsweredBy::Hook)
        });
        let by_rule = applying(Behavior::Ask, Applies::Yes)
            .or_else(|| applying(Behavior::Ask, Applies::Perhaps))
            .or_else(|| part.files.iter().find_map(ask_about))
            .map(asked);
        let in_git = self.refused_in_git(part).filter(|_| mode != PermissionMode::Bypass);
        let guarded = part.files.iter().filter(|_| mode != PermissionMode::Bypass);
        let guarded = guarded.filter_map(|file| self.guarded(file));
        let about_hosts = self.asked_hosts(&goes_to);
        let questions = [
            over_a_disk,
            always,
            perhaps_refused,
            careful,
            unkept,
            veiled,
            by_rule,
            about_hosts,
            kept,
            found_open,
            in_git,
        ];
        let questions = questions.into_iter().flatten().chain(guarded);
        let question = together(questions.filter(|finding| self.counts(finding)));
        let rest = if mode == PermissionMode::Bypass {
            self.in_bypass(part)
        } else {
            self.part_by_mode(mode, all, index, whole)
        };
        let destructive = rest.destructive;
        let finding = stricter(question, rest);
        Finding {
            destructive: finding.level != Answer::Fine && (finding.destructive || destructive),
            ..finding
        }
    }

    /// Whether a refusal or a question is for this part of a line, and what stands before it.
    fn applies(self, rule: &'e CommandRule, all: &[Judged], index: usize, chains: &Chains<'e>) -> Applies {
        if rule.before.is_none() {
            return self.applies_alone(rule, all, index);
        }
        let mut known = chains.0.borrow_mut();
        let at = known.iter().position(|(of, _)| std::ptr::eq(*of, rule)).unwrap_or_else(|| {
            known.push((rule, self.chained(rule, all)));
            known.len() - 1
        });
        known[at].1[index]
    }

    /// For every part of a line whether the last step of `curl * | bash*` is for it, and the other ones lead there.
    /// Each step is compared with each part once, so many steps don't take longer and longer.
    fn chained(self, rule: &CommandRule, all: &[Judged]) -> Vec<Applies> {
        let mut applies: Vec<Applies> =
            (0..all.len()).map(|index| self.applies_alone(rule, all, index)).collect();
        let Some(before) = rule.before.as_deref().filter(|_| applies.iter().any(|one| *one != Applies::No))
        else {
            return applies;
        };
        let earlier = self.chained(&before.rule, all);
        for (index, part) in all.iter().enumerate() {
            if applies[index] == Applies::No {
                continue;
            }
            let printing = if before.is_piped { prints_for(all, index) } else { 0..0 };
            let leads_here = |(at, other): &(usize, &Judged)| {
                let is_same = (other.pipe.0, other.pipe.1) == (part.pipe.0, part.pipe.1);
                match before.is_piped {
                    true => is_same && other.pipe.2 < part.pipe.2 || printing.contains(at),
                    false => *at < index && other.pipe.0 == part.pipe.0,
                }
            };
            let leads = all.iter().enumerate().filter(leads_here).map(|(at, _)| earlier[at]).max();
            applies[index] = applies[index].min(leads.unwrap_or(Applies::No));
        }
        applies
    }

    /// The same without what has to stand before it.
    fn applies_alone(self, rule: &CommandRule, all: &[Judged], index: usize) -> Applies {
        let (part, home) = (&all[index], self.engine.places.home.as_deref());
        let mut own = rule.touches(part, home);
        // `sudo rm x` was taken apart. A rule can be about both together.
        let outer = |part: &&Judged| {
            part.outer.filter(|(_, from)| *from != usize::MAX).and_then(|(outer, _)| all.get(outer))
        };
        for outer in std::iter::successors(outer(&part), outer).take(all.len()) {
            if own == Applies::Yes {
                break;
            }
            let words = [&outer.words[..outer.words.len().min(1)], &part.words].concat();
            let path = [&outer.path[..outer.path.len().min(1)], &part.path].concat();
            own = own.max(rule.touches(&part.with_words(words, path), home));
        }
        own
    }

    /// The settings close a place, and this line runs without the walls that keep it so.
    fn nothing_keeps_closed_places(self, all: &[Judged]) -> bool {
        let has_closed = self.engine.places.closes_any() || !self.engine.kept.is_empty();
        has_closed && (!self.engine.sandbox.works || self.leaves || all.iter().any(|part| self.leaves(part)))
    }

    /// `bypass` takes away the questions. The settings about leaving the sandbox still hold.
    fn in_bypass(self, part: &Judged) -> Finding {
        if self.leaves(part) && !self.may_go(part) {
            return Finding::new(Answer::Deny, self.stays());
        }
        Finding::new(Answer::Fine, "nothing is asked in this mode")
    }

    fn part_by_mode(
        self,
        mode: PermissionMode,
        all: &[Judged],
        index: usize,
        whole: Option<&'e Rule>,
    ) -> Finding {
        let part = &all[index];
        let plan = mode == PermissionMode::Plan;
        if let Some(file) =
            part.files.iter().find(|file| plan && file.writes && !self.is_for_the_sandbox(file))
        {
            return Finding::new(Answer::Deny, format!("it changes {}, {WHILE_PLANNING}", file.shown));
        }
        let (rule, named) = match (whole, self.permission(all, index, self.leaves(part))) {
            (Some(rule), _) => (Some(rule), true),
            (None, Some((rule, named))) => (Some(rule), named),
            (None, None) => (None, false),
        };
        if let Some(why) = &part.destroys
            && whole.is_none()
            && !rule.is_some_and(names_destruction)
            && !self.takes_back(all, index)
        {
            if plan {
                return Finding::new(Answer::Deny, format!("{why}, {WHILE_PLANNING}"));
            }
            // A rule that doesn't name this opens hosts for it only where it covers every word.
            let covers = rule.filter(|_| part.uncovered.is_none() && part.hidden.is_none());
            let by = covers.map(|rule| Permitted { rule, everything: false });
            let (opens, help) = self.shut_for(all, index, by);
            return Finding { destructive: true, opens, help, ..Finding::new(Answer::Ask, why) };
        }
        // What it starts there could be anybody's, so no rule lets it go there for good.
        let mut starts = if self.leaves(part) { starts(part, &self.engine.places) } else { None };
        if starts.is_some() && has_compose_files(part) {
            match self.unchanged(all, index) {
                Ok(rule) => return allowed(rule),
                Err(changed) => starts = starts.map(|starts| with_more(starts, changed.as_deref())),
            }
        }
        let only_once = rule
            .filter(|_| self.leaves(part) && starts.is_none())
            .and_then(|rule| self.only_once(part, rule));
        let help = match (rule, &starts, only_once) {
            (Some(rule), Some(_), _) => Some(format!(
                "{} rule `{}` doesn't cover what the project starts out there. Only a yes each time does, or full access",
                capitalized(whose(rule)),
                rule.text
            )),
            (Some(rule), None, Some(why)) => Some(format!(
                "{} rule `{}` doesn't cover it here, because {why}. Only a yes each time does, or full access",
                capitalized(whose(rule)),
                rule.text
            )),
            (None, ..) if self.leaves(part) => self.names_no_way_out(all, index),
            _ => None,
        };
        let rule = rule.filter(|_| starts.is_none() && only_once.is_none());
        let everything = whole.is_some()
            || matches!(rule.map(|rule| &rule.covers), Some(Covers::Command(command)) if command.everything);
        let rule =
            rule.filter(|_| everything || part.uncovered.is_none() && (part.hidden.is_none() || named));
        if self.leaves(part) {
            return Finding { help, ..self.leaving(mode, part, rule, starts.as_deref()) };
        }
        if plan && part.needs.installs {
            return Finding::new(Answer::Deny, format!("it installs packages, {WHILE_PLANNING}"));
        }
        let (shut, help) = self.shut_for(all, index, rule.map(|rule| Permitted { rule, everything }));
        let found = self.inside(mode, part, rule, whole.is_some(), everything);
        let found = if shut.is_empty() { found } else { Finding { help: help.clone(), ..found } };
        let opening = self.opening(std::slice::from_ref(part), shut);
        match opening.map(|opening| Finding { help, ..opening }) {
            // The hosts say that it goes online, and a file is a question of its own.
            Some(opening) if found.level == Answer::Ask && found.file.is_some() => {
                Finding { opens: opening.opens, ..found }
            }
            Some(opening) if found.level != Answer::Deny => opening.at_least(found.answered_by),
            _ => found,
        }
    }

    /// A rule that covers this command and doesn't say that it may leave the sandbox, with one that does.
    fn names_no_way_out(self, all: &[Judged], index: usize) -> Option<String> {
        let part = &all[index];
        let (rule, _) = self.permission(all, index, false)?;
        let (whose, text) = (capitalized(whose(rule)), &rule.text);
        if let Some(Outside::Near(host)) = &part.needs.outside {
            return Some(format!(
                "{whose} rule `{text}` doesn't name {host}, which is in your own network. One that does allows it"
            ));
        }
        // `git push` and not all of Git.
        let counts = [2, 1, 3].into_iter().filter(|count| *count <= part.path.len());
        let names = counts.map(|count| part.path[..count].join(" "));
        let fitting = names
            .map(|name| format!("Bash({name}:*)"))
            .find(|text| self.try_out(text).is_some_and(|ready| self.opens_the_way(&ready.rule, part)))?;
        Some(format!(
            "{whose} rule `{text}` doesn't let it leave the sandbox. `{fitting}` in your own settings does"
        ))
    }

    /// Why a rule for Cargo doesn't let it out of the sandbox this time. Fetching alone runs no code of a crate.
    fn only_once(self, part: &Judged, rule: &Rule) -> Option<&'static str> {
        const FETCH: [&str; 7] = ["fetch", "update", "add", "generate-lockfile", "vendor", "search", "info"];
        if part.needs.outside != Some(Outside::Crates) {
            return None;
        }
        let words: Vec<String> = part.words.iter().skip(1).map(Word::shown).collect();
        if !part.path.get(1).is_some_and(|command| FETCH.contains(&command.as_str())) {
            return Some("code of a crate would run out there");
        }
        // `--config build.rustc="./x"` names a program.
        if words.iter().any(|word| word.starts_with("--config")) {
            return Some("its words change the settings of Cargo");
        }
        if (self.engine.busy.0)() {
            return Some("another command still runs in the sandbox and could change those settings");
        }
        if !rule.is_brought() {
            return None;
        }
        let names_one = |word: &String| {
            word.contains("://")
                || ["--git", "--registry", "--index"].iter().any(|option| word.starts_with(option))
        };
        let folders = part.cwds.0.as_deref().unwrap_or_default();
        let is_usual = !folders.is_empty()
            && !words.iter().any(names_one)
            && !folders.iter().any(|folder| ways::names_other_crates(folder, &self.engine.places));
        (!is_usual).then_some("the project names another place for crates than crates.io")
    }

    fn compose_files(self, all: &[Judged], index: usize) -> Result<Vec<Unchanged>, Option<String>> {
        let world = compose::World {
            places: &self.engine.places,
            variable: &*self.engine.variables.0,
            can_write: &|path| self.can_write(path),
        };
        compose::files(all, index, &world)
    }

    /// The rule that covers this one because the files that decide it are the same. Or what has changed since
    /// somebody said yes.
    fn unchanged(self, all: &[Judged], index: usize) -> Result<&'e Rule, Option<String>> {
        let part = &all[index];
        if part.uncovered.is_some() || part.hidden.is_some() {
            return Err(None);
        }
        let files = self.compose_files(all, index)?;
        let mut changed = None;
        for ready in self.rules(Behavior::Allow) {
            let Covers::Unchanged { files: then, command } = &ready.rule.covers else { continue };
            if command.allows(part, self.base_of(&ready.rule)).is_none() {
                continue;
            }
            if *then == files && (self.engine.busy.0)() {
                let why = "another command still runs in the sandbox and could change its files";
                return Err(Some(why.into()));
            }
            if *then == files {
                return Ok(&ready.rule);
            }
            let is_other = |file: &&Unchanged| !then.contains(file);
            let was_there = |file: &Unchanged| then.iter().any(|then| then.name == file.name);
            changed = match files.iter().find(is_other) {
                Some(file) if was_there(file) => Some((&file.name, "has changed")),
                Some(file) => Some((&file.name, "is new")),
                None => then.iter().find(|file| !files.contains(file)).map(|file| (&file.name, "is gone")),
            };
        }
        Err(changed.map(|(name, how)| format!("`{name}` {how} since you allowed it")))
    }

    /// What holds for one command that stays where it is.
    fn inside(
        self,
        mode: PermissionMode,
        part: &Judged,
        rule: Option<&'e Rule>,
        is_whole: bool,
        everything: bool,
    ) -> Finding {
        let plan = mode == PermissionMode::Plan;
        if let Some(rule) = rule {
            // The rule is about the command. Where its output goes is another matter.
            let more = part.files.iter().filter(|file| match file.via {
                Via::Redirect => !is_whole,
                // An option for a file in the project belongs to the command.
                Via::Option => !everything && !self.is_close(file),
                // `Bash(cp:*)` was made for the sandbox. Out of it leads only a rule with the file.
                Via::Argument => {
                    file.writes && self.engine.sandbox.works && !names_file(rule, file) && !self.reaches(file)
                }
                Via::Perhaps => false,
            });
            let more =
                more.map(|file| self.file(mode, file, None)).find(|finding| finding.level != Answer::Fine);
            return match more {
                Some(finding) => self.unless_held(mode, part, finding),
                None if plan && part.effect == Effect::Unsure && !self.engine.sandbox.works => {
                    Finding::new(Answer::Deny, format!("it can change things, {WHILE_PLANNING}"))
                }
                None => allowed(rule),
            };
        }
        let files = part.files.iter().filter(|file| file.via != Via::Perhaps);
        let file =
            files.map(|file| self.file(mode, file, None)).find(|finding| finding.level != Answer::Fine);
        if let Some(finding) = file {
            let finding = self.unless_held(mode, part, finding);
            if finding.level != Answer::Fine || part.effect != Effect::Unsure {
                return finding;
            }
        }
        match part.effect {
            Effect::Harmless => Finding::new(Answer::Fine, "it only reads"),
            Effect::Writes => Finding::new(Answer::Fine, "this mode allows changes in the project"),
            Effect::Unsure => {
                let why = part.uncovered.as_ref().or(part.hidden.as_ref()).unwrap_or(&part.why);
                let why = if why == GOES_ONLINE {
                    "this command needs approval to go online in this mode"
                } else {
                    why
                };
                self.unless_held(mode, part, Finding::new(Answer::Ask, why))
            }
        }
    }

    /// `rm -rf /tmp/x`, when a command of this session made that, or when nothing is there and nothing
    /// before it in the line can have put anything there that leads elsewhere.
    fn takes_back(self, all: &[Judged], index: usize) -> bool {
        const MAKE_PLAIN_ONES: [&str; 5] = ["mkdir", "touch", "tee", "rm", "rmdir"];
        let (part, places) = (&all[index], &self.engine.places);
        let is_one_of =
            |part: &Judged, names: &[&str]| part.path.first().is_some_and(|name| names.contains(&&**name));
        // A pattern can stand for more by the time it runs.
        let is_rm = is_one_of(part, &["rm", "grm"]) && part.words.iter().all(|word| word.literal().is_some());
        let is_held = self.engine.sandbox.works && !self.leaves && !all.iter().any(|part| self.leaves(part));
        // What is moved there is older than the folder.
        let before = if part.is_in_turn { &all[..index] } else { all };
        if !is_rm || !is_held || before.iter().any(|part| is_one_of(part, &["mv", "gmv"])) {
            return false;
        }
        let is_plain = before.iter().all(|part| {
            matches!(part.effect, Effect::Harmless | Effect::Writes)
                && !is_one_of(part, &["ln", "gln", "cp", "gcp"])
                || is_one_of(part, &MAKE_PLAIN_ONES)
        });
        let is_ours = |spot: &Spot| {
            places.in_temp(&spot.real)
                && !places.is_for_commands(&spot.real)
                && !spot.written.is_symlink()
                && (self.engine.made.has(&spot.real, places.temps()) || is_plain && !spot.real.exists())
        };
        let mut targets =
            part.files.iter().filter(|file| file.writes && file.via == Via::Argument).peekable();
        targets.peek().is_some()
            && targets.all(|file| {
                matches!(&file.place, Where::At(spots) if !spots.is_empty() && spots.iter().all(is_ours))
            })
    }

    /// A command that only works outside the sandbox. Nothing leaves it without a yes.
    fn leaving(
        self,
        mode: PermissionMode,
        part: &Judged,
        rule: Option<&Rule>,
        starts: Option<&str>,
    ) -> Finding {
        if !self.may_go(part) {
            return Finding::new(Answer::Deny, self.stays());
        }
        if mode == PermissionMode::Plan && (rule.is_none() || part.effect != Effect::Harmless) {
            return Finding::new(Answer::Deny, PLANS_STAY);
        }
        let files = part.files.iter().filter(|file| {
            file.via != Via::Perhaps
                && match file.via {
                    _ if rule.is_none() => true,
                    Via::Option => !self.is_close(file),
                    via => via == Via::Redirect,
                }
        });
        let file =
            files.map(|file| self.file(mode, file, None)).find(|finding| finding.level != Answer::Fine);
        match (file, rule) {
            (None, Some(rule)) => allowed(rule),
            (Some(finding), Some(_)) => finding,
            (file, None) => {
                let why = with_more(self.why_outside(part), starts);
                let for_judge = Some(if part.network { NETWORK_OUTSIDE } else { ONLY_OUTSIDE }.into());
                let leaving = Finding { for_judge, ..Finding::new(Answer::Ask, why) }
                    .at_least(self.let_out_by(std::slice::from_ref(part)));
                file.map_or(leaving.clone(), |file| besides(leaving, file))
            }
        }
    }

    /// Whether a rule says that its command may leave the sandbox: it names one that can't work
    /// inside, as `Bash(docker ps:*)` and `Bash(git push:*)` do. `Bash(git:*)` doesn't. `Bash(git fetch:*)` does
    /// for a repository that is reached without HTTP.
    fn opens_the_way(self, rule: &Rule, part: &Judged) -> bool {
        let Covers::Command(command) = &rule.covers else { return false };
        // `Bash(curl:*)` was never meant for the router, or for the address that knows a cloud machine's keys.
        if let Some(Outside::Near(host)) = &part.needs.outside {
            return command.words.iter().any(|word| word.contains(host.as_str()));
        }
        let goes_around = part.needs.outside == Some(Outside::Direct);
        let mut name = String::new();
        let known = command.words.iter().filter(|word| !word.starts_with('-')).any(|word| {
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(word);
            table().command(&name).is_some_and(|entry| entry.outside || goes_around && entry.net)
                || matches!(
                    table().way_of(&name),
                    Some(Way::Login(_) | Way::Direct | Way::Wide | Way::Crates)
                )
        });
        known || self.engine.excluded.iter().any(|excluded| command.words.starts_with(&excluded.words))
    }

    /// The sandbox takes the place of a question, except where a person was promised one: for
    /// changes to files that are known, and for reading what is theirs outside the project.
    fn unless_held(self, mode: PermissionMode, part: &Judged, finding: Finding) -> Finding {
        let sandbox = &self.engine.sandbox;
        if finding.level == Answer::Deny {
            return finding;
        }
        if !sandbox.works {
            if mode == PermissionMode::Plan && part.effect == Effect::Unsure {
                return Finding::new(Answer::Deny, format!("{}, {WHILE_PLANNING}", finding.why));
            }
            return finding;
        }
        let reaches = part.files.iter().filter(|file| file.writes).all(|file| self.reaches(file));
        let promised = finding.file.as_ref().is_some_and(|file| match mode {
            PermissionMode::Auto => false,
            PermissionMode::AcceptEdits => !file.writes && !matches!(file.place, Where::Unknown),
            PermissionMode::Plan => !matches!(file.place, Where::Unknown),
            _ => file.writes || !matches!(file.place, Where::Unknown),
        });
        if reaches && !promised && (sandbox.auto_allow || mode == PermissionMode::Auto) {
            return Finding::new(Answer::Fine, "the sandbox holds it");
        }
        finding
    }

    /// Whether the sandbox lets a command write this. Whatever an unknown file turns out to be,
    /// the system allows it only where writing is fine.
    fn reaches(self, file: &FileUse) -> bool {
        match &file.place {
            // What a command names in the temporary folder opens for it.
            Where::At(spots) => {
                spots.iter().all(|spot| self.can_write(&spot.real) || self.engine.places.in_temp(&spot.real))
            }
            Where::Below(_) | Where::Listed(_) | Where::Unknown => true,
        }
    }

    fn is_close(self, file: &FileUse) -> bool {
        let places = &self.engine.places;
        let is_here = if file.writes { Places::is_for_commands } else { Places::in_project };
        matches!(&file.place, Where::At(spots) if spots.iter().all(|spot| is_here(places, &spot.real) || places.in_temp(&spot.real)))
    }

    /// Whether the settings let this one leave the sandbox at all.
    fn may_go(self, part: &Judged) -> bool {
        let sandbox = &self.engine.sandbox;
        sandbox.may_leave || sandbox.excluded_may && self.is_excluded && self.excluded(part)
    }

    fn stays(self) -> &'static str {
        match &self.engine.sandbox {
            Sandbox { excluded_may: true, .. } => OTHERS_STAY,
            Sandbox { by_company: true, .. } => ALL_STAY,
            _ => STAYS,
        }
    }

    fn excluded(self, part: &Judged) -> bool {
        part.is_excluded
    }

    /// The permission that covers this command, or the one that started it together with this one,
    /// as `Bash(xargs evil:*)` does. That is the second value.
    fn permission(self, all: &[Judged], index: usize, leaves: bool) -> Option<(&'e Rule, bool)> {
        let part = &all[index];
        let covering = |part: &Judged, least: usize| {
            self.rules(Behavior::Allow)
                .map(|ready| &ready.rule)
                .filter(|rule| !leaves || self.opens_the_way(rule, &all[index]))
                .find(|rule| match &rule.covers {
                    Covers::Command(command) => command
                        .allows(part, self.base_of(rule))
                        .is_some_and(|count| count > least && (least == 0 || !command.everything)),
                    _ => false,
                })
        };
        covering(part, 0).map(|rule| (rule, false)).or_else(|| {
            let (outer, from) = part.outer?;
            covering(all.get(outer)?, from).map(|rule| (rule, true))
        })
    }

    /// The folder that `./run` in a rule starts from: that of its settings file in a project,
    /// and the project itself for the rules of a person.
    fn base_of(self, rule: &'e Rule) -> Option<&'e Path> {
        let base = rule.origin.base();
        if rule.origin.level.is_project() && base.is_absolute() {
            return Some(base);
        }
        self.engine.places.roots.first().map(PathBuf::as_path)
    }

    fn unreadable(
        self,
        call: &Call<'_>,
        line: &str,
        leaves: Option<&str>,
        asked_for: &[String],
        why: &Unreadable,
    ) -> Evaluation {
        let same = |rule: &&Ready| {
            rule.rule.text.strip_prefix("Bash(").and_then(|text| text.strip_suffix(')')) == Some(line.trim())
        };
        if let Some(ready) = self.rules(Behavior::Deny).find(same) {
            return evaluation(refused(&ready.rule), None, None);
        }
        let watched = |ready: &Ready| matches!(ready.rule.covers, Covers::Command(_) | Covers::File { .. });
        let strict = self.rules(Behavior::Deny).chain(self.rules(Behavior::Ask)).any(watched);
        let sandbox = &self.engine.sandbox;
        let leaves = leaves.is_some() && sandbox.works;
        let hold = Some(Self { leaves, ..self }.hold(call.mode, &[], asked_for));
        let finding = if leaves && !sandbox.may_leave {
            Finding::new(Answer::Deny, self.stays())
        } else if call.mode == PermissionMode::Plan && (leaves || !sandbox.works) {
            Finding::new(Answer::Deny, format!("it can't be checked: {why}, {WHILE_PLANNING}"))
        } else {
            let finding = Finding::new(Answer::Ask, format!("it can't be checked: {why}"));
            // One of them may be about something in this line.
            let finding =
                if strict || self.engine.careful { finding.at_least(AnsweredBy::Hook) } else { finding };
            // Only full access wants to know that, and looking costs time.
            let stays = self.mode == PermissionMode::Bypass
                && (self.engine.company_is_careful
                    || self.looks_serious(line, call)
                    // Nobody can say what it reads, and nothing holds it.
                    || self.engine.places.blocks_reading() && (leaves || !sandbox.works));
            finding.that_stays(stays)
        };
        let again = (sandbox.works && !leaves).then(|| self.again(&[], asked_for)).flatten();
        let finding = stricter(again, finding);
        let facts = self.facts(call, &finding, None);
        Evaluation { facts, ..self.ends(finding, hold, None) }
    }

    /// For a line that can't be read: whether its words alone look like something that a rule refuses or asks about, or
    /// like a removal. Claude Code asks about such a line too ("Dangerous rm operation not ruled out").
    fn looks_serious(self, line: &str, call: &Call<'_>) -> bool {
        let by_company = |ready: &Ready| {
            ready.rule.origin.level == Level::Company
                && matches!(ready.rule.covers, Covers::Command(_) | Covers::File { .. })
        };
        if self.rules(Behavior::Deny).chain(self.rules(Behavior::Ask)).any(by_company) {
            return true;
        }
        let Access::Execute { cwd, .. } = call.access else { return false };
        // A piece is judged only when it has the name of a program that a rule is about, and the same one once.
        const MOST: usize = 200;
        let rules: Vec<&CommandRule> = self
            .rules(Behavior::Deny)
            .chain(self.rules(Behavior::Ask))
            .filter_map(
                |ready| if let Covers::Command(rule) = &ready.rule.covers { Some(rule) } else { None },
            )
            .collect();
        let home = self.engine.places.home.as_deref();
        let (mut known, mut looked_at) = (HashSet::new(), 0);
        for piece in line.split(['\n', ';', '|', '&', '(', ')', '{', '}', '`']) {
            let piece = piece.trim().trim_start_matches(['"', '\'', '$', '!']);
            if matches!(piece.split_whitespace().next(), Some("rm" | "rmdir" | "sudo")) {
                return true;
            }
            if piece.is_empty() || !known.insert(piece) || !rules.iter().any(|rule| rule.may_be_in(piece)) {
                continue;
            }
            looked_at += 1;
            // Nobody writes so many by hand.
            if looked_at > MOST {
                return true;
            }
            // What stands before it in a pipe may be in the part that nobody can read.
            let touches = |part: &Judged| rules.iter().any(|rule| rule.touches(part, home) == Applies::Yes);
            if self.engine.judged(piece, cwd).is_ok_and(|judged| judged.iter().any(touches)) {
                return true;
            }
        }
        false
    }

    // ---- "Don't ask again"

    fn offer(self, call: &Call<'_>, finding: &Finding) -> Option<Offer> {
        let offer = match call.access {
            Access::Network { url } if call.tool != "WebSearch" => {
                let host = host(url)?;
                Offer { rule: format!("{}(domain:{host})", call.tool), covers: format!("pages of {host}") }
            }
            Access::Network { .. } => {
                Offer { rule: call.tool.to_owned(), covers: "searches on the web".into() }
            }
            Access::Mcp(name) => {
                Offer { rule: name.rule(call.tool)?, covers: format!("{} of {}", name.tool, name.server) }
            }
            Access::Read { .. } | Access::Write { .. } => self.for_file(finding.file.as_ref()?)?,
            Access::None | Access::Execute { .. } => return None,
        };
        let ready = self.try_out(&offer.rule)?;
        let view = View { extra: Some(&ready), ..self };
        (view.answer(call).action == Action::Allow).then_some(offer)
    }

    fn offer_for_command(self, mode: PermissionMode, line: &str, judged: &[Judged]) -> Option<Offer> {
        let chains = Chains::default();
        // The first part that needs a yes. One rule has to be enough for the whole line.
        let (part, needed) = judged.iter().enumerate().find_map(|(index, part)| {
            let needed = self.part(mode, judged, index, None, &chains);
            (needed.level == Answer::Ask).then_some((part, needed))
        })?;
        if self.leaves(part) && has_compose_files(part) {
            return self.offer_while_unchanged(mode, line, judged);
        }
        let hosts = needed.opens.rule().map(|rule| Offer { rule, covers: needed.opens.shown() });
        let files = needed.file.iter().filter(|file| !file.names).filter_map(|file| self.for_file(file));
        let mut offers: Vec<Offer> = hosts.into_iter().chain(files).collect();
        let words: Option<Vec<&Word>> = part.words.iter().map(|word| word.literal().map(|_| word)).collect();
        let is_tool = words.as_deref().and_then(tool_of_a_package);
        let named_by = part.named_by.filter(|_| !runs_anything(&part.path)).or(is_tool);
        if let (Some(count), Some(words)) = (named_by, words) {
            // A star in a word stands for itself. Bare it would open the rule to everything.
            let one = |word: &&Word| shown_word(word).replace('*', "\\*");
            let text = |words: &[&Word]| words.iter().map(one).collect::<Vec<_>>().join(" ");
            let where_to = if self.leaves(part) { ", outside the sandbox" } else { "" };
            // `npm run build` says what happens; `rm` alone doesn't.
            let known = part.path.first().is_some_and(|name| table().command(name).is_some());
            if ((2..=3).contains(&count) && known || is_tool.is_some()) && words.len() >= count {
                let start = text(&words[..count]);
                offers.push(Offer {
                    rule: format!("Bash({start}:*)"),
                    covers: format!("commands that start with {start}{where_to}"),
                });
            }
            let whole = text(&words);
            offers
                .push(Offer { rule: format!("Bash({whole})"), covers: format!("exactly {whole}{where_to}") });
        }
        offers.into_iter().find(|offer| {
            offer.rule.len() <= 200
                && !offer.rule.contains('\n')
                && !has_secret(&offer.rule)
                && self.try_out(&offer.rule).is_some_and(|ready| {
                    let view = View { extra: Some(&ready), ..self };
                    view.line(mode, line, judged, None).level == Answer::Fine
                })
        })
    }

    /// `docker compose up`, as long as its files are the same.
    fn offer_while_unchanged(self, mode: PermissionMode, line: &str, judged: &[Judged]) -> Option<Offer> {
        let index = judged.iter().position(|part| self.leaves(part) && has_compose_files(part))?;
        let part = &judged[index];
        let files = self.compose_files(judged, index).ok()?;
        // Other commands take more words that open something, such as `run -v /:/disk`.
        let ends = part.words.iter().position(|word| matches!(word.literal(), Some("up" | "create")));
        let of_words = |words: &[Word]| {
            let one = |word: &Word| shown_word(word).replace('*', "\\*");
            words.iter().map(one).collect::<Vec<_>>().join(" ")
        };
        let (command, covers) = match ends {
            Some(at) => {
                let start = of_words(&part.words[..=at]);
                (format!("{start}:*"), format!("commands that start with {start}"))
            }
            None => {
                let whole = of_words(&part.words);
                (whole.clone(), format!("exactly {whole}"))
            }
        };
        let rule = while_unchanged(&files, &command);
        let names: Vec<String> = files.into_iter().map(|file| file.name).collect();
        let ready = self.try_out(&rule).filter(|_| !rule.contains('\n') && rule.len() <= 4_000)?;
        let view = View { extra: Some(&ready), ..self };
        let covers = format!("{covers}, while {} stay as they are", listed(&names));
        (view.line(mode, line, judged, None).level == Answer::Fine).then_some(Offer { rule, covers })
    }

    /// The rule for one file, by its full path. Whoever says yes to a change in a folder of the project means the
    /// next one there too.
    fn for_file(self, file: &FileUse) -> Option<Offer> {
        let Where::At(spots) = &file.place else { return None };
        let [spot] = spots.as_slice() else { return None };
        let rule_for = |path: &Path| {
            let path = path.to_string_lossy().replace('\\', "/");
            let is_plain = !path.contains(['*', '?', '[', ']', '(', ')', '\\', '!']);
            is_plain.then(|| (if path.starts_with('/') { format!("/{path}") } else { path.clone() }, path))
        };
        let folder = spot.real.parent().filter(|folder| file.writes && self.is_plain_folder(folder));
        if let Some(folder) = folder {
            let (rule, path) = rule_for(folder)?;
            return Some(Offer {
                rule: format!("Edit({rule}/**)"),
                covers: format!("changing files in {path}"),
            });
        }
        let (rule, path) = rule_for(&spot.real)?;
        let (tool, does) = if file.writes { ("Edit", "changing") } else { ("Read", "reading") };
        let rest = if spot.real.is_dir() { " and everything in it" } else { "" };
        Some(Offer { rule: format!("{tool}({rule})"), covers: format!("{does} {path}{rest}") })
    }

    /// `build` in a project, but not the project itself, and nothing with a dot in front, where settings are. Nor one
    /// in a home folder, which is no project: each folder in it can be one.
    fn is_plain_folder(self, folder: &Path) -> bool {
        if self.engine.places.wide_around(folder).is_some() {
            return false;
        }
        let of_project = self.engine.places.roots.iter().find_map(|root| folder.strip_prefix(root).ok());
        of_project.is_some_and(|rest| {
            rest != Path::new("") && rest.iter().all(|name| !name.to_string_lossy().starts_with('.'))
        })
    }

    fn try_out(self, text: &str) -> Option<Ready> {
        let origin = Origin { level: Level::User, ..Origin::default() };
        let mut set = RuleSet::new();
        set.add(Behavior::Allow, text, origin);
        set.rules.pop().map(|rule| Ready::given_here(rule, &self.engine.places))
    }
}

/// Why no command reads there.
const BLOCKED: &str = "which is outside the project, and your settings close that (`permissions.blockReadsOutsideWorkingDirectories`)";

/// What a judge reads about a command that leaves, in words that were measured. Why it has to is a fact of its own.
const NETWORK_OUTSIDE: &str = "it needs the network, so after a yes it runs outside the sandbox";
const ONLY_OUTSIDE: &str = "it only works outside the sandbox, so it needs your yes";
const LEAVES: &str = "it wants to run outside the sandbox";
const AND_THERE: &str = ", where it can read and change whatever you can, your keys too";
const UNKEPT: &str = "this command runs outside the sandbox, so blocked files and folders aren't protected";
const BY_MODE: &str = "so this mode asks for approval";
const STAYS: &str = "your settings let no command run outside the sandbox (`sandbox.allowUnconfined`)";
const ALL_STAY: &str = "your company lets no command run outside the sandbox";
const OTHERS_STAY: &str = "your settings let only `sandbox.excludedCommands` run outside the sandbox, and nothing \
                           beside them (`sandbox.onlyExcludedLeave`)";
const PLANS_STAY: &str = "in plan mode no command runs outside the sandbox";
const PLANS_STAY_APART: &str = "part of this command must run outside the sandbox, and in plan mode the rest \
                                can't go there with it. Run them one by one";
const WHILE_PLANNING: &str = "and nothing is changed while a plan is made";
const CAREFUL: &str = "Blink Code can't read a rule or setting. Every call needs approval until it's fixed.";

/// `docker compose up` and its like.
fn has_compose_files(part: &Judged) -> bool {
    let path: Vec<&str> = part.path.iter().map(String::as_str).collect();
    table().starts(&path) == Starts::Compose
}

/// Another sentence behind a reason.
fn with_more(why: String, more: Option<&str>) -> String {
    let Some(more) = more else { return why };
    let end = if why.ends_with(['.', '”', '!', '?']) { "" } else { "." };
    format!("{why}{end} {}", sentence(more).trim_end_matches('.'))
}

/// The names of a tool of somebody else's server.
fn of_server<'a>(call: &Call<'a>) -> Option<Cow<'a, McpName>> {
    match call.access {
        Access::Mcp(name) => Some(Cow::Borrowed(name)),
        _ => McpName::of_call(call.tool).map(Cow::Owned),
    }
}

/// `Bash(git push --force:*)` names what it destroys, and `Bash(git:*)` doesn't.
fn names_destruction(rule: &Rule) -> bool {
    let Covers::Command(command) = &rule.covers else { return false };
    if command.everything || command.pattern.is_some() {
        return false;
    }
    let words = command.as_words();
    let literal: Vec<&str> = words.iter().filter_map(Word::literal).collect();
    let mut spelled: Vec<String> = Vec::new();
    for word in &literal {
        spelled.push((*word).to_owned());
        if let Some(letters) = word.strip_prefix('-').filter(|letters| !letters.starts_with('-')) {
            spelled.extend(letters.chars().map(|c| format!("-{c}")));
        }
    }
    table().destroys(&literal).any(|destroys| {
        destroys.always
            || destroys
                .words
                .iter()
                .any(|wanted| spelled.iter().skip(1).any(|word| wanted.matches(word, false)))
    })
}

/// Two questions about one command that a single yes answers: both are told. The first is about leaving the sandbox,
/// where every host is open, and the second about a file. So neither names a host that the other one would lose.
fn besides(first: Finding, second: Finding) -> Finding {
    let why = match (&second.file, second.level) {
        (Some(_), Answer::Ask) => format!("{}. {}", first.why, sentence(&second.why).trim_end_matches('.')),
        _ => first.why.clone(),
    };
    let destructive = first.destructive || second.destructive;
    let stays = first.stays || second.stays;
    Finding { why, destructive, stays, ..first }.at_least(second.answered_by)
}

/// `bash -c "$(curl …)"` and `bash <(curl …)` are a pipe in other words. These commands print what the one at `index` runs.
fn prints_for(all: &[Judged], index: usize) -> Range<usize> {
    let (last, before) = (&all[index], &all[..index]);
    let is_file = |word: &Word| word.unknown().is_some_and(|unknown| unknown.number);
    let is_script = |pair: &[Word]| pair[0].literal() == Some("-c") && pair[1].literal().is_none();
    let gets = last.words.windows(2).any(is_script) || last.words.get(1).is_some_and(is_file);
    let printing = before.iter().rev().take_while(|part| part.substitution).count();
    if gets && !last.substitution { index - printing..index } else { index..index }
}

/// Several reasons to ask at once.
fn together(questions: impl Iterator<Item = Finding>) -> Option<Finding> {
    questions.reduce(Finding::beside)
}

/// A question that stands whatever comes after it, unless that is a refusal. A yes to it is one to the other question
/// too, so it keeps what that destroys and opens.
fn stricter(question: Option<Finding>, rest: Finding) -> Finding {
    match question {
        Some(question) if question.level > rest.level => question,
        Some(question) if question.level == rest.level && rest.level == Answer::Ask => question.beside(rest),
        _ => rest,
    }
}

/// Whether the words of a rule for a command name this file.
fn names_file(rule: &Rule, file: &FileUse) -> bool {
    matches!(&rule.covers, Covers::Command(command) if command.words.contains(&file.shown))
        || rule.text.strip_suffix(')').is_some_and(|text| !text.ends_with('*') && text.contains(&file.shown))
}

fn refused(rule: &Rule) -> Finding {
    Finding::by(Answer::Deny, format!("{} rule `{}` refuses it", whose(rule), rule.text), rule)
}

fn asked(rule: &Rule) -> Finding {
    Finding::by(Answer::Ask, format!("{} rule `{}` asks about it", whose(rule), rule.text), rule)
        .at_least(AnsweredBy::RequestHook)
        .that_stays(true)
}

fn allowed(rule: &Rule) -> Finding {
    Finding::by(Answer::Fine, format!("{} rule `{}` allows it", whose(rule), rule.text), rule)
}

fn whose(rule: &Rule) -> &'static str {
    match rule.origin.level {
        Level::Company => "your company's",
        Level::Project => "the project's",
        _ => "your",
    }
}

fn capitalized(why: &str) -> String {
    let mut letters = why.chars();
    let first = letters.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
    format!("{first}{}", letters.as_str())
}

/// Complete the sentence when more text follows.
fn sentence(why: &str) -> String {
    let end = if why.ends_with(['.', '”', '!', '?']) { "" } else { "." };
    format!("{}{end}", capitalized(why))
}

fn evaluation(finding: Finding, hold: Option<Hold>, offer: Option<Offer>) -> Evaluation {
    Evaluation {
        action: match finding.level {
            Answer::Fine => Action::Allow,
            Answer::Ask => Action::Ask,
            Answer::Deny => Action::Deny,
        },
        // One sentence is a line of its own on the screen and ends without a stop. Several need theirs.
        reason: if finding.level == Answer::Ask && !finding.why.contains(". ") {
            capitalized(&finding.why)
        } else {
            sentence(&finding.why)
        },
        rule: finding.rule,
        hold,
        offer,
        destructive: finding.destructive,
        answered_by: finding.answered_by,
        by_mode: finding.by_mode,
        facts: None,
    }
}

/// The part of a line that is the cause takes the place of "it".
fn name_the_part(part: &str, why: &str) -> String {
    named(&short(part), why)
}

fn named(part: &str, why: &str) -> String {
    if let Some(rest) = why.strip_prefix("it ").or_else(|| why.strip_prefix("this command ")) {
        return format!("`{part}` {rest}");
    }
    if let Some(rest) = why.strip_prefix("its code ") {
        return format!("the code of `{part}` {rest}");
    }
    match why.strip_suffix(" it") {
        Some(start) => format!("{start} `{part}`"),
        None => why.to_owned(),
    }
}

fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() <= 60 && line.len() == text.len() {
        return line.to_owned();
    }
    format!("{}…", line.chars().take(60).collect::<String>())
}

/// This computer, the network around it, or the address where a cloud keeps its keys.
pub(crate) fn is_private(host: &str) -> bool {
    use std::net::{IpAddr, Ipv4Addr};
    let four = |ip: Ipv4Addr| {
        ip.is_loopback()
            || ip.is_private()
            || ip.is_link_local()
            || ip.is_unspecified()
            || ip.is_broadcast()
            || ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1])
    };
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => four(ip),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80
                || ip.to_ipv4().is_some_and(four)
        }
        // `localhost`, names without a dot, and numbers such as `2130706433` or `0x7f.1`.
        Err(_) => {
            !host.contains('.')
                || [".localhost", ".local", ".internal", ".lan", ".home", ".corp"]
                    .iter()
                    .any(|end| host.ends_with(end))
                || host.rsplit('.').next().is_some_and(|last| last.starts_with(|c: char| c.is_ascii_digit()))
        }
    }
}
