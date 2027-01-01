//! Everything the files say, at one moment. A [`Config`] never changes: a reload, a yes to a
//! project or a changed setting gives a new one.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_protocol::PermissionMode;
use serde_json::Value;

use crate::{
    Behavior, Candidate, ExtraPolicy, HeldBack, Hook, Kind as Thing, Managed, McpServer, Paths,
    PermissionRule, ProjectFiles, PullRequest, Settings, Switch,
    check::{Check, clean, fields_of, nearest},
    fetched_rules,
    files::{self, Stamp, Unread},
    jsonc::{self, Edit, Kind, Member, Node},
    merge::{force, from_claude, merge, put, take},
    origin::{Level, Levels, Origin, Problem, Severity},
    policy::{Policies, Policy, PolicyError, PolicySource, Refused},
    project::Project,
    pull_request::View,
    secrets::has_secret,
    shape::{Field, SCHEMA_ADDRESS, Shape, Shaped, Who},
    start::{Checker, Item, Met, approve_files, is_guard, keep_contents},
    trust::{self, Folder, Trust},
};

/// Larger than any settings file a person writes.
const LARGEST: u64 = 4 << 20;

/// What to load, and for whom.
#[derive(Clone)]
pub struct Options {
    pub paths: Paths,
    /// The folder the program works in.
    pub cwd: PathBuf,
    /// Settings from the command line, the last one strongest: a name for messages, such as
    /// `<--settings>`, and JSON.
    pub command_line: Vec<(String, String)>,
    /// `BLINKCODE_MODEL` and the like. See [`Options::new`].
    pub environment: Vec<(String, String)>,
    /// Rules from the account service or from a program that starts us. They only add limits;
    /// other settings in them count like environment variables.
    pub company: Vec<ExtraPolicy>,
    /// Folders to use as plugins for this session.
    pub plugin_folders: Vec<PathBuf>,
    /// Whose files count. All of them, unless somebody leaves some out for a run.
    pub levels: Levels,
    /// Set in CI with [`PullRequest::detect`]. The project's settings, instructions and skills are
    /// then read from the base branch, and [`Config::project_files`] says what was used.
    pub pull_request: Option<PullRequest>,
    pub(crate) session: Folder,
    pub(crate) session_edits: Vec<Edit>,
    /// What the person's own scripts held when this session met them.
    pub(crate) met: Met,
}

impl Options {
    /// The options of a normal start: everything from the environment, nothing more.
    pub fn new(paths: Paths, cwd: impl Into<PathBuf>) -> Self {
        Self {
            paths,
            cwd: cwd.into(),
            command_line: Vec::new(),
            environment: std::env::vars_os()
                .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
                .filter(|(name, _)| {
                    name == "BLINKCODE_SETTINGS" || VARIABLES.iter().any(|(known, _)| known == name)
                })
                .collect(),
            company: Vec::new(),
            plugin_folders: Vec::new(),
            levels: Levels::ALL,
            pull_request: None,
            session: Folder::default(),
            session_edits: Vec::new(),
            met: Met::default(),
        }
    }
}

/// Environment variables that set one key.
const VARIABLES: &[(&str, &[&str])] = &[
    ("BLINKCODE_MODEL", &["model"]),
    ("BLINKCODE_SMALL_MODEL", &["smallModel"]),
    ("BLINKCODE_EFFORT", &["effort"]),
    ("BLINKCODE_PERMISSION_MODE", &["permissions", "defaultMode"]),
    ("BLINKCODE_OUTPUT_STYLE", &["outputStyle"]),
    ("BLINKCODE_LANGUAGE", &["language"]),
    ("BLINKCODE_BUDGET_USD", &["budget", "sessionUsd"]),
    ("BLINKCODE_THEME", &["screen", "theme"]),
];

/// One file, or something that counts as one.
#[derive(Clone)]
struct Source {
    level: Level,
    file: PathBuf,
    /// As it was read. A broken save keeps the text from before in use.
    text: Arc<str>,
    node: Node,
}

#[derive(Clone)]
pub struct Config {
    options: Options,
    project: Project,
    trust: Trust,
    sources: Vec<Source>,
    merged: Node,
    settings: Settings,
    policies: Policies,
    problems: Vec<Problem>,
    held: Vec<HeldBack>,
    cautious: bool,
    stamps: Vec<(PathBuf, Option<Stamp>)>,
    /// What device management had, to notice a change.
    managed: Vec<Option<String>>,
    /// What is read in place of the checkout, in the build of a pull request.
    view: Option<Arc<View>>,
}

/// Settings can hold keys, for example in `env`, so a printed `Config` shows none of them.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let files: Vec<_> = self.sources.iter().map(|source| &source.file).collect();
        f.debug_struct("Config")
            .field("project", &self.project)
            .field("files", &files)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options").field("paths", &self.paths).field("cwd", &self.cwd).finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The file is broken, or the value doesn't fit.
    #[error("{file}: {message}", file = .file.display())]
    Refused { file: PathBuf, message: String },
    #[error(
        "Blink Code didn't save this value because it looks like a key or password. Everyone with the project can read this file."
    )]
    Secret,
    #[error(
        "Blink Code didn't save this value because it contains a key. Store the key in the keychain or an environment variable and reference the variable as `${{NAME}}`."
    )]
    Key,
    #[error("couldn't save {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Policy(#[from] PolicyError),
}

/// The commands that print a key or headers for a provider, each with its place in the settings.
fn lines_of_providers(settings: &Settings) -> impl Iterator<Item = ([String; 3], &str)> {
    settings.providers.iter().flat_map(|(name, own)| {
        let lines = [("apiKeyHelper", &own.api_key_helper), ("headersHelper", &own.headers_helper)];
        lines.into_iter().filter_map(move |(key, line)| {
            Some((["providers", name.as_str(), key].map(str::to_owned), line.as_deref()?))
        })
    })
}

impl Config {
    /// Reads everything. Fails only when a company policy is there and can't be followed.
    pub fn load(options: Options) -> Result<Self, PolicyError> {
        Loader::new(options, None).load()
    }

    /// Reads again if a file changed. `None` when nothing is different, so that nothing has to
    /// be told to the model. A file that was good and is broken now, because somebody is in
    /// the middle of editing it, keeps its old content and is reported.
    ///
    /// Cheap enough to call before every model call: it looks at file dates only.
    pub fn reload(&self) -> Result<Option<Self>, PolicyError> {
        let managed = self.options.paths.managed.iter().map(Managed::read);
        let same = managed.eq(self.managed.iter().cloned().map(Ok));
        if same && self.stamps.iter().all(|(path, stamp)| Stamp::of(path) == *stamp) {
            return Ok(None);
        }
        let new = Loader::new(self.options.clone(), Some(self)).load()?;
        let same = new
            .sources
            .iter()
            .map(|source| (&source.file, &source.text))
            .eq(self.sources.iter().map(|source| (&source.file, &source.text)));
        Ok((!same || new.trust != self.trust || new.problems != self.problems || new.held != self.held)
            .then_some(new))
    }

    /// Reads everything again, also when no settings file is new: a script that a hook runs may have
    /// changed, which is found only by reading it.
    pub fn look_again(&self) -> Result<Self, PolicyError> {
        Loader::new(self.options.clone(), Some(self)).load()
    }

