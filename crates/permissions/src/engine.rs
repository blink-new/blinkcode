//! The decision.

mod whole;

use std::{
    borrow::Cow,
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_config::{Behavior, Config, Level, Origin, has_secret};
use blinkcode_protocol::{Access, AnsweredBy, PermissionMode, ScriptSum};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization as _;

use crate::{
    Made, Places, RuleSet, ShellParser,
    deeds::{self, Deed, Facts, host},
    facts::Word,
    folders::{Folders, Most, Wanted},
    glob::Pattern,
    judge::{
        Effect, FileUse, GOES_ONLINE, Judged, Via, Where, judge, runs_anything, shown_word, starts_anything,
    },
    made::clock,
    paths::{self, Device, Guard, Spot},
    rules::{Applies, CommandRule, Covers, NotTaken, ReadyPath, Rule, name_in, new_rule},
    sums,
    syntax::Unreadable,
    table::table,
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
    },
    /// Nothing holds it: a person, a rule of theirs or `bypass` said yes to that, or there is no
    /// sandbox on this computer.
    Outside,
}

impl Hold {
    /// In the sandbox, with nothing opened besides.
    pub fn sandbox() -> Self {
        Self::Sandbox { also_writable: Vec::new() }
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
    /// Commands always run outside it, as in rules: `docker` or `npm run dev:*`.
    pub excluded: Vec<String>,
    /// More folders to write to.
    pub writable: Vec<PathBuf>,
    /// It can open the network for a command. While it can't, one that needs the network runs
    /// outside after a yes.
    pub online: bool,
}

impl Default for Sandbox {
    fn default() -> Self {
        Self {
            works: false,
            required: false,
            auto_allow: true,
            may_leave: true,
            excluded: Vec::new(),
            writable: Vec::new(),
            online: false,
        }
    }
}

impl Sandbox {
    /// `can_confine`: whether this computer can enforce it.
    pub fn from_config(config: &Config, can_confine: bool) -> Self {
        let settings = &config.settings().sandbox;
        let root = &config.project().root;
        let may_leave = settings.allow_unconfined.unwrap_or(true) && !settings.required;
        // Whoever lets nothing leave it, or whose settings can't be read, can't switch it off.
        let is_on = settings.enabled.unwrap_or(true) || !may_leave || config.cautious();
        Self {
            works: can_confine && is_on,
            required: settings.required,
            auto_allow: settings.auto_allow.unwrap_or(true),
            may_leave,
            excluded: settings.excluded_commands.clone(),
            writable: settings.writable.iter().map(|text| config.paths().resolve(root, text)).collect(),
            online: false,
        }
    }
}

/// Rules, folders and the sandbox, ready to decide.
#[derive(Debug, Clone)]
pub struct PermissionEngine {
    rules: Vec<Ready>,
    careful: bool,
    company_is_careful: bool,
    /// Full access removes a critical path without a question.
    skips_critical: bool,
    places: Places,
    sandbox: Sandbox,
    excluded: Vec<CommandRule>,
    shell: Shell,
    /// The folders that were looked through for refused files.
    folders: Arc<Mutex<Folders>>,
    /// What commands of this session made for a while.
    made: Arc<Made>,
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
        Self { here: rule.origin.level > Level::User, broad: false, rule, path }
    }