    /// The same options in another folder, for `/cd`.
    pub fn move_to(&self, cwd: impl Into<PathBuf>) -> Result<Self, PolicyError> {
        let mut options = self.options.clone();
        options.cwd = cwd.into();
        options.session = Folder::default();
        Self::load(options)
    }

    /// All levels together.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Whose files count in this session.
    pub fn levels(&self) -> Levels {
        self.options.levels
    }

    pub fn paths(&self) -> &Paths {
        &self.options.paths
    }

    /// The script that a hook starts with, when nothing is there. For somebody who asks; nothing is run.
    pub fn missing_script(&self, hook: &Hook) -> Option<PathBuf> {
        let line = crate::runs::lines_of_hook(&hook.handler).pop()?;
        let plugin = hook.plugin.as_ref().map(|(_, folder)| folder.as_path());
        crate::runs::missing(&line, &self.project, plugin, self.paths().home.as_deref())
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Where the project's settings, instructions and skills were read from. Show it at the start
    /// of a build when it isn't [`ProjectFiles::Folder`].
    pub fn project_files(&self) -> ProjectFiles {
        self.view.as_ref().map(|view| view.origin.clone()).unwrap_or_default()
    }

    /// The project as its settings, instructions and skills are read.
    pub(crate) fn read_project(&self) -> Project {
        self.view.as_ref().map_or_else(|| self.project.clone(), |view| view.project(&self.project))
    }

    pub(crate) fn view(&self) -> Option<&Arc<View>> {
        self.view.as_ref()
    }

    pub fn policy(&self) -> &Policies {
        &self.policies
    }

    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    /// What was wrong in the files, for the start and for `doctor`.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// Something that protects the person could not be read. Until it is corrected no allow
    /// rule counts, the sandbox stays on, and every call must be asked about, reading too.
    /// [`Config::problems`] says which file and line.
    pub fn cautious(&self) -> bool {
        self.cautious
    }

    /// What the project brings and the person has not said yes to.
    pub fn held_back(&self) -> &[HeldBack] {
        &self.held
    }

    /// Says yes to the project and to everything in [`Config::held_back`]. With `keep` it also
    /// counts next time, where [`Trust::can_be_kept`] allows that.
    pub fn trust_project(&self, keep: bool) -> Result<Self, WriteError> {
        self.say_yes(self.held_back(), true, keep)
    }

    /// The same, and to more that waits: [`crate::Extensions::held_back`] and
    /// [`crate::Instructions::held_back`]. Show everything in one question.
    pub fn trust_project_with(&self, more: &[HeldBack], keep: bool) -> Result<Self, WriteError> {
        let all: Vec<HeldBack> = self.held_back().iter().chain(more).cloned().collect();
        self.say_yes(&all, true, keep)
    }

    /// Says yes to some things only: one server, or a file outside the project that an
    /// instruction file imports.
    pub fn approve(&self, held: &[HeldBack], keep: bool) -> Result<Self, WriteError> {
        self.say_yes(held, false, keep)
    }

    fn say_yes(&self, held: &[HeldBack], folder_too: bool, keep: bool) -> Result<Self, WriteError> {
        let approved: BTreeSet<String> = held.iter().map(|held| held.fingerprint.clone()).collect();
        let mut options = self.options.clone();
        if keep && self.trust.can_be_kept {
            keep_contents(&options.paths.data, held)?;
            trust::change(&options.paths, &self.trust.folder, |folder| {
                folder.trusted |= folder_too;
                folder.approved.extend(approved);
                approve_files(folder, held);
            })?;
        } else {
            options.session.trusted |= folder_too;
            options.session.approved.extend(approved);
            approve_files(&mut options.session, held);
        }
        Ok(Self::load(options)?)
    }

    /// Takes back every yes for this project.
    pub fn distrust_project(&self) -> Result<Self, WriteError> {
        let mut options = self.options.clone();
        options.session = Folder::default();
        trust::change(&options.paths, &self.trust.folder, |folder| *folder = Folder::default())?;
        Ok(Self::load(options)?)
    }

    /// Whether a permission mode may be used now. Ask for every way into a mode: the command
    /// line, a key press, an agent's definition.
    pub fn may_use_mode(&self, mode: PermissionMode) -> Result<(), Refused> {
        self.policies.mode(mode)?;
        let refuse = |what: &str, source: String| Err(Refused { what: what.into(), source_name: source });
        let permissions = &self.settings.permissions;
        for (off, is_off, key) in [
            (PermissionMode::Bypass, permissions.disable_bypass, "permissions.disableBypass"),
            (PermissionMode::Auto, permissions.disable_auto, "permissions.disableAuto"),
        ] {
            if mode == off && is_off {
                let file = self.origin(key).map(|origin| origin.to_string());
                return refuse("this permission mode", file.unwrap_or_default());
            }
        }
        Ok(())
    }

    /// The mode a session starts in: what the settings say, held to what is allowed.
    pub fn start_mode(&self) -> PermissionMode {
        let mode = self.settings.permissions.default_mode.unwrap_or_default();
        if self.may_use_mode(mode).is_err() || self.cautious && !is_strict(mode) {
            PermissionMode::Default
        } else {
            mode
        }
    }

    /// Every permission rule with the file and line it came from.
    pub fn permission_rules(&self) -> Vec<PermissionRule> {
        let mut rules = Vec::new();
        for (key, behavior) in [("deny", Behavior::Deny), ("ask", Behavior::Ask), ("allow", Behavior::Allow)]
        {
            let Some(Node { kind: Kind::List(items), .. }) = self.merged.at(&["permissions", key]) else {
                continue;
            };
            rules.extend(items.iter().filter_map(|item| match &item.kind {
                Kind::Text(rule) => {
                    Some(PermissionRule { behavior, rule: rule.clone(), origin: self.origin_of(item) })
                }
                _ => None,
            }));
        }
        rules
    }

    /// Whether the person said yes to this permission for this project, or has it in a file of their own, too. Of two
    /// files that say the same only the last one is named in the rule, and that can be the project's.
    pub fn is_given(&self, rule: &PermissionRule) -> bool {
        if rule.behavior != Behavior::Allow || !rule.origin.level.is_project() {
            return false;
        }
        let is_kept = rule.origin.level == Level::ProjectLocal
            && self.trust.approved.contains(&trust::fingerprint_of_given(&rule.rule));
        let own = self.sources.iter().filter(|source| !source.level.is_project());
        let mut lists = own.filter_map(|source| source.node.at(&["permissions", "allow"]));
        is_kept
            || lists.any(|list| match &list.kind {
                Kind::List(items) => {
                    items.iter().any(|item| matches!(&item.kind, Kind::Text(text) if *text == rule.rule))
                }
                _ => false,
            })
    }

    /// Whether whoever wrote the project can have brought this rule. What the person said yes to is theirs, also where
    /// no Git can tell who made the file. Starts Git for a file of that kind.
    pub fn is_brought(&self, rule: &PermissionRule) -> bool {
        !self.is_given(rule) && rule.origin.is_of_project()
    }

    /// The file and line a value came from. The key looks like `permissions.deny.0`; a key
    /// with dots in it goes through [`Config::origin_at`].
    pub fn origin(&self, key: &str) -> Option<Origin> {
        self.origin_at(&key.split('.').collect::<Vec<_>>())
    }

    pub(crate) fn value_at(&self, key: &str) -> Option<Value> {
        self.merged.at(&key.split('.').collect::<Vec<_>>()).map(Node::to_value)
    }

    /// The settings files of the person and of the project that were read, also those of `.claude`, in the order in
    /// which they count.
    pub fn files_read(&self) -> Vec<&Path> {
        let own = [Level::User, Level::Project, Level::ProjectLocal];
        let read =
            self.sources.iter().filter(|source| own.contains(&source.level) && source.file.is_absolute());
        read.map(|source| &*source.file).collect()
    }

    pub(crate) fn text_of(&self, origin: &Origin) -> Option<&str> {
        let is_it = |source: &&Source| source.level == origin.level && source.file == origin.file;
        self.sources.iter().find(is_it).map(|source| &*source.text)
    }

    pub fn origin_at(&self, path: &[&str]) -> Option<Origin> {
        self.merged.at(path).map(|node| self.origin_of(node))
    }

    fn origin_of(&self, node: &Node) -> Origin {
        match self.sources.get(node.source) {
            Some(source) => Origin { level: source.level, file: source.file.clone(), line: node.line },
            None => Origin::default(),
        }
    }

    /// What our own files set. Somebody who set up another program didn't ask us for anything.
    pub(crate) fn set_for_us(&self) -> Vec<Value> {
        let ours = self.sources.iter().filter(|source| {
            source.file.parent().and_then(Path::file_name).is_none_or(|folder| folder != ".claude")
        });
        ours.map(|source| source.node.to_value()).collect()
    }

    /// The keys a level sets, by file. Rules and the policy have words of their own.
    pub(crate) fn keys_set_at(&self, level: Level) -> Vec<(PathBuf, Vec<String>)> {
        let sources = self.sources.iter().filter(|source| source.level == level);
        let is_rule = |key: &str| matches!(key, "permissions.allow" | "permissions.ask" | "permissions.deny");
        sources
            .map(|source| {
                let mut keys = Vec::new();
                for member in source.node.members() {
                    let below =
                        member.value.members().iter().map(|below| format!("{}.{}", member.key, below.key));
                    if matches!(member.value.kind, Kind::Object(_)) {
                        keys.extend(below.filter(|key| !is_rule(key)));
                    } else {
                        keys.push(member.key.clone());
                    }
                }
                (source.file.clone(), keys)
            })
            .collect()
    }

    /// Every file that sets a key, strongest first, and whether its value counts.
    pub fn explain(&self, key: &str) -> Vec<Candidate> {
        self.explain_at(&key.split('.').collect::<Vec<_>>())
    }

    /// The same for a key with dots in it.
    pub fn explain_at(&self, path: &[&str]) -> Vec<Candidate> {
        let merged = self.merged.at(path);
        let mut found: Vec<Candidate> = self
            .sources
            .iter()
            .rev()
            .filter_map(|source| {
                let node = source.node.at(path)?;
                let origin = Origin { level: source.level, file: source.file.clone(), line: node.line };
                Some(Candidate {
                    value: node.to_value(),
                    counts: merged.is_some_and(|all| shares(all, node)),
                    origin,
                })
            })
            .collect();
        found.sort_by_key(|candidate| std::cmp::Reverse(candidate.origin.level));
        found
    }

    /// Whether something is switched on, and what decided it. `None` when nothing did.
    ///
    /// The strongest level decides, except that a person's own `off` beats a project's `on`.
    /// In one file a name beats `*`.
    pub fn switch(&self, kind: Thing, name: &str) -> Option<(Switch, Origin)> {
        let mut project: Option<(Switch, Origin)> = None;
        for source in self.sources.iter().rev() {
            let Some(names) = source.node.at(&["enabled", kind.key()]) else { continue };
            let Some(node) = names.get(name).or_else(|| names.get("*")) else { continue };
            let Ok(switch) = serde_json::from_value::<Switch>(node.to_value()) else { continue };
            let found = (switch, Origin { level: source.level, file: source.file.clone(), line: node.line });
            match source.level {
                Level::Project => {
                    project.get_or_insert(found);
                }
                Level::User if project.is_some() && switch != Switch::Off => return project,
                _ => return Some(found),
            }
        }
        project
    }

    /// Switches something on or off and remembers it at the level the person picked. The
    /// result says what counts now: [`Config::switch`] tells if a stronger level disagrees.
    pub fn set_switch(
        &self,
        kind: Thing,
        name: &str,
        switch: Switch,
        level: Level,
    ) -> Result<Self, WriteError> {
        let value = match switch {
            Switch::On => Value::Bool(true),
            Switch::Off => Value::Bool(false),
            other => serde_json::to_value(other).unwrap_or_default(),
        };
        self.write(level, &[Edit::Set(vec!["enabled".into(), kind.key().into(), name.into()], value)])
    }

    /// Programs the settings name with a whole path and that aren't on this computer, for
    /// `doctor`. Shared settings often hold a path that only one person has.
    pub fn missing_programs(&self) -> Vec<Problem> {
        let mut named: Vec<(String, String, Option<Origin>)> = Vec::new();
        let settings = &self.settings;
        for (event, groups) in &settings.hooks {
            for (group, hooks) in groups.iter().enumerate() {
                for (index, hook) in hooks.hooks.iter().enumerate() {
                    let (group, index) = (group.to_string(), index.to_string());
                    let origin = self.origin_at(&["hooks", event, &group, "hooks", &index]);
                    named.extend(hook.command.clone().map(|line| (format!("hooks.{event}"), line, origin)));
                }
            }
        }
        for (name, server) in &settings.mcp_servers {
            let origin = self.origin_at(&["mcpServers", name]);
            named.extend(server.command.clone().map(|line| (format!("mcpServers.{name}"), line, origin)));
        }
        let lines = [
            ("statusLine", settings.status_line.as_ref().map(|line| line.command.clone())),
            ("apiKeyHelper", settings.api_key_helper.clone()),
        ];
        named.extend(lines.into_iter().filter_map(|(key, line)| Some((key.into(), line?, self.origin(key)))));
        for (path, line) in lines_of_providers(settings) {
            let origin = self.origin_at(&path.each_ref().map(String::as_str));
            named.push((path.join("."), line.to_owned(), origin));
        }
        named
            .into_iter()
            .filter_map(|(key, line, origin)| {
                let program = crate::split_args(&line).into_iter().next()?;
                let drive = program.as_bytes().get(1) == Some(&b':') && program.contains('\\');
                let whole = Path::new(&program).is_absolute() || program.starts_with('/') || drive;
                (whole && !Path::new(&program).exists()).then(|| Problem {
                    severity: Severity::Warning,
                    origin: origin.unwrap_or_default(),
                    message: format!("`{key}` starts {}, which isn't on this computer.", clean(&program)),
                })
            })
            .collect()
    }

    /// The settings file of a level that can be written to.
    pub fn file_of(&self, level: Level) -> Option<PathBuf> {
        match level {
            Level::User => Some(self.options.paths.user_settings()),
            Level::Project => Some(self.project.root.join(".blinkcode/settings.json")),
            // One file for all worktrees, so that a yes given in one counts in the others.
            Level::ProjectLocal => Some(self.project.main.join(".blinkcode/settings.local.json")),
            _ => None,
        }
    }

    /// Changes a settings file and leaves its comments and order as they are. Safe while other
    /// programs change the same file. What the person sets here for a project counts as
    /// approved.
    pub fn write(&self, level: Level, edits: &[Edit]) -> Result<Self, WriteError> {
        if level == Level::Project && edits.iter().any(|edit| has_secret(&format!("{edit:?}"))) {
            return Err(WriteError::Secret);
        }
        self.write_with(level, |_| edits.to_vec())
    }

    /// The same for something that stood there before and comes back. That is no yes to it: what waited for one goes
    /// on waiting, and what had one still has it.
    pub fn write_back(&self, level: Level, edits: &[Edit]) -> Result<Self, WriteError> {
        self.change(level, |_| edits.to_vec(), false)
    }

    /// The same with changes that depend on what the file says at that moment.
    pub(crate) fn write_with(
        &self,
        level: Level,
        edits: impl Fn(&str) -> Vec<Edit>,
    ) -> Result<Self, WriteError> {
        self.change(level, edits, true)
    }

    fn change(
        &self,
        level: Level,
        edits: impl Fn(&str) -> Vec<Edit>,
        is_yes: bool,
    ) -> Result<Self, WriteError> {
        let Some(file) = self.file_of(level) else {
            let message = format!("the {} settings can't be changed from here", level.name());
            return Err(WriteError::Refused { file: PathBuf::new(), message });
        };
        let refuse = |message: String| WriteError::Refused { file: file.clone(), message };
        let mut approved = BTreeSet::new();
        let mut refused = None;
        files::locked(&self.options.paths.data, &file, || {
            let old = match read_text(&file) {
                Ok(text) => text,
                Err(Unread::Missing) => String::new(),
                Err(Unread::Unusable(why)) => {
                    refused = Some(why);
                    return Ok(());
                }
            };
            // With this line in a new file, editors complete and check what a person adds.
            let start = if old.trim().is_empty() { with_schema(&old) } else { old.clone() };
            let mut new = start.clone();
            for edit in edits(&start) {
                if level == Level::ProjectLocal
                    && let Edit::Add(list, Value::String(rule)) = &edit
                    && *list == ["permissions", "allow"]
                {
                    approved.insert(trust::fingerprint_of_given(rule));
                }
                match jsonc::edit(&new, &edit) {
                    Ok(text) => new = text,
                    Err(why) => {
                        refused = Some(format!("{why} Correct the file first."));
                        return Ok(());
                    }
                }
            }
            let (before, after) = (self.examine(level, &file, &old), self.examine(level, &file, &new));
            if let Some(problem) = after
                .problems
                .iter()
                .find(|problem| !before.problems.iter().any(|there| there.message == problem.message))
            {
                refused = Some(problem.message.clone());
                return Ok(());
            }
            let known =
                |held: &&HeldBack| before.held.iter().any(|there| there.fingerprint == held.fingerprint);
            approved
                .extend(after.held.iter().filter(|held| !known(held)).map(|held| held.fingerprint.clone()));
            if new == start {
                return Ok(());
            }
            if level == Level::ProjectLocal {
                keep_out_of_git(&file)?;
            }
            files::write(&file, new.as_bytes())
        })?;
        if let Some(message) = refused {
            return Err(refuse(message));
        }
        if is_yes && !approved.is_empty() {
            trust::change(&self.options.paths, &self.trust.folder, |folder| {
                folder.approved.extend(approved)
            })?;
        }
        Ok(Loader::new(self.options.clone(), Some(self)).load()?)
    }

    /// Changes settings for this session only, as if they stood on the command line.
    pub fn for_session(&self, edits: &[Edit]) -> Result<Self, WriteError> {
        let mut options = self.options.clone();
        options.session_edits.extend(edits.iter().cloned());
        Ok(Loader::new(options, Some(self)).load()?)
    }

    pub(crate) fn options(&self) -> &Options {
        &self.options
    }

    /// Changes when the settings or what the person approved change.
    pub(crate) fn reload_marks(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        for source in &self.sources {
            (&source.file, &source.text).hash(&mut hasher);
        }
        (&self.trust.approved, &self.trust.files, &self.project.cwd).hash(&mut hasher);
        hasher.finish()
    }

    fn examine(&self, level: Level, file: &Path, text: &str) -> Check<'_> {
        let mut check = Check::new(Origin { level, file: file.into(), line: 0 }, Some(&self.trust));
        if let Some(root) = jsonc::parse(text).root {
            check.settings(root);
        }
        check
    }
}

fn is_strict(mode: PermissionMode) -> bool {
    matches!(mode, PermissionMode::Default | PermissionMode::Plan | PermissionMode::DontAsk)
}

/// Whether a part of the merged value is this very node.
fn shares(all: &Node, node: &Node) -> bool {
    let same = all.source == node.source && all.start == node.start && all.end == node.end;
    same && !matches!(all.kind, Kind::List(_) | Kind::Object(_))
        || match (&all.kind, &node.kind) {
            (Kind::List(items), Kind::List(own)) => {
                own.is_empty() || items.iter().any(|item| own.iter().any(|own| shares(item, own)))
            }
            (Kind::Object(members), Kind::Object(own)) => own.iter().any(|own| {
                members.iter().any(|member| member.key == own.key && shares(&member.value, &own.value))
            }),
            _ => false,
        }
}

fn read_text(path: &Path) -> Result<String, Unread> {
    let content = files::read(path, LARGEST)?;
    if content.is_cut() {
        return Err(Unread::Unusable(format!("it is larger than {} MB", LARGEST >> 20)));
    }
    String::from_utf8(content.bytes).map_err(|_| Unread::Unusable("it is not UTF-8 text".into()))
}

fn with_schema(empty: &str) -> String {
    let line = Edit::Set(vec!["$schema".into()], SCHEMA_ADDRESS.into());
    jsonc::edit(empty, &line).unwrap_or_default()
}