    fn given_here(rule: Rule, places: &Places) -> Self {
        Self { here: true, ..Self::new(rule, places) }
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
    let Covers::Command(command) = &rule.covers else { return false };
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
        }
    }

    fn that_stays(self, stays: bool) -> Self {
        Self { stays, ..self }
    }

    fn at_least(self, answered_by: AnsweredBy) -> Self {
        Self { answered_by: self.answered_by.max(answered_by), ..self }
    }

    /// Two that weigh the same. The first one is told, unless only the mode asks there: that everybody knows, and what
    /// else asks has to be read. Whoever answers has to be good enough for both.
    fn beside(self, other: Self) -> Self {
        let (first, second) = (self.answered_by, other.answered_by);
        let stays = self.stays || other.stays;
        let told = if self.by_mode && !other.by_mode { other } else { self };
        Self { stays, ..told }.at_least(first).at_least(second)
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
        let mut ready: Vec<Ready> = rules.rules.into_iter().map(|rule| Ready::new(rule, &places)).collect();
        // The company's rule is named first when several decide the same.
        ready.sort_by_key(|ready| ready.rule.origin.level != Level::Company);
        Self {
            rules: ready,
            careful,
            company_is_careful,
            skips_critical: false,
            places,
            sandbox: Sandbox::default(),
            excluded: Vec::new(),
            shell: Shell::default(),
            folders: Arc::default(),
            made: Arc::default(),
        }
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
            .filter_map(|rule| match rule.covers {
                Covers::Command(rule) => Some(CommandRule { more: true, ..rule }),
                _ => None,
            })
            .collect();
        self.sandbox = sandbox;
        self
    }

    #[must_use]
    pub fn with_shell(mut self, shell: Shell) -> Self {
        self.shell = shell;
        self
    }

    /// The same rules for an agent that works in a folder of its own, such as a worktree.
    #[must_use]
    pub fn in_folder(&self, folder: impl Into<PathBuf>) -> Self {
        let places = self.places.clone().with_folder(folder);
        let same = |ready: &Ready| Ready { here: ready.here, ..Ready::new(ready.rule.clone(), &places) };
        let rules = self.rules.iter().map(same).collect();
        Self { rules, places, folders: Arc::default(), ..self.clone() }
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

    fn judged(&self, line: &str, cwd: &Path) -> Result<Vec<Judged>, Unreadable> {
        match self.shell {
            Shell::Posix => ShellParser
                .parse(line, &paths::real(cwd), &self.places)
                .map(|facts| judge(&facts, &self.places)),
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
        let set = RuleSet::new().with(Behavior::Deny, rule);
        let [found] = set.rules() else { return true };
        let same_kind = match (&found.covers, call.access) {
            (Covers::File { changes, .. }, Access::Read { .. }) => !changes,
            (Covers::File { changes, .. }, Access::Write { .. }) => *changes,
            _ => true,
        };
        let mode = PermissionMode::Bypass;
        same_kind
            && Self::new(set.clone(), self.places.clone())
                .with_shell(self.shell)
                .decide(&Call { mode, ..*call })
                .rule
                .is_some()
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
        let has_private = engine.places.private.iter().any(|place| place.starts_with(&root));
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
                || is_shut && engine.view(None).file_rule(Behavior::Allow, &spot(), false, true).is_none()
        }
    }

    pub fn places(&self) -> &Places {
        &self.places
    }

    /// The rule that keeps a file from being read, for whoever reads files without a call:
    /// instructions, `@` names, and searches that go through a folder.
    pub fn refuses_reading(&self, path: &Path) -> Option<&Rule> {
        self.refusal(&Spot::new(path), false)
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
        }
    }

    fn refusal(&self, spot: &Spot, writes: bool) -> Option<&Rule> {
        self.view(None).file_rule(Behavior::Deny, spot, writes, false)
    }

    /// Files that rules refuse to read and that are there now, for the sandbox to hide: a command
    /// can open more than its line says.
    pub fn refused_files(&self) -> RefusedFiles {
        self.refused_in(&self.places.roots, true)
    }

    /// The refused files below these folders, and with `outside` those that a rule names by
    /// their place anywhere else.
    fn refused_in(&self, folders: &[PathBuf], outside: bool) -> RefusedFiles {
        let counts = |path: &Path| outside || folders.iter().any(|folder| path.starts_with(folder));
        let patterns = self
            .rules
            .iter()
            .filter(|ready| ready.rule.behavior == Behavior::Deny)
            .filter(|ready| matches!(ready.rule.covers, Covers::File { changes: false, .. }))
            .filter_map(|ready| ready.path.as_ref())
            .filter(|path| !path.except)
            .flat_map(|path| &path.patterns);
        // The last name of each pattern: of `**/keys/**` it is `keys`, and the folder fits too.
        let mut names: Vec<&Pattern> = Vec::new();
        let mut files = Vec::new();
        let mut tops: Vec<PathBuf> = Vec::new();
        for pattern in patterns {
            let start = start_of(&pattern.fixed.exact);
            match pattern.rest.0.as_slice() {
                // `/work/secrets/**` or a single file.
                [] | [None] if pattern.fixed.exact.len() > 1 => files.extend(counts(&start).then_some(start)),
                // `.env` in any folder: not on the whole disk, only here.
                rest => {
                    names.extend(rest.iter().rev().flatten().next());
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
        let wanted = RefusedOnes { engine: self, names };
        let (found, unseen) = {
            let mut folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
            folders.walk(&apart, MOST, &wanted)
        };
        files.extend(found);
        files.retain(|path| {
            path.symlink_metadata().is_ok() && !folders.iter().any(|folder| folder.starts_with(path))
        });
        files.sort();
        files.dedup();
        RefusedFiles { files, unseen }
    }
}

/// How far a project is looked through for files that rules refuse.
const MOST: Most = Most { folders: 6_000, names: 300_000 };

/// Files that a rule refuses to read.
struct RefusedOnes<'e> {
    engine: &'e PermissionEngine,
    names: Vec<&'e Pattern>,
}

impl Wanted for RefusedOnes<'_> {
    fn may_be(&self, name: &str) -> bool {
        let fits = |name: &str| self.names.iter().any(|wanted| wanted.matches(name, true));
        if name.is_ascii() { fits(name) } else { fits(&name.nfc().collect::<String>()) }
    }

    fn is(&self, path: &Path) -> bool {
        self.engine.refusal(&Spot::from_both(path.to_path_buf(), path.to_path_buf()), false).is_some()
    }
}