/// Puts a `.gitignore` beside the person's own project settings that hides both.
fn keep_out_of_git(file: &Path) -> io::Result<()> {
    let ignore = file.with_file_name(".gitignore");
    let name = "settings.local.json";
    let old = std::fs::read_to_string(&ignore).unwrap_or_default();
    if old.lines().any(|line| matches!(line.trim(), "settings.local.json" | "/settings.local.json" | "*")) {
        return Ok(());
    }
    let new = if old.is_empty() {
        format!("{name}\n.gitignore\n")
    } else {
        format!("{}\n{name}\n", old.trim_end())
    };
    files::write(&ignore, new.as_bytes())
}

/// What stands in the places of the company.
#[derive(Default)]
pub(crate) struct CompanyTexts {
    /// Each with its text and whether everything in it is the company's word.
    pub texts: Vec<(PathBuf, String, bool)>,
    stamps: Vec<(PathBuf, Option<Stamp>)>,
    managed: Vec<Option<String>>,
}

pub(crate) fn company_texts(paths: &Paths) -> Result<CompanyTexts, PolicyError> {
    let mut found = CompanyTexts::default();
    for place in &paths.managed {
        let text = place.read().map_err(|message| PolicyError { file: place.name(), message })?;
        found.texts.extend(text.clone().map(|text| (place.name(), text, place.has_authority())));
        found.managed.push(text);
    }
    for (index, folder) in paths.company.iter().enumerate() {
        let mut files = vec![folder.join("managed.json")];
        let more = folder.join("managed.d");
        found.stamps.push((more.clone(), Stamp::of(&more)));
        let refuse = |file: &Path, message: String| PolicyError { file: file.into(), message };
        match std::fs::read_dir(&more) {
            Ok(entries) => {
                let mut names: Vec<PathBuf> = Vec::new();
                for entry in entries {
                    let path = entry.map_err(|error| refuse(&more, error.to_string()))?.path();
                    names.extend(path.extension().is_some_and(|end| end == "json").then_some(path));
                }
                names.sort();
                files.extend(names);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(refuse(&more, error.to_string())),
        }
        for file in files {
            found.stamps.push((file.clone(), Stamp::of(&file)));
            match read_text(&file) {
                Ok(text) => found.texts.push((file, text, index == 0)),
                // Whatever took the place of the company's rules, it doesn't mean that there are none.
                Err(Unread::Missing) if file.is_dir() => {
                    return Err(refuse(&file, "it is a folder, not a file".into()));
                }
                Err(Unread::Missing) => {}
                Err(Unread::Unusable(why)) => return Err(refuse(&file, why)),
            }
        }
    }
    Ok(found)
}

struct Loader<'a> {
    options: Options,
    previous: Option<&'a Config>,
    trust: Trust,
    project: Project,
    sources: Vec<Source>,
    policies: Policies,
    problems: Vec<Problem>,
    held: Vec<HeldBack>,
    stamps: Vec<(PathBuf, Option<Stamp>)>,
    managed: Vec<Option<String>>,
    view: Option<Arc<View>>,
    persons: Vec<PathBuf>,
}

impl<'a> Loader<'a> {
    fn new(options: Options, previous: Option<&'a Config>) -> Self {
        let mut problems = Vec::new();
        // It stays the same while a session runs. A command can put a link in the place of the folder
        // the session works in, and that makes nothing else its project.
        let known = previous.map(|config| Ok(config.project.clone()));
        let found = known.unwrap_or_else(|| Project::find(&options.cwd, options.paths.home.as_deref()));
        let project = found.unwrap_or_else(|error| {
            problems.push(Problem {
                severity: Severity::Warning,
                origin: Origin { file: options.cwd.clone(), ..Origin::default() },
                message: format!("This folder can't be read: {error}"),
            });
            Project { cwd: options.cwd.clone(), root: options.cwd.clone(), main: options.cwd.clone() }
        });
        let stamps = vec![(options.paths.trust(), Stamp::of(&options.paths.trust()))];
        let trust = Trust::load(&options.paths, &project, &options.session, &mut problems);
        Self {
            persons: options.paths.persons(),
            options,
            previous,
            trust,
            project,
            problems,
            stamps,
            sources: Vec::new(),
            policies: Policies::default(),
            held: Vec::new(),
            managed: Vec::new(),
            view: None,
        }
    }

    fn load(mut self) -> Result<Config, PolicyError> {
        // The company comes first: nothing else is read before its rules are known.
        self.company()?;
        self.view = self.base_branch();
        let user = self.options.paths.user_settings();
        let claude = self.person(&user);
        self.project(claude);
        self.environment();
        self.command_line();
        self.sources.sort_by_key(|source| source.level);
        Ok(self.finish())
    }

    /// In the build of a pull request, the files of its base branch. It stays the same as long as
    /// the session lives.
    fn base_branch(&self) -> Option<Arc<View>> {
        let request = self.options.pull_request.as_ref()?;
        let before = self.previous.and_then(|config| config.view.clone());
        if before.is_none() && request.is_the_base(&self.project) {
            return None;
        }
        Some(before.unwrap_or_else(|| View::open(request, &self.project, &self.options.paths.data)))
    }

    fn seen(&self, file: &Path) -> PathBuf {
        self.view.as_ref().map_or_else(|| file.to_owned(), |view| view.seen(file))
    }

    fn company(&mut self) -> Result<(), PolicyError> {
        let found = company_texts(&self.options.paths)?;
        self.managed = found.managed;
        self.stamps.extend(found.stamps);
        let mut texts = found.texts;
        for extra in &self.options.company {
            texts.push((PathBuf::from(format!("<{}>", extra.name)), extra.content.to_string(), false));
        }
        let mut addresses = Vec::new();
        for (file, text, authority) in texts {
            let from = self.company_file(file, &text, authority)?;
            addresses.extend(from.map(|(url, hours)| (url, hours, authority)));
        }
        // What came from an address counts like the file that named it, and names no further one.
        for (url, hours, authority) in addresses {
            let kept = self.options.paths.data.join(fetched_rules::FILE);
            self.stamps.push((kept.clone(), Stamp::of(&kept)));
            let held = fetched_rules::held(&self.options.paths, &url, hours)?;
            let file = PathBuf::from(fetched_rules::shown(&url));
            self.company_file(file.clone(), &held.content, authority)?;
            if let Some(notice) = held.notice {
                self.report(Level::Company, &file, 0, notice, Severity::Warning);
            }
        }
        Ok(())
    }

    /// Returns the address its rules go on at, and how long they hold without it.
    fn company_file(
        &mut self,
        file: PathBuf,
        text: &str,
        authority: bool,
    ) -> Result<Option<(String, Option<u64>)>, PolicyError> {
        let refuse = |line: u32, message: &str| PolicyError {
            file: file.clone(),
            message: if line > 0 {
                format!("line {line}: {}", message.trim_end_matches('.'))
            } else {
                message.into()
            },
        };
        let parsed = jsonc::parse(text);
        if let Some(fault) = parsed.faults.first().or(parsed.doubles.first()) {
            return Err(refuse(fault.line, &fault.message));
        }
        let Some(root) = parsed.root else { return Ok(None) };
        let mut address = None;
        let mut check = Check::new(Origin { level: Level::Company, file: file.clone(), line: 0 }, None);
        let mut node = check.settings(root);
        if let Some(problem) = check.problems.iter().find(|problem| problem.severity == Severity::Unsafe) {
            return Err(refuse(problem.origin.line, &problem.message));
        }
        self.problems.append(&mut check.problems);
        if let Some(policy) = node.get("policy") {
            let policy: Policy = serde_json::from_value(policy.to_value())
                .map_err(|error| refuse(policy.line, &error.to_string()))?;
            address = policy.rules_from.clone().map(|url| (url, policy.offline_hours));
            self.policies.sources.push(PolicySource { name: file.display().to_string(), policy });
        }
        take(&mut node, "policy");
        if !authority {
            let (limits, rest) = limits_of(node);
            self.add(Level::Environment, file.clone(), text.into(), rest);
            node = limits;
        }
        self.add(Level::Company, file, text.into(), node);
        Ok(address)
    }

    /// The level of the files in a folder of the project.
    ///
    /// Whoever works in the home folder has their own files where a project has its files. They stay the
    /// person's: what lies there counts in every project, or could.
    fn level_in(&self, folder: &Path, usual: Level) -> Level {
        // The build of a pull request can have its checkout as the home folder.
        let is_persons = self.view.is_none() && self.persons.iter().any(|own| own == folder);
        if is_persons { Level::User } else { usual }
    }

    /// Reads the person's own files. Says whether other tools' files are wanted.
    fn person(&mut self, user: &Path) -> bool {
        let before = self.sources.len();
        self.file(Level::User, user, false);
        let own = self.sources.split_off(before);
        let wanted = |node: &Node| node.get("claudeFiles").is_none_or(|node| node.kind != Kind::Bool(false));
        let claude = own.iter().chain(&self.sources).all(|source| wanted(&source.node));
        if claude && let Some(home) = self.options.paths.home.clone() {
            self.file(Level::User, &home.join(".claude/settings.json"), true);
        }
        self.sources.extend(own);
        claude
    }