/// What the sandbox hides because a rule refuses to read it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefusedFiles {
    pub files: Vec<PathBuf>,
    /// The first folder that wasn't looked through, because there are too many files. A program
    /// could read a refused file there, so the person should hear of it once.
    pub unseen: Option<PathBuf>,
}

/// The folder at the beginning of a pattern, before its first star.
fn start_of(names: &[String]) -> PathBuf {
    let mut path = if cfg!(windows) { PathBuf::new() } else { PathBuf::from("/") };
    for (index, name) in names.iter().enumerate() {
        if cfg!(windows) && index == 0 { path.push(format!("{name}\\")) } else { path.push(name) }
    }
    path
}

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
        if let Access::Execute { command, cwd, unconfined_reason } = call.access {
            return self.command(call, command, cwd, unconfined_reason.as_deref());
        }
        let for_tool = self.for_tool(call);
        let rest = match call.access {
            Access::Read { paths } => self.files(call, paths, false),
            Access::Write { paths } => self.files(call, paths, true),
            Access::Network { url } => self.page(call, url),
            Access::Mcp { server, .. } => {
                self.mode_or_ask(call, format!("a tool from {server} needs approval in this mode"))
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
        let mcp = match call.access {
            Access::Mcp { server, tool } => Some(format!("mcp__{server}__{tool}")),
            _ => None,
        };
        match &ready.rule.covers {
            Covers::Tool(name) => {
                name.matches(call.tool, false) || mcp.as_ref().is_some_and(|mcp| name.matches(mcp, false))
            }
            Covers::Named { tool, name } => {
                let same = tool == call.tool || tool == "Task" && call.tool == "Agent";
                same && name_in(call.tool, call.input)
                    .is_some_and(|given| name.matches(&given, ready.rule.behavior != Behavior::Allow))
            }
            Covers::Input { tool, key, value } => {
                tool == call.tool
                    && call.input.get(key).is_some_and(|given| {
                        let given = given.as_str().map_or_else(|| given.to_string(), str::to_owned);
                        value.matches(&given, false)
                    })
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
    /// take files out again.
    fn file_rule(self, behavior: Behavior, spot: &Spot, writes: bool, named: bool) -> Option<&'e Rule> {
        // A permission must fit where the file really is; a refusal fits either way.
        let names = match behavior {
            Behavior::Allow => &spot.names()[1..],
            _ => &spot.names()[..],
        };
        let fold = behavior != Behavior::Allow || cfg!(windows);
        let mut found: Option<&Ready> = None;
        for ready in self.rules(behavior) {
            let (Covers::File { changes, .. }, Some(path)) = (&ready.rule.covers, &ready.path) else {
                continue;
            };
            let counts = match behavior {
                // Who may change a file may read it. Who may not read it may not change it.
                Behavior::Allow => *changes || !writes,
                _ => writes || !*changes,
            };
            if !counts || !names.iter().any(|names| path.covers(names, fold)) || named && !path.names_a_file {
                continue;
            }
            match (path.except, found) {
                (false, None) => found = Some(ready),
                (true, Some(before)) if before.rule.origin.file == ready.rule.origin.file => found = None,
                _ => {}
            }
        }
        found.map(|ready| &ready.rule)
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
        if let Some(finding) = self.never(file).or_else(|| self.private(mode, file)) {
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
        let is_kept = |spot: &Spot| spot.both().any(|path| self.engine.places.is_kept(path)).then_some(());
        let is_shut = |spot: &Spot| spot.both().any(|path| self.engine.places.is_shut(path)).then_some(());
        // `private` refuses it everywhere else.
        let is_open = mode == PermissionMode::Bypass && !in_sandbox && !file.names;
        if is_open && self.any_spot(file, is_shut).is_some() {
            let why = format!(
                "it uses {}, which your settings keep from being read (`sandbox.unreadable`)",
                file.shown
            );
            return Some(self.closed_by_settings(file, why));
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
        Some(if holds { Finding::new(Answer::Deny, why) } else { self.closed_by_settings(file, why) })
    }

    /// A place that the settings close, in full access and without walls. Our own tools keep away from it, and a command
    /// runs. What the company closed is a question.
    fn closed_by_settings(self, file: &FileUse, why: String) -> Finding {
        let by_company =
            |spot: &Spot| spot.both().any(|path| self.engine.places.is_closed_by_company(path)).then_some(());
        if self.any_spot(file, by_company).is_some() {
            return Finding::new(Answer::Ask, why).at_least(AnsweredBy::Person).that_stays(true);
        }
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
        let fine = |inside: fn(&Places, &Path) -> bool| match &file.place {
            Where::At(spots) => spots.iter().all(|spot| inside(places, &spot.real)),
            Where::Below(spots) => !file.writes && spots.iter().all(|spot| inside(places, &spot.real)),
            Where::Listed(files) => !file.writes && files.folders.iter().all(|folder| inside(places, folder)),
            Where::Unknown => false,
        };
        if !file.writes {
            // The sandbox hides the folders with keys, and shows these names to any command.
            if held && file.only_names && !self.goes_out {
                return Finding::new(Answer::Fine, "it only shows names");
            }
            if !fine(Places::may_read) {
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
        let in_reach = |places: &Places, path: &Path| places.in_project(path);
        if edits && fine(in_reach) {
            return Finding::new(Answer::Fine, "this mode allows changes in the project");
        }
        if held && file.is_renewed {
            return Finding::new(Answer::Fine, "a tool fills that folder again");
        }
        // A project can lie in there too, and that is no temporary file.
        if (edits || held) && fine(|places, path| places.in_temp(path) && !places.in_project(path)) {
            return Finding::new(Answer::Fine, "it writes to the folder for temporary files");
        }
        let why = match file.place {
            Where::Unknown | Where::Below(_) | Where::Listed(_) => {
                format!("it changes {}, but the exact file is unknown until the command runs", file.shown)
            }
            Where::At(_) if fine(in_reach) && self.shows_edit => {
                let finding = Finding::new(Answer::Ask, "this mode asks before changing files");
                return Finding { by_mode: true, ..finding }.about(file);
            }
            Where::At(_) if fine(in_reach) => {
                format!("this command changes {}, {BY_MODE}", file.shown)
            }
            Where::At(_) => format!("it changes {}, which is outside the project", file.shown),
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
        let refused = self.engine.refused_in(&folders, false);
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
                        && host.as_ref().is_some_and(|host| wanted.matches(host, true))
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

    fn command(self, call: &Call<'_>, line: &str, cwd: &Path, leaves: Option<&str>) -> Evaluation {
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
            Err(why) => return self.unreadable(call, line, leaves, &why),
        };
        let leaves = leaves.filter(|_| sandbox.works);
        let goes_out = leaves.is_some() || judged.iter().any(|part| self.leaves(part));
        let view = Self { leaves: leaves.is_some(), goes_out, ..self };
        let finding = stricter(for_tool, view.line(call.mode, line, &judged, leaves));
        let hold = view.hold(call.mode, &judged);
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
        for (index, part) in judged.iter().enumerate() {
            let finding = self.part(mode, judged, index, whole);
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
            let why = self.about_all(mode, judged, &asks);
            // A rule that asks isn't forgotten because another part is worse.
            let rule = asks.iter().find_map(|(_, finding)| finding.rule.clone());
            let stays = asks.iter().any(|(_, finding)| finding.stays);
            worst =
                asks.into_iter().next().map(|(_, first)| Finding { why, for_judge, rule, stays, ..first });
        }
        let mut finding = worst.unwrap_or_else(|| Finding::new(Answer::Fine, "it does nothing"));
        if finding.level != Answer::Fine {
            finding.destructive |= destructive;
            finding = finding.at_least(answered_by);
        }
        if finding.level == Answer::Deny || mode == PermissionMode::Bypass && self.engine.sandbox.may_leave {
            return finding;
        }
        if let Some(reason) = leaves {
            let (destructive, answered_by) = (finding.destructive, finding.answered_by);
            let (level, why) = if !self.engine.sandbox.may_leave {
                (Answer::Deny, STAYS.to_owned())
            } else if mode == PermissionMode::Plan {
                (Answer::Deny, PLANS_STAY.to_owned())
            } else {
                let why = format!("{LEAVES}: “{}”", reason.trim());
                (Answer::Ask, with_more(why, self.opened_by_a_yes(judged).as_deref()))
            };
            let for_judge = Some(LEAVES.into());
            return Finding { destructive, answered_by, for_judge, ..Finding::new(level, why) };
        }
        // A yes, or a rule, to leave the sandbox was for one part. The others would go with it.
        let more_go = self.goes_out
            && mode != PermissionMode::Bypass
            && judged.iter().any(|part| self.goes_along(part));
        match finding.level {
            _ if !more_go => finding,
            _ if mode == PermissionMode::Plan => Finding::new(Answer::Deny, PLANS_STAY_APART),
            Answer::Fine => {
                let why = "part of this command must run outside the sandbox, so the rest runs there too";
                Finding::new(Answer::Ask, why)
            }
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
        sandbox.works
            && (part.outside
                || part.network && !sandbox.online
                || self.excluded(part)
                || self.moves_git(part))
    }

    /// Files that say where Git finds its settings. The sandbox never opens them.
    fn moves_git(self, part: &Judged) -> bool {
        part.files
            .iter()
            .filter(|file| file.writes)
            .any(|file| self.any_spot(file, |spot| spot.both().any(paths::moves_git).then_some(())).is_some())
    }

    /// Where the line runs, now or after a yes.
    fn hold(self, mode: PermissionMode, judged: &[Judged]) -> Hold {
        let sandbox = &self.engine.sandbox;
        if !sandbox.works || self.leaves {
            return Hold::Outside;
        }
        let closed: Vec<PathBuf> = judged.iter().flat_map(|part| self.closed(part)).collect();
        // In `bypass` nobody said yes to anything. Without a reason a line stays in the sandbox,
        // unless all it does has to be outside and changes no place that is closed.
        let goes_out = judged.iter().any(|part| self.leaves(part))
            && (mode != PermissionMode::Bypass
                || closed.is_empty()
                    && !judged.iter().any(|part| self.goes_along(part) || self.moves_git(part)));
        if goes_out {
            return Hold::Outside;
        }
        let mut also_writable =
            if matches!(mode, PermissionMode::Bypass | PermissionMode::Plan) { Vec::new() } else { closed };
        also_writable.sort();
        also_writable.dedup();
        Hold::Sandbox { also_writable }
    }

    /// The files a command names for changing that the sandbox keeps closed.
    fn closed(self, part: &Judged) -> Vec<PathBuf> {
        let places = &self.engine.places;
        let spots = part.files.iter().filter(|file| file.writes).flat_map(|file| match &file.place {
            Where::At(spots) => spots.as_slice(),
            _ => &[],
        });
        let closed = spots.filter(|spot| {
            !self.can_write(&spot.real) || paths::guarded(spot, places) == Some(Guard::Always)
        });
        closed.map(|spot| spot.real.clone()).collect()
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
        places.in_project(real)
            || places.in_temp(real)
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

    /// One command of a line.
    fn part(self, mode: PermissionMode, all: &[Judged], index: usize, whole: Option<&'e Rule>) -> Finding {
        let part = &all[index];
        let applying = |behavior: Behavior, wanted: Applies| {
            self.rules(behavior).map(|ready| &ready.rule).find(|rule| match &rule.covers {
                Covers::Command(command) => {
                    let counts = self.mode != PermissionMode::Bypass || rule.origin.level == Level::Company;
                    (wanted == Applies::Yes || counts) && self.applies(command, all, index) >= wanted
                }
                _ => false,
            })
        };
        if let Some(rule) = applying(Behavior::Deny, Applies::Yes) {
            return refused(rule);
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
        if let Some(finding) =
            part.files.iter().find_map(|file| self.never(file).or_else(|| self.private(mode, file)))
        {
            return finding;
        }
        let in_sandbox = self.engine.sandbox.works && !self.leaves && !self.leaves(part);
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
            finding.that_stays(self.engine.places.has_closed_by_company())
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
        let guarded = part.files.iter().filter(|_| mode != PermissionMode::Bypass);
        let guarded = guarded.filter_map(|file| self.guarded(file));
        let questions =
            [over_a_disk, always, perhaps_refused, careful, unkept, veiled, by_rule, kept, found_open];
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
    fn applies(self, rule: &CommandRule, all: &[Judged], index: usize) -> Applies {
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
        let Some(before) = rule.before.as_deref().filter(|_| own != Applies::No) else { return own };
        let leads_here = |at: &usize| {
            let other = &all[*at];
            if before.is_piped {
                other.pipe.0 == part.pipe.0 && other.pipe.1 == part.pipe.1 && other.pipe.2 < part.pipe.2
                    || all.get(*at..=index).is_some_and(runs_what_it_prints)
            } else {
                *at < index && other.pipe.0 == part.pipe.0
            }
        };
        let leads = (0..all.len()).filter(|at| *at != index).filter(leads_here);
        own.min(leads.map(|at| self.applies(&before.rule, all, at)).max().unwrap_or(Applies::No))
    }

    /// The settings close a place, and this line runs without the walls that keep it so.
    fn nothing_keeps_closed_places(self, all: &[Judged]) -> bool {
        let (kept, shut) = self.engine.places.closed();
        let has_closed = !kept.is_empty() || !shut.is_empty();
        has_closed && (!self.engine.sandbox.works || self.leaves || all.iter().any(|part| self.leaves(part)))
    }

    /// `bypass` takes away the questions. The settings about leaving the sandbox still hold.
    fn in_bypass(self, part: &Judged) -> Finding {
        if self.leaves(part) && !self.engine.sandbox.may_leave {
            return Finding::new(Answer::Deny, STAYS);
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
            return Finding { destructive: true, ..Finding::new(Answer::Ask, why) };
        }
        let everything = whole.is_some()
            || matches!(rule.map(|rule| &rule.covers), Some(Covers::Command(command)) if command.everything);
        let rule =
            rule.filter(|_| everything || part.uncovered.is_none() && (part.hidden.is_none() || named));
        if self.leaves(part) {
            return self.leaving(mode, part, rule);
        }
        if let Some(rule) = rule {
            // The rule is about the command. Where its output goes is another matter.
            let more = part.files.iter().filter(|file| match file.via {
                Via::Redirect => whole.is_none(),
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
                && !places.in_project(&spot.real)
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
    fn leaving(self, mode: PermissionMode, part: &Judged, rule: Option<&Rule>) -> Finding {
        if !self.engine.sandbox.may_leave {
            return Finding::new(Answer::Deny, STAYS);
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
            (Some(finding), _) => finding,
            (None, Some(rule)) => allowed(rule),
            (None, None) if part.why == GOES_ONLINE => Finding::new(Answer::Ask, NEEDS_NETWORK),
            (None, None) => Finding::new(Answer::Ask, ONLY_OUTSIDE),
        }
    }

    /// Whether a rule says that its command may leave the sandbox: it names one that can't work
    /// inside, as `Bash(docker ps:*)` and `Bash(git push:*)` do. `Bash(git:*)` doesn't.
    fn opens_the_way(self, rule: &Rule) -> bool {
        let Covers::Command(command) = &rule.covers else { return false };
        let mut name = String::new();
        let known = command.words.iter().filter(|word| !word.starts_with('-')).any(|word| {
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(word);
            table().command(&name).is_some_and(|entry| entry.outside || entry.net)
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
            Where::At(spots) => spots.iter().all(|spot| self.can_write(&spot.real)),
            Where::Below(_) | Where::Listed(_) | Where::Unknown => true,
        }
    }

    fn is_close(self, file: &FileUse) -> bool {
        let places = &self.engine.places;
        matches!(&file.place, Where::At(spots) if spots.iter().all(|spot| places.in_project(&spot.real) || places.in_temp(&spot.real)))
    }

    fn excluded(self, part: &Judged) -> bool {
        self.engine
            .excluded
            .iter()
            .any(|rule| rule.allows(part, self.engine.places.roots.first().map(PathBuf::as_path)).is_some())
    }

    /// The permission that covers this command, or the one that started it together with this one,
    /// as `Bash(xargs evil:*)` does. That is the second value.
    fn permission(self, all: &[Judged], index: usize, leaves: bool) -> Option<(&'e Rule, bool)> {
        let part = &all[index];
        let covering = |part: &Judged, least: usize| {
            self.rules(Behavior::Allow)
                .map(|ready| &ready.rule)
                .filter(|rule| !leaves || self.opens_the_way(rule))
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

    fn unreadable(self, call: &Call<'_>, line: &str, leaves: Option<&str>, why: &Unreadable) -> Evaluation {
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
        let hold = Some(Self { leaves, ..self }.hold(call.mode, &[]));
        let finding = if leaves && !sandbox.may_leave {
            Finding::new(Answer::Deny, STAYS)
        } else if call.mode == PermissionMode::Plan && (leaves || !sandbox.works) {
            Finding::new(Answer::Deny, format!("it can't be checked: {why}, {WHILE_PLANNING}"))
        } else {
            let finding = Finding::new(Answer::Ask, format!("it can't be checked: {why}"));
            // One of them may be about something in this line.
            let finding =
                if strict || self.engine.careful { finding.at_least(AnsweredBy::Hook) } else { finding };
            // Only full access wants to know that, and looking costs time.
            let stays = self.mode == PermissionMode::Bypass
                && (self.engine.company_is_careful || self.looks_serious(line, call));
            finding.that_stays(stays)
        };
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
            Access::Mcp { server, tool } => {
                Offer { rule: format!("mcp__{server}__{tool}"), covers: format!("{tool} of {server}") }
            }
            Access::Read { .. } | Access::Write { .. } => for_file(finding.file.as_ref()?)?,
            Access::None | Access::Execute { .. } => return None,
        };
        let ready = self.try_out(&offer.rule)?;
        let view = View { extra: Some(&ready), ..self };
        (view.answer(call).action == Action::Allow).then_some(offer)
    }

    fn offer_for_command(self, mode: PermissionMode, line: &str, judged: &[Judged]) -> Option<Offer> {
        // The first part that needs a yes. One rule has to be enough for the whole line.
        let (part, needed) = judged.iter().enumerate().find_map(|(index, part)| {
            let needed = self.part(mode, judged, index, None);
            (needed.level == Answer::Ask).then_some((part, needed))
        })?;
        let mut offers: Vec<Offer> =
            needed.file.iter().filter(|file| !file.names).filter_map(for_file).collect();
        let words: Option<Vec<&Word>> = part.words.iter().map(|word| word.literal().map(|_| word)).collect();
        if let (Some(count), Some(words), false) = (part.named_by, words, runs_anything(&part.path)) {
            // A star in a word stands for itself. Bare it would open the rule to everything.
            let one = |word: &&Word| shown_word(word).replace('*', "\\*");
            let text = |words: &[&Word]| words.iter().map(one).collect::<Vec<_>>().join(" ");
            let where_to = if self.leaves(part) { ", outside the sandbox" } else { "" };
            // `npm run build` says what happens; `rm` alone doesn't.
            let known = part.path.first().is_some_and(|name| table().command(name).is_some());
            if (2..=3).contains(&count) && words.len() >= count && known {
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

    fn try_out(self, text: &str) -> Option<Ready> {
        let origin = Origin { level: Level::User, ..Origin::default() };
        let mut set = RuleSet::new();
        set.add(Behavior::Allow, text, origin);
        set.rules.pop().map(|rule| Ready::given_here(rule, &self.engine.places))
    }
}

const LEAVES: &str = "it wants to run outside the sandbox";
const NEEDS_NETWORK: &str = "this command needs the network, so it runs outside the sandbox after approval";
const ONLY_OUTSIDE: &str = "this command only works outside the sandbox, so it needs approval";
const UNKEPT: &str = "this command runs outside the sandbox, so blocked files and folders aren't protected";
const BY_MODE: &str = "so this mode asks for approval";
const STAYS: &str = "your settings let no command run outside the sandbox (`sandbox.allowUnconfined`)";
const PLANS_STAY: &str = "in plan mode no command runs outside the sandbox";
const PLANS_STAY_APART: &str = "part of this command must run outside the sandbox, and in plan mode the rest \
                                can't go there with it. Run them one by one";
const WHILE_PLANNING: &str = "and nothing is changed while a plan is made";
const CAREFUL: &str = "Blink Code can't read a rule or setting. Every call needs approval until it's fixed.";

/// The rule for one file, by its full path.
fn for_file(file: &FileUse) -> Option<Offer> {
    let Where::At(spots) = &file.place else { return None };
    let [spot] = spots.as_slice() else { return None };
    let path = spot.real.to_string_lossy().replace('\\', "/");
    if path.contains(['*', '?', '[', ']', '(', ')', '\\', '!']) {
        return None;
    }
    let (tool, does) = if file.writes { ("Edit", "changing") } else { ("Read", "reading") };
    let rest = if spot.real.is_dir() { " and everything in it" } else { "" };
    let rule = if path.starts_with('/') { format!("{tool}(/{path})") } else { format!("{tool}({path})") };
    Some(Offer { rule, covers: format!("{does} {path}{rest}") })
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

/// `bash -c "$(curl …)"` and `bash <(curl …)` are a pipe in other words. The last one runs what the first one prints.
fn runs_what_it_prints(parts: &[Judged]) -> bool {
    let [printing @ .., last] = parts else { return false };
    let words = &last.words;
    let is_file = |word: &Word| word.unknown().is_some_and(|unknown| unknown.number);
    let gets = words.windows(2).any(|pair| pair[0].literal() == Some("-c") && pair[1].literal().is_none())
        || words.get(1).is_some_and(is_file);
    gets && !printing.is_empty() && !last.substitution && printing.iter().all(|part| part.substitution)
}

/// Several reasons to ask at once.
fn together(questions: impl Iterator<Item = Finding>) -> Option<Finding> {
    questions.reduce(Finding::beside)
}

/// A question that stands whatever comes after it, unless that is a refusal.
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
        .at_least(AnsweredBy::Hook)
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
        reason: if finding.level == Answer::Ask { capitalized(&finding.why) } else { sentence(&finding.why) },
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

/// Another sentence behind this one.
fn with_more(why: String, more: Option<&str>) -> String {
    let Some(more) = more else { return why };
    let end = if why.ends_with(['.', '”', '!', '?']) { "" } else { "." };
    format!("{why}{end} {}", sentence(more).trim_end_matches('.'))
}

fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() <= 60 && line.len() == text.len() {
        return line.to_owned();
    }
    format!("{}…", line.chars().take(60).collect::<String>())
}

/// This computer, the network around it, or the address where a cloud keeps its keys.
fn is_private(host: &str) -> bool {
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