    fn project(&mut self, claude: bool) {
        let mut folders = self.project.folders();
        for folder in &folders {
            let level = self.level_in(folder, Level::Project);
            self.mcp_json(level, &folder.join(".mcp.json"));
            if claude {
                self.file(level, &folder.join(".claude/settings.json"), true);
            }
            self.file(level, &folder.join(".blinkcode/settings.json"), false);
        }
        // A pull request doesn't bring anybody's own settings.
        if self.project.main != self.project.root && self.view.is_none() {
            folders.insert(0, self.project.main.clone());
        }
        for folder in &folders {
            let level = self.level_in(folder, Level::ProjectLocal);
            if claude {
                self.file(level, &folder.join(".claude/settings.local.json"), true);
            }
            self.file(level, &folder.join(".blinkcode/settings.local.json"), false);
        }
    }

    fn file(&mut self, level: Level, file: &Path, foreign: bool) {
        // Started in the home folder, or where a link of the person leads, it was read as theirs already.
        let real = files::canonical(file).ok();
        let is_same = |known: &Path| known == file || real.is_some() && files::canonical(known).ok() == real;
        if self.sources.iter().any(|source| is_same(&source.file)) {
            return;
        }
        self.stamps.push((file.into(), Stamp::of(file)));
        let text = match self.text(level, file) {
            Ok(text) => text,
            Err(Unread::Missing) => return,
            Err(Unread::Unusable(why)) => {
                self.report(level, file, 0, format!("The settings can't be read: {why}."), Severity::Unsafe);
                return;
            }
        };
        // Beside the settings of the person, and for a project at its top.
        let folder = file.parent().unwrap_or(file);
        let base = if level.is_project() { folder.parent().unwrap_or(folder) } else { folder };
        let told = RefCell::default();
        let read = |root| {
            if !foreign {
                return root;
            }
            let (node, news) = from_claude(root, fields_of(&Settings::SHAPE), base);
            told.replace(news);
            node
        };
        self.document(level, file, text, read, foreign);
        // Of a file that is left out only what protects counts.
        let counts = self.options.levels.has(level);
        for one in told.into_inner().into_iter().filter(|one| counts || one.severity > Severity::Hint) {
            self.report(level, file, one.line, one.message, one.severity);
        }
    }

    fn text(&self, level: Level, file: &Path) -> Result<String, Unread> {
        if !level.is_project() {
            // Nor does a home folder inside the checkout give the author of a pull request a say.
            return read_text(&if self.view.is_some() { self.seen(file) } else { file.to_owned() });
        }
        let file = self.seen(file);
        let text = read_text(&file)?;
        let project =
            self.view.as_ref().map_or_else(|| self.project.clone(), |view| view.project(&self.project));
        if !project.holds(&file) {
            return Err(Unread::Unusable("it is a link that leads out of the project".into()));
        }
        Ok(text)
    }

    /// `.mcp.json` holds what `mcpServers` holds in the settings.
    fn mcp_json(&mut self, level: Level, file: &Path) {
        // Nothing in it only protects.
        if !self.options.levels.has(level) {
            return;
        }
        self.stamps.push((file.into(), Stamp::of(file)));
        match self.text(level, file) {
            Ok(text) => self.document(
                level,
                file,
                text,
                |mut root| {
                    if let Kind::Object(members) = &mut root.kind {
                        members.retain(|member| member.key == "mcpServers");
                    }
                    root
                },
                true,
            ),
            Err(Unread::Missing) => {}
            // On Linux the sandbox puts one there while a command runs, so that nobody can make the file.
            Err(Unread::Unusable(_)) if file.read_dir().is_ok_and(|mut inside| inside.next().is_none()) => {}
            Err(Unread::Unusable(why)) => {
                self.report(
                    level,
                    file,
                    0,
                    format!("The MCP servers can't be read: {why}."),
                    Severity::Warning,
                );
            }
        }
    }

    fn document(
        &mut self,
        level: Level,
        file: &Path,
        text: String,
        read: impl Fn(Node) -> Node,
        foreign: bool,
    ) {
        let mut text: Arc<str> = text.into();
        let mut parsed = jsonc::parse(&text);
        let is_mcp = file.ends_with(".mcp.json");
        for double in &parsed.doubles {
            self.report(level, file, double.line, double.message.clone(), Severity::Warning);
        }
        if !parsed.faults.is_empty() {
            let old =
                self.previous.and_then(|config| config.sources.iter().find(|source| source.file == file));
            let old = old.map(|source| (source.text.clone(), jsonc::parse(&source.text)));
            let keep = old.filter(|(_, old)| old.faults.is_empty());
            let severity = if is_mcp || keep.is_some() { Severity::Warning } else { Severity::Unsafe };
            let then =
                if keep.is_some() { " Until it is corrected, the settings from before count." } else { "" };
            for fault in &parsed.faults {
                self.report(level, file, fault.line, format!("{}{then}", fault.message), severity);
            }
            if let Some((old_text, old)) = keep {
                (text, parsed) = (old_text, old);
            }
        }
        let node = match parsed.root {
            Some(root) => {
                // What is kept of a file that is left out only protects, so it waits for no yes.
                let trust = self.options.levels.has(level).then_some(&self.trust);
                let mut check = Check::new(Origin { level, file: file.into(), line: 0 }, trust);
                check.foreign = foreign;
                let node = check.settings(read(root));
                if self.options.levels.has(level) {
                    self.problems.append(&mut check.problems);
                    self.held.append(&mut check.held);
                    node
                } else {
                    // A refusal that can't be read makes the session careful here too. The rest of
                    // the file is nobody's concern now.
                    let is_unsafe = |problem: &Problem| problem.severity == Severity::Unsafe;
                    self.problems.extend(check.problems.into_iter().filter(is_unsafe));
                    kept_of(node, level)
                }
            }
            None => Node::new(Kind::Object(Vec::new())),
        };
        self.add(level, file.into(), text, node);
    }

    fn environment(&mut self) {
        for (name, value) in self.options.environment.clone() {
            let file = PathBuf::from(format!("<{name}>"));
            if name == "BLINKCODE_SETTINGS" {
                self.document(Level::Environment, &file, value, |root| root, false);
            } else if let Some((_, path)) = VARIABLES.iter().find(|(known, _)| *known == name)
                && !value.is_empty()
            {
                let value = path.iter().rev().fold(Value::String(value), |inner, key| {
                    Value::Object(std::iter::once(((*key).to_owned(), inner)).collect())
                });
                self.document(Level::Environment, &file, value.to_string(), |root| root, false);
            }
        }
    }

    fn command_line(&mut self) {
        for (name, text) in self.options.command_line.clone() {
            self.document(Level::CommandLine, Path::new(&name), text, |root| root, false);
        }
        let mut text = String::from("{}");
        for edit in &self.options.session_edits {
            match jsonc::edit(&text, edit) {
                Ok(new) => text = new,
                Err(why) => self.problems.push(Problem {
                    severity: Severity::Warning,
                    origin: Origin { level: Level::CommandLine, file: "<this session>".into(), line: 0 },
                    message: why,
                }),
            }
        }
        if text != "{}" {
            self.document(Level::CommandLine, Path::new("<this session>"), text, |root| root, false);
        }
        if self.policies.no_command_line_extensions() {
            for source in self
                .sources
                .iter_mut()
                .filter(|source| matches!(source.level, Level::CommandLine | Level::Environment))
            {
                for key in ["hooks", "mcpServers", "marketplaces", "pluginPins", "enabled"] {
                    take(&mut source.node, key);
                }
            }
        }
    }

    fn add(&mut self, level: Level, file: PathBuf, text: Arc<str>, node: Node) {
        self.sources.push(Source { level, file, text, node });
    }

    fn report(&mut self, level: Level, file: &Path, line: u32, message: String, severity: Severity) {
        self.problems.push(Problem { severity, origin: Origin { level, file: file.into(), line }, message });
    }

    /// Takes out every command whose files are not the approved ones, and says which files those
    /// are. True when something was taken out.
    fn hold_changed(&mut self, merged: &mut Node, settings: &Settings) -> bool {
        let checker = Checker {
            paths: &self.options.paths,
            met: &self.options.met,
            project: &self.project,
            trust: &self.trust,
            data: &self.options.paths.data,
            view: self.view.as_deref(),
        };
        let folders = [self.project.cwd.clone(), self.project.root.clone()];
        for held in self.held.iter_mut().filter(|held| !held.lines.is_empty()) {
            for file in checker.complete(held, &folders) {
                self.stamps.push((file.clone(), Stamp::of(&file)));
            }
        }
        let origin = |path: &[&str]| {
            let node = merged.at(path)?;
            let source = self.sources.get(node.source)?;
            Some(Origin { level: source.level, file: source.file.clone(), line: node.line })
        };
        let mut items: Vec<(Vec<String>, Item)> = Vec::new();
        for (event, groups) in &settings.hooks {
            for (group, hooks) in groups.iter().enumerate() {
                for (index, handler) in hooks.hooks.iter().enumerate() {
                    let path =
                        ["hooks", event, &group.to_string(), "hooks", &index.to_string()].map(str::to_owned);
                    let origin = origin(&path.each_ref().map(String::as_str)).unwrap_or_default();
                    let hook =
                        Hook { event: event.clone(), handler: handler.clone(), origin, ..Hook::default() };
                    items.push((path.to_vec(), Item::of_hook(&hook)));
                }
            }
        }
        for (name, entry) in &settings.mcp_servers {
            let path = vec!["mcpServers".to_owned(), name.clone()];
            let origin = origin(&["mcpServers", name]).unwrap_or_default();
            items.push((path, Item::of_server(&McpServer::new(name.clone(), entry.clone(), origin))));
        }
        for (name, value) in &settings.env {
            let origin = origin(&["env", name]).unwrap_or_default();
            items.push((vec!["env".to_owned(), name.clone()], Item::of_variable(name, value, origin)));
        }
        let status = settings.status_line.as_ref().map(|line| ("statusLine", &line.command));
        for (key, line) in
            status.into_iter().chain(settings.api_key_helper.as_ref().map(|line| ("apiKeyHelper", line)))
        {
            items.push((vec![key.to_owned()], Item::of_line(key, line, origin(&[key]).unwrap_or_default())));
        }
        for (path, line) in lines_of_providers(settings) {
            let origin = origin(&path.each_ref().map(String::as_str)).unwrap_or_default();
            items.push((path.to_vec(), Item::of_line(&path.join("."), line, origin)));
        }
        let mut gone = Vec::new();
        for (path, item) in items {
            for file in checker.files_of(&item, &folders) {
                self.stamps.push((file.clone(), Stamp::of(&file)));
            }
            if let Err(held) = checker.check(&item, &folders) {
                // See `Config::is_closed_guard`.
                let stays = held.by_name && path[0] == "hooks" && is_guard(&path[1], item.origin.level);
                self.held.push(*held);
                // Without its command a provider would be asked without a key, or another sign-in would pay at Blink,
                // and nobody would hear why. Each start of the command looks for the yes itself.
                if !stays && !["providers", "apiKeyHelper"].contains(&path[0].as_str()) {
                    gone.push(path);
                }
            }
        }
        // The last ones first, so that the places of the others stay right.
        for path in gone.iter().rev() {
            remove_at(merged, path);
        }
        !gone.is_empty()
    }

    fn finish(mut self) -> Config {
        let fields = fields_of(&Settings::SHAPE);
        let mut merged = Node::new(Kind::Object(Vec::new()));
        let origins: Vec<Origin> = self
            .sources
            .iter()
            .map(|source| Origin { level: source.level, file: source.file.clone(), line: 0 })
            .collect();
        let of_project = |node: &Node| origins.get(node.source).is_some_and(Origin::is_of_project);
        let (paths, top) = (&self.options.paths, &self.project.root);
        for (index, source) in self.sources.iter_mut().enumerate() {
            let is_there = |place: &str| paths.resolve(top, place).symlink_metadata().is_ok();
            let origin = |line| Origin { level: source.level, file: source.file.clone(), line };
            self.problems.extend(crate::patterns::settle(&mut source.node, is_there).into_iter().map(
                |told| Problem { severity: told.severity, origin: origin(told.line), message: told.message },
            ));
            source.node.set_source(index);
            if source.level.is_project() {
                refuse_open_modes(source, &mut self.problems);
            }
            merge(&mut merged, &source.node, fields, &of_project);
        }
        for source in &self.sources {
            for member in source.node.get("hooks").map(Node::members).unwrap_or_default() {
                if let Some((severity, message)) = unknown_event(&member.key) {
                    let origin = Origin { level: source.level, file: source.file.clone(), line: member.line };
                    self.problems.push(Problem { severity, origin, message });
                }
            }
        }
        for member in merged.get("providers").map(Node::members).unwrap_or_default().to_vec() {
            if let Some(why) = crate::providers::unusable(&member.key) {
                let source = self.sources.get(member.value.source);
                let (level, file) =
                    source.map(|source| (source.level, source.file.clone())).unwrap_or_default();
                let origin = Origin { level, file, line: member.line };
                self.problems.push(Problem { severity: Severity::Warning, origin, message: why });
                remove_at(&mut merged, &["providers".to_owned(), member.key]);
            }
        }
        let mut cautious = self.problems.iter().any(|problem| problem.severity == Severity::Unsafe);
        let mut settings = protect(&mut merged, &self.sources, cautious, &self.policies);
        if settings.is_none() {
            // Can't happen while the check and the types come from one list. If it does, be careful.
            cautious = true;
            merged = Node::new(Kind::Object(Vec::new()));
            settings = protect(&mut merged, &self.sources, true, &self.policies);
        }
        let mut settings = settings.unwrap_or_default();
        if self.hold_changed(&mut merged, &settings) {
            settings = protect(&mut merged, &self.sources, cautious, &self.policies).unwrap_or_default();
        }
        for source in &self.policies.sources {
            let limit = &source.policy.spending;
            let least = |mine: &mut Option<f64>, theirs: Option<f64>| {
                *mine = match (*mine, theirs) {
                    (Some(mine), Some(theirs)) => Some(mine.min(theirs)),
                    (mine, theirs) => mine.or(theirs),
                };
            };
            least(&mut settings.budget.session_usd, limit.session_usd);
            least(&mut settings.budget.day_usd, limit.day_usd);
            least(&mut settings.budget.month_usd, limit.month_usd);
        }
        if self.policies.no_updates() {
            settings.updates.check = Some(false);
        }
        Config {
            options: self.options,
            project: self.project,
            trust: self.trust,
            sources: self.sources,
            merged,
            settings,
            policies: self.policies,
            problems: self.problems,
            held: self.held,
            cautious,
            stamps: self.stamps,
            managed: self.managed,
            view: self.view,
        }
    }
}

/// Splits settings into those that only ever protect, and all others.
fn limits_of(node: Node) -> (Node, Node) {
    let fields = fields_of(&Settings::SHAPE);
    split(node, fields, |field| crate::check::GUARDS.contains(&field.key))
}

/// What a file still says when its level is left out: all that only protects, and which servers and
/// plugins the person switched off. That is also how a no to a project's server is remembered.
fn kept_of(node: Node, level: Level) -> Node {
    let (mut kept, rest) = limits_of(node);
    for kind in ["mcpServers", "plugins"].into_iter().filter(|_| level != Level::Project) {
        let Some(mut switches) = rest.at(&["enabled", kind]).cloned() else { continue };
        if let Kind::Object(members) = &mut switches.kind {
            members.retain(|member| member.value.kind == Kind::Text("off".into()));
        }
        put(&mut kept, &format!("enabled.{kind}"), switches);
    }
    kept
}

fn split(node: Node, fields: &'static [Field], protects: fn(&Field) -> bool) -> (Node, Node) {
    let empty = Node { kind: Kind::Object(Vec::new()), ..node.clone() };
    let (mut limits, mut rest) = (empty.clone(), empty);
    let Kind::Object(members) = node.kind else { return (limits, rest) };
    let push = |to: &mut Node, member: Member| {
        if let Kind::Object(members) = &mut to.kind {
            members.push(member);
        }
    };
    for member in members {
        let field = fields.iter().find(|field| field.key == member.key);
        match field.filter(|field| protects(field)) {
            Some(Field { shape: Shape::Object(inner), .. }) => {
                let (inner_limits, inner_rest) =
                    split(member.value.clone(), inner, |field| field.who == Who::Anyone);
                push(&mut limits, Member { value: inner_limits, ..member.clone() });
                push(&mut rest, Member { value: inner_rest, ..member });
            }
            Some(_) => push(&mut limits, member),
            None => push(&mut rest, member),
        }
    }
    (limits, rest)
}

fn remove_at(root: &mut Node, path: &[String]) {
    let Some((key, above)) = path.split_last() else { return };
    let node = above.iter().try_fold(root, |node, key| match &mut node.kind {
        Kind::Object(members) => {
            members.iter_mut().find(|member| member.key == *key).map(|member| &mut member.value)
        }
        Kind::List(items) => items.get_mut(key.parse::<usize>().ok()?),
        _ => None,
    });
    match node.map(|node| &mut node.kind) {
        Some(Kind::Object(members)) => members.retain(|member| member.key != *key),
        Some(Kind::List(items)) => {
            if let Some(index) = key.parse::<usize>().ok().filter(|index| *index < items.len()) {
                items.remove(index);
            }
        }
        _ => {}
    }
}

/// At these moments a hook can refuse something. One that is missing there leaves a gap like a missing
/// `deny` rule.
pub const GUARDING_EVENTS: [&str; 3] = ["PreToolUse", "PermissionRequest", "UserPromptSubmit"];

/// The moments a hook can wait for.
const EVENTS: &[&str] = &[
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PostToolBatch",
    "PermissionRequest",
    "PermissionDenied",
    "UserPromptSubmit",
    "UserPromptExpansion",
    "PreSkillShellCommand",
    "SessionStart",
    "SessionEnd",
    "Setup",
    "Stop",
    "StopFailure",
    "Interrupt",
    "SubagentStart",
    "SubagentStop",
    "Notification",
    "PreCompact",
    "PostCompact",
    "PreModelRequest",
    "PostModelRequest",
    "PreModelSwitch",
    "PostModelSwitch",
    "ConfigChange",
    "CwdChanged",
    "DirectoryAdded",
    "FileChanged",
    "InstructionsLoaded",
    "WorktreeCreate",
    "WorktreeRemove",
    "TaskCreated",
    "TaskCompleted",
    "TeammateIdle",
    "Elicitation",
    "ElicitationResult",
    "MessageDisplay",
];

/// A hook under a misspelled event would guard nothing, and nobody would notice.
pub(crate) fn unknown_event(event: &str) -> Option<(Severity, String)> {
    if is_event(event) {
        return None;
    }
    let near = nearest(event, EVENTS.iter().copied());
    let hint = near.map(|near| format!(" Did you mean `{near}`?")).unwrap_or_default();
    let guards = near.is_some_and(|near| GUARDING_EVENTS.contains(&near));
    let severity = if guards { Severity::Gap } else { Severity::Warning };
    Some((severity, format!("There is no event `{}`, so its hooks never run.{hint}", clean(event))))
}

/// Whether hooks can wait for it, here or in the program their format comes from.
pub fn is_event(event: &str) -> bool {
    EVENTS.contains(&event)
}

/// A project can't start sessions in a mode that doesn't ask, trusted or not.
fn refuse_open_modes(source: &mut Source, problems: &mut Vec<Problem>) {
    let Some(Node { kind: Kind::Text(mode), line, .. }) = source.node.at(&["permissions", "defaultMode"])
    else {
        return;
    };
    if matches!(mode.as_str(), "auto" | "bypass") {
        problems.push(Problem {
            severity: Severity::Warning,
            origin: Origin { level: source.level, file: source.file.clone(), line: *line },
            message: format!(
                "A project can't start sessions in the mode {}. Set it in your own settings.",
                clean(mode)
            ),
        });
        take(&mut source.node, "permissions.defaultMode");
    }
}

/// What opens something up, in the sandbox. Left out while something that protects is unreadable.
const OPENINGS: &[&str] = &[
    "sandbox.enabled",
    "sandbox.autoAllow",
    "sandbox.allowUnconfined",
    "sandbox.excludedCommands",
    "sandbox.writable",
    "sandbox.readable",
    "sandbox.network.allowedDomains",
    "sandbox.network.local",
    "sandbox.network.unixSockets",
];

/// Applies what the company requires, and what an unreadable refusal requires. `None` when the
/// result doesn't fit the types.
fn protect(merged: &mut Node, sources: &[Source], cautious: bool, policies: &Policies) -> Option<Settings> {
    let by_company =
        |node: &Node| sources.get(node.source).is_some_and(|source| source.level == Level::Company);
    let only_company = |merged: &mut Node, path: &str| {
        let keys: Vec<&str> = path.split('.').collect();
        let Some(node) = merged.at(&keys) else { return };
        match &node.kind {
            Kind::List(items) => {
                let kept = items.iter().filter(|item| by_company(item)).cloned().collect();
                force(merged, path, Kind::List(kept));
            }
            _ if !by_company(node) => take(merged, path),
            _ => {}
        }
    };
    if cautious || policies.company_rules_only() {
        only_company(merged, "permissions.allow");
        only_company(merged, "permissions.additionalDirectories");
    }
    if cautious || policies.sandbox_required() {
        OPENINGS.iter().for_each(|path| only_company(merged, path));
    }
    if policies.sandbox_required() {
        force(merged, "sandbox.enabled", Kind::Bool(true));
        force(merged, "sandbox.required", Kind::Bool(true));
        force(merged, "sandbox.allowUnconfined", Kind::Bool(false));
    }
    serde_json::from_value(merged.to_value()).ok()
}
