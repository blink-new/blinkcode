//! What a command may touch. This is the only place that decides it: whoever says yes to a
//! command asks here what holds for it. Whether to ask the person is decided elsewhere.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_api::Confinement;
use blinkcode_config::{Config, LanguageServer, Level, ProjectFiles, SandboxNetwork, with_tilde};
use blinkcode_permissions::{Hold, Led};
use blinkcode_protocol::{OTHER_COMPUTERS, PermissionMode, away, is_on_another_computer};
use blinkcode_tools::{
    Formatters, Helper,
    lsp::{Server, Servers},
};

use super::{
    Note,
    extensions::is_own,
    trial::{SecondLook, Trial},
    wide,
};

/// Why a command can't run as it was to. Neither ever turns into a command without walls by
/// itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Nothing can be confined on this computer. It may run outside, after a yes.
    NeedsYes(String),
    /// In no mode, whatever the reason.
    Never(String),
}

/// Places that are closed besides, as the settings and the rules are at this moment, and those that are open.
#[derive(Debug, Clone, Default)]
pub struct Closed {
    /// Nothing changes them.
    pub read_only: Vec<PathBuf>,
    /// Nothing reads them, because the settings or a rule say so.
    pub unreadable: Vec<PathBuf>,
    /// Places inside those that are open all the same.
    pub readable: Vec<PathBuf>,
    /// Folders of the session that lie in one and aren't.
    pub not_open: Vec<PathBuf>,
    /// What rules let our tools change outside the project. Commands write there too.
    pub changeable: Vec<PathBuf>,
    /// Variables that no command in the sandbox gets.
    pub variables: Vec<String>,
    /// The other way round: folders that the agent has made in this session. Commands write there.
    pub made: Vec<PathBuf>,
}

/// What holds the commands of a session, for scripts and for the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    Sandbox {
        /// A yes, a rule or a mode can let a command run outside it.
        may_leave: bool,
    },
    /// They run without walls: those that only read or that a rule allows, and the others after a yes
    /// or in the mode that asks about nothing. Says why.
    Outside(String),
    /// None runs. Says why.
    NoneRuns(String),
}

/// What holds for the commands of one session.
#[derive(Debug, Clone)]
pub struct Walls {
    /// The project, where the session works, added folders, and what the settings open. The real
    /// ones, as they were when the session began.
    folders: Vec<PathBuf>,
    /// The project and where the session works, when that is too much for one project. Nothing is
    /// written there without a yes.
    wide: Vec<PathBuf>,
    /// In a worktree, the main folder of the project, unless the person added it.
    main: Option<PathBuf>,
    /// Where the whole output of a command goes, for the next one to read.
    outputs: PathBuf,
    /// Besides what the sandbox itself hides.
    hidden: Vec<PathBuf>,
    /// What belongs to the main folder, while the session works in a worktree. It can be read.
    left_alone: Vec<PathBuf>,
    /// May be read although the sandbox hides them, and sockets of programs outside.
    readable: Vec<PathBuf>,
    sockets: Vec<PathBuf>,
    is_on: bool,
    may_leave: bool,
    /// Without that, what the settings name still may. The rules know which it is.
    excluded_may: bool,
    /// A session without a sandbox doesn't start. Who asks for that, and what to do about it.
    must_hold: Option<String>,
    sandbox: Sandbox,
    cautious: bool,
    trusted: bool,
}

/// Whether commands can be confined here. The answer takes the time of a trial, so nobody waits
/// for it at the start who doesn't need it.
#[derive(Debug, Clone)]
enum Sandbox {
    Ours(Trial),
    #[cfg(test)]
    Known(Option<&'static str>),
}

impl Sandbox {
    fn why_unconfined(&self) -> Option<&'static str> {
        match self {
            Self::Ours(trial) => trial.why_unconfined(),
            #[cfg(test)]
            Self::Known(answer) => *answer,
        }
    }
}

/// The folders of a session, by what its commands may do there. The real ones.
pub struct Folders {
    /// They write there: the project, where the session works, and what the settings add.
    pub open: Vec<PathBuf>,
    /// The project and where the session works, when that is too much for one project.
    pub wide: Vec<PathBuf>,
}

/// The project and where the session works, unless that is too much for one project. Commands write there.
pub fn own_folders(config: &Config) -> Vec<PathBuf> {
    let project = config.project();
    let own = [&project.root, &project.cwd].map(|folder| folder.canonicalize().unwrap_or(folder.clone()));
    if wide::is_too_wide(&own[0], &wide::homes(config)) { Vec::new() } else { own.into() }
}

pub fn folders(config: &Config, cwd: &Path, led: &Led) -> Folders {
    let settings = config.settings();
    let project = &config.project().root;
    // A folder that is added begins where the session works, and a place of the sandbox at the top of the project, as
    // the rules read both.
    let at = &config.project().cwd;
    let added =
        settings.permissions.additional_directories.iter().map(|text| config.paths().resolve(at, text));
    let named = settings.sandbox.writable.iter().map(|text| config.paths().resolve(project, text));
    let mut open: Vec<_> = added.chain(named).filter_map(|folder| led.leads_to(&folder)).collect();
    let real = |folder: PathBuf| folder.canonicalize().unwrap_or(folder);
    let own = [project.clone(), cwd.to_owned()].map(real);
    if wide::is_too_wide(&own[0], &wide::homes(config)) {
        // Whoever wants the home folder as a project names it, once.
        let is_named = |own: &PathBuf| open.iter().any(|folder| own.starts_with(folder));
        let mut wide: Vec<_> = own.into_iter().filter(|own| !is_named(own)).collect();
        wide.dedup();
        return Folders { open, wide };
    }
    open.extend(own);
    open.extend(repository_of(project).map(real));
    Folders { open, wide: Vec::new() }
}

impl Walls {
    /// `cautious` means that something that protects the person could not be read.
    pub fn new(
        config: &Config,
        led: &Led,
        trial: &Trial,
        cwd: &Path,
        outputs: &Path,
        cautious: bool,
    ) -> Self {
        let settings = &config.settings().sandbox;
        let project = &config.project().root;
        let place = |text: &String| config.paths().resolve(project, text);
        let Folders { open, wide } = folders(config, cwd, led);
        let repository = repository_of(project);
        // The main folder of a worktree stays as it is, unless the person added it.
        let main = &config.project().main;
        let mut left_alone = Vec::new();
        let is_left_alone = main != project && !open.contains(main);
        if is_left_alone {
            // In the repository, which has to be open for commits, these three belong to the main
            // folder alone. Without them nothing there can be committed, staged or switched. The
            // worktree has its own.
            let own = |git: &PathBuf| ["HEAD", "index", "logs/HEAD"].map(|name| git.join(name));
            left_alone.extend(repository.iter().flat_map(own).filter(|place| place.exists()));
            // A worktree can be made around it.
            left_alone.extend(main.starts_with(project).then(|| main.clone()));
        }
        let nothing_may = settings.allow_unconfined == Some(false) || settings.required;
        Self {
            folders: open,
            wide,
            main: is_left_alone.then(|| main.clone()),
            // A folder of their own: commands may write there, and to nothing else that is ours.
            outputs: outputs.join("commands"),
            left_alone,
            hidden: [ours(config), other_computers()].concat(),
            readable: {
                let named = readable(config).into_iter().filter_map(|path| led.leads_to(&path));
                let path = std::env::var_os("PATH").unwrap_or_default();
                named.chain(own_on_other_computers(wide::homes(config), &path)).collect()
            },
            sockets: places_of(config, "network.unixSockets", is_own, &place),
            is_on: cautious || nothing_may || settings.enabled != Some(false),
            may_leave: !nothing_may && !settings.only_excluded_leave,
            excluded_may: !nothing_may,
            must_hold: settings.fail_if_unavailable.then(|| who_wants_it(config)),
            sandbox: Sandbox::Ours(trial.clone()),
            cautious,
            trusted: false,
        }
    }

    /// A folder that brings nothing to say yes to is as good as one the person trusts. Never the
    /// home folder, one above it or the whole disk: a mistake there would reach everything. The
    /// build of a pull request brings what its author wants, so there it takes a yes.
    pub fn trusting(self, config: &Config, brings_nothing: bool) -> Self {
        let trust = config.trust();
        let nothing_to_ask = brings_nothing && config.project_files() == ProjectFiles::Folder;
        Self { trusted: trust.can_be_kept && (trust.trusted || nothing_to_ask), ..self }
    }

    /// Whether the folder counts as trusted now: the person said yes to it, or it brings nothing to say
    /// yes to.
    pub fn is_trusted(&self) -> bool {
        self.trusted
    }

    /// Where commands write, if nothing closes it.
    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    /// Why this computer can't confine a command, if it can't. Waits for the trial of this start.
    pub fn why_unconfined(&self) -> Option<&'static str> {
        self.sandbox.why_unconfined()
    }

    /// Why no session starts here. Waits for the trial when the settings ask for a sandbox.
    pub fn refuses_to_start(&self) -> Option<String> {
        let wanted = self.must_hold.as_ref().filter(|_| self.is_on)?;
        let why = only_why(self.why_unconfined()?);
        Some(format!(
            "Blink Code doesn't start without a sandbox, because `sandbox.failIfUnavailable` is on. {why} {wanted}"
        ))
    }

    /// Why the mode without questions isn't for this person here: as root a mistake reaches the
    /// whole system, so something has to hold it, our sandbox or a container.
    pub fn needs_questions(&self) -> Option<&'static str> {
        let is_held = || self.is_on && self.why_unconfined().is_none() || is_in_a_container();
        (is_root() && !is_held()).then_some(
            "Running commands as root without approval requires a sandbox or container, and neither is available. \
             Switch to another account or permission mode.",
        )
    }

    /// Whether it is in the main folder, and in no folder in there that is the session's own.
    fn is_in_main(&self, path: &Path) -> bool {
        let Some(main) = &self.main else { return false };
        let is_own = |folder: &PathBuf| path.starts_with(folder) && !folder.starts_with(main.join(".git"));
        path.starts_with(main) && !self.folders.iter().any(is_own)
    }

    /// Folders of the session where a command writes nothing without a yes.
    pub fn wide(&self) -> &[PathBuf] {
        &self.wide
    }

    /// Where the whole output of a command goes.
    pub fn outputs(&self) -> &Path {
        &self.outputs
    }

    /// The mode when the command line names none. What the settings and the company say comes
    /// first. Else edits in the project go through where nothing can be lost: the person trusts
    /// the folder, commands are confined, and every change can be taken back.
    ///
    /// When that rests on a remembered answer, the second part looks again.
    pub fn start_mode(&self, config: &Config) -> (PermissionMode, Option<SecondLook>) {
        let (edits, settings) = (PermissionMode::AcceptEdits, config.settings());
        let is_free = settings.permissions.default_mode.is_none() && config.may_use_mode(edits).is_ok();
        let is_safe = self.trusted && settings.sessions.undo != Some(false) && !self.cautious;
        if is_free
            && is_safe
            && self.is_on
            && let Sandbox::Ours(trial) = &self.sandbox
            && trial.is_likely()
        {
            return (edits, trial.second_look());
        }
        (config.start_mode(), None)
    }

    /// They run code of the project, so only in one the person trusts. Plugins can describe more.
    pub fn language_servers(&self, of_plugins: Vec<LanguageServer>) -> Option<Arc<Servers>> {
        let described = |one: LanguageServer| Server {
            name: one.name,
            command: [vec![one.command], one.args].concat(),
            endings: one.endings,
            markers: Vec::new(),
            outermost: false,
            must_be_asked: false,
            settings: one.settings,
        };
        let all = of_plugins.into_iter().map(described);
        self.trusted.then(|| Arc::new(all.fold(Servers::new(), Servers::with_described)))
    }

    /// They read the settings of the project, and some run what stands there. The same holds.
    pub fn formatters(&self, config: &Config) -> Option<Arc<Formatters>> {
        self.trusted.then(|| Arc::new(Formatters::new(config.settings().formatters.clone())))
    }

    /// What holds for programs that run by themselves after an edit. Nobody is asked about one. So
    /// without walls only those run that the person named, or all of them in the mode that asks about
    /// nothing.
    pub fn helper(&self, mode: PermissionMode, helper: Helper, closed: &Closed) -> Option<Confinement> {
        match self.confinement(mode, &Hold::sandbox(), closed) {
            Ok(Confinement::None) | Err(Refused::NeedsYes(_)) => {
                let runs = helper == Helper::Named || mode == PermissionMode::Bypass;
                (runs && !self.cautious).then_some(Confinement::None)
            }
            Ok(confined) => Some(confined),
            Err(Refused::Never(_)) => None,
        }
    }

    /// Waits for the trial of the sandbox.
    pub fn held(&self, mode: PermissionMode, attended: bool) -> Held {
        let why = match self.confinement(mode, &Hold::sandbox(), &Closed::default()) {
            Ok(Confinement::Sandbox { .. }) => return Held::Sandbox { may_leave: self.may_leave },
            Ok(Confinement::None) => "The sandbox is off in settings.".into(),
            Err(Refused::NeedsYes(why)) => why,
            Err(Refused::Never(why)) => return Held::NoneRuns(why),
        };
        // While something can't be read, even a command that only reads takes a yes.
        let may_ask = attended && !matches!(mode, PermissionMode::Plan | PermissionMode::DontAsk);
        let runs = may_ask || !self.cautious;
        if runs { Held::Outside(why) } else { Held::NoneRuns(why) }
    }

    pub fn confinement(
        &self,
        mode: PermissionMode,
        hold: &Hold,
        closed: &Closed,
    ) -> Result<Confinement, Refused> {
        let also_writable = match hold {
            Hold::Outside if self.may_leave || self.excluded_may => return Ok(Confinement::None),
            Hold::Outside => {
                return Err(Refused::Never(
                    "Settings block all commands outside the sandbox (`sandbox.allowUnconfined`).".into(),
                ));
            }
            Hold::Sandbox { .. } if !self.is_on => return Ok(Confinement::None),
            Hold::Sandbox { also_writable } => also_writable,
        };
        if let Some(why) = self.sandbox.why_unconfined() {
            return Err(if self.may_leave {
                Refused::NeedsYes(why.to_owned())
            } else {
                Refused::Never(format!("{} Settings block all commands without a sandbox.", only_why(why)))
            });
        }
        let mut writable = vec![as_folder(&self.outputs)];
        // A plan changes nothing. The sandbox gives each session a temporary folder of its own.
        if mode != PermissionMode::Plan {
            let is_in_another = |folder: &PathBuf| {
                self.folders.iter().any(|other| other != folder && folder.starts_with(other))
            };
            let is_open = |folder: &&PathBuf| !leads_elsewhere(folder) && !closed.not_open.contains(folder);
            let folders = self.folders.iter().filter(is_open);
            // A place in a project can be a file, such as `.vscode/tasks.json`.
            writable.extend(
                folders.map(|folder| if is_in_another(folder) { folder.clone() } else { as_folder(folder) }),
            );
            writable.push("/tmp".into());
            writable.extend_from_slice(&closed.made);
            let named =
                closed.changeable.iter().filter(|path| !self.is_in_main(path) && !leads_elsewhere(path));
            writable.extend(named.cloned());
            // Full access shows nobody the question, and a model that remembers a path means its worktree.
            let is_meant = |path: &&PathBuf| mode != PermissionMode::Bypass || !self.is_in_main(path);
            writable.extend(also_writable.iter().filter(is_meant).cloned());
        }
        let (unreadable, far) = self.without_other_computers(&closed.unreadable);
        let (read_only, _) = self.without_other_computers(&closed.read_only);
        let readable: Vec<PathBuf> = {
            let named = self.readable.iter().filter(|path| !is_below(path, &unreadable));
            let all: BTreeSet<_> = named.chain(&closed.readable).collect();
            // Nobody looks at another computer while the question is open.
            let stays = |path: &&PathBuf| is_on_another_computer(path) || !leads_elsewhere(path);
            all.into_iter().filter(stays).filter(|path| !is_in_one(path, &far)).cloned().collect()
        };
        // To hide something the sandbox looks at it, so only where a command gets to it.
        let far = far.iter().filter(|path| is_in_one(path, &readable));
        Ok(Confinement::Sandbox {
            writable,
            unreadable: self.hidden.iter().chain(&unreadable).chain(far).cloned().collect(),
            read_only: [&*self.left_alone, &*read_only].concat(),
            readable,
            without_variables: closed.variables.clone(),
            unix_sockets: self.sockets.clone(),
            network: false,
            only_hosts: None,
        })
    }

    /// Places that are closed, and apart from them those on other computers, by the names they have there.
    fn without_other_computers(&self, places: &[PathBuf]) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let (mut here, mut far) = (Vec::new(), Vec::new());
        // Without such a folder nothing leads there.
        let has_any =
            self.hidden.iter().any(|folder| OTHER_COMPUTERS.iter().any(|one| folder == Path::new(one)));
        for place in places {
            match away(place).filter(|_| has_any) {
                Some(there) => far.push(there),
                None => here.push(place.clone()),
            }
        }
        (here, far)
    }
}

/// The file and the line that keep a session from starting without a sandbox.
fn who_wants_it(config: &Config) -> String {
    let all = config.explain("sandbox.failIfUnavailable");
    let Some(found) = all.into_iter().find(|found| found.value.as_bool() == Some(true)) else {
        return "Repair that, or take the setting out.".into();
    };
    if found.origin.level == Level::Company {
        return format!("Repair that first: your company asks for it, in {}.", found.origin);
    }
    let home = config.paths().home.as_deref();
    let (file, line) = (with_tilde(&found.origin.file, home), found.origin.line);
    format!("Repair that, or take the setting out of {file}, line {line}.")
}

/// Without what follows from it elsewhere.
fn only_why(why: &str) -> String {
    why.replacen(", so each command needs approval", "", 1)
}

/// A command can put a link in the place of a folder it may write to. The sandbox then refuses every
/// command. Without that folder the others go on, and the place it leads to stays shut.
fn leads_elsewhere(folder: &Path) -> bool {
    folder.canonicalize().is_ok_and(|real| real != folder)
}

/// What of ours no command and no tool may read. The second one has keys of other providers, as text, where there
/// is no keychain.
fn ours(config: &Config) -> Vec<PathBuf> {
    vec![config.paths().data.clone(), config.paths().config.join("provider-keys.json")]
}

/// A program in the sandbox would look there without a question. What the person has opened in them stays open: it has
/// the more exact name.
pub fn other_computers() -> Vec<PathBuf> {
    OTHER_COMPUTERS.iter().map(PathBuf::from).filter(|folder| folder.symlink_metadata().is_ok()).collect()
}

/// What of theirs lies there and every command needs: the home folder, and the programs of the `PATH` with what belongs
/// to them.
fn own_on_other_computers(homes: Vec<PathBuf>, path: &OsStr) -> Vec<PathBuf> {
    // `/`, `net`, the computer, and what it shares.
    const A_SHARE: usize = 4;
    let programs = std::env::split_paths(path).map(|folder| {
        let folder = away(&folder).unwrap_or(folder);
        let around = folder.parent().filter(|around| around.components().count() > A_SHARE);
        around.filter(|_| folder.ends_with("bin")).map(Path::to_path_buf).unwrap_or(folder)
    });
    homes.into_iter().chain(programs).filter(|folder| is_on_another_computer(folder)).collect()
}

/// The places that `sandbox.readable` opens, for commands and for the tools that read files. Only the person and
/// the company can open one: a trusted project may still change with the next `git pull`. Inside a place that the
/// settings close a more exact one is open, but only the company opens what it has closed, and nobody our own folder.
///
/// They are as they are written. The rules are made again while a session runs, and must see when a command has put
/// a link there since.
pub fn readable(config: &Config) -> Vec<PathBuf> {
    let place = |text: &String| config.paths().resolve(&config.project().root, text);
    let shut = config.settings().sandbox.unreadable.iter().map(place);
    // The one that says it is no more exact than the one that is said.
    let same: Vec<PathBuf> = shut.flat_map(|path| [real(&path), path]).collect();
    let is_same = |path: &PathBuf| same.contains(path) || same.contains(&real(path));
    let is_company = |level| level == Level::Company;
    let of_company = places_of(config, "readable", is_company, &place);
    let of_person = places_of(config, "readable", |level| is_own(level) && !is_company(level), &place);
    let closed = [places_of(config, "unreadable", is_company, &place), ours(config)].concat();
    let of_person = of_person.into_iter().filter(|path| !is_below(path, &closed));
    of_company
        .into_iter()
        .filter(|path| !is_below(path, &ours(config)))
        .chain(of_person)
        .filter(|path| !is_same(path))
        .collect()
}

/// The places of one setting, from the files whose level fits.
fn places_of(
    config: &Config,
    name: &str,
    fits: impl Fn(Level) -> bool,
    place: &impl Fn(&String) -> PathBuf,
) -> Vec<PathBuf> {
    let path: Vec<&str> = std::iter::once("sandbox").chain(name.split('.')).collect();
    let sandbox = &config.settings().sandbox;
    // What a requirement of the company took out is still in the file.
    let counts = match name {
        "readable" => &sandbox.readable,
        "unreadable" => &sandbox.unreadable,
        _ => &sandbox.network.unix_sockets,
    };
    let found = config.explain_at(&path).into_iter().filter(|found| fits(found.origin.level));
    let texts = found.flat_map(|found| found.value.as_array().cloned().unwrap_or_default());
    let texts = texts.filter_map(|text| text.as_str().map(str::to_owned));
    texts.filter(|text| counts.contains(text)).map(|text| place(&text)).collect()
}

/// Whether a path lies in one of these by its letters, in whatever size. Nobody looks there.
fn is_in_one(path: &Path, places: &[PathBuf]) -> bool {
    let low = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    !places.is_empty() && places.iter().any(|place| low(path).starts_with(low(place)))
}

/// Where a path leads. For one on another computer that is its name there: a file of a project can name it, and nobody
/// looks at it for that.
fn real(path: &Path) -> PathBuf {
    away(path).or_else(|| path.canonicalize().ok()).unwrap_or_else(|| path.to_owned())
}

/// Also when a link leads there.
fn is_below(path: &Path, places: &[PathBuf]) -> bool {
    let known = real(path);
    places.iter().any(|place| path.starts_with(place) || known.starts_with(real(place)))
}

/// Settings that do nothing. Who wants to close something with one must hear that it stays open.
/// One that only opens something can wait.
pub fn without_effect(config: &Config) -> Vec<Note> {
    let network = &config.settings().sandbox.network;
    let mut told = Vec::new();
    let mut tell = |text: String, speaks_up| told.push(Note { text, speaks_up });
    config.idle_settings().into_iter().for_each(|idle| tell(idle.says(), idle.is_relied_on));
    let closes =
        [("deniedDomains", !network.denied_domains.is_empty()), ("local", network.local == Some(false))];
    for (name, _) in closes.into_iter().filter(|(_, is_set)| *is_set) {
        tell(
            format!(
                "sandbox.network.{name} has no effect in this version. A command in the sandbox has no \
                 network at all, and one that you let out of it reaches everything."
            ),
            true,
        );
    }
    let opens = SandboxNetwork {
        allowed_domains: network.allowed_domains.clone(),
        local: network.local.filter(|is_open| *is_open),
        ..SandboxNetwork::default()
    };
    if opens != SandboxNetwork::default() {
        tell("sandbox.network has no effect in this version, except for unixSockets.".to_owned(), false);
    }
    for name in ["readable", "network.unixSockets"] {
        let of_project = places_of(config, name, |level| !is_own(level), &|text| text.into());
        if !of_project.is_empty() {
            let text =
                format!("sandbox.{name} counts only in your own settings, not in a file of the project.");
            tell(text, false);
        }
    }
    told
}

#[cfg(unix)]
fn is_root() -> bool {
    rustix::process::geteuid().is_root()
}

#[cfg(not(unix))]
fn is_root() -> bool {
    false
}

/// What Docker, Podman, Kubernetes and systemd leave for a program to see.
fn is_in_a_container() -> bool {
    std::env::var_os("container").is_some_and(|name| !name.is_empty())
        || std::env::var_os("KUBERNETES_SERVICE_HOST").is_some()
        || ["/.dockerenv", "/run/.containerenv"].iter().any(|mark| Path::new(mark).exists())
}

/// A linked worktree keeps its commits in the repository it belongs to.
#[cfg(unix)]
fn repository_of(project: &Path) -> Option<PathBuf> {
    blinkcode_sandbox::repository_of(project)
}

/// As it is written when it isn't there, so that no file is made in its place.
fn as_folder(path: &Path) -> PathBuf {
    if path.exists() { path.to_owned() } else { path.join("") }
}

#[cfg(not(unix))]
fn repository_of(_: &Path) -> Option<PathBuf> {
    None
}

#[cfg(test)]
pub mod tests {
    use PermissionMode::{AcceptEdits, Auto, Bypass, Default, DontAsk, Plan};

    use super::*;

    /// Commands can be confined, and may leave after a yes.
    pub fn walls() -> Walls {
        Walls {
            folders: vec!["/project".into(), "/added".into()],
            wide: Vec::new(),
            main: None,
            outputs: "/data/outputs/commands".into(),
            hidden: vec!["/data".into()],
            left_alone: Vec::new(),
            readable: Vec::new(),
            sockets: Vec::new(),
            is_on: true,
            may_leave: true,
            excluded_may: true,
            must_hold: None,
            sandbox: Sandbox::Known(None),
            cautious: false,
            trusted: true,
        }
    }

    pub fn without_a_sandbox(walls: Walls) -> Walls {
        Walls { sandbox: Sandbox::Known(Some("There is no sandbox here.")), ..walls }
    }

    pub fn nothing_leaves(walls: Walls) -> Walls {
        Walls { may_leave: false, excluded_may: false, ..walls }
    }

    pub fn switched_off(walls: Walls) -> Walls {
        Walls { is_on: false, ..walls }
    }

    fn closed() -> Closed {
        let (read_only, unreadable) = (vec!["/project/vendor".into()], vec!["/project/.env".into()]);
        Closed {
            read_only,
            unreadable,
            variables: vec!["KEPT".into()],
            made: vec!["/made".into()],
            ..Closed::default()
        }
    }

    #[test]
    fn what_holds_for_a_command() {
        let inside = Hold::Sandbox { also_writable: vec!["/named".into()] };
        let ask = Err(Refused::NeedsYes("There is no sandbox here.".into()));
        let open = Ok(Confinement::None);
        for mode in [Default, AcceptEdits, Auto, DontAsk, Bypass, Plan] {
            let closed = closed();
            let what = |walls: &Walls, hold: &Hold| walls.confinement(mode, hold, &closed);
            let places: &[&str] = if mode == Plan {
                &["/data/outputs/commands"]
            } else {
                &["/data/outputs/commands", "/project", "/added", "/tmp", "/made", "/named"]
            };
            let confined = Ok(Confinement::Sandbox {
                writable: places.iter().map(PathBuf::from).collect(),
                unreadable: vec!["/data".into(), "/project/.env".into()],
                read_only: vec!["/project/vendor".into()],
                readable: vec![],
                without_variables: vec!["KEPT".into()],
                unix_sockets: vec![],
                network: false,
                only_hosts: None,
            });
            let is_never = |answer| matches!(answer, Err(Refused::Never(_)));

            assert_eq!(what(&walls(), &inside), confined, "{mode:?} keeps the walls");
            assert_eq!(what(&walls(), &Hold::Outside), open);
            assert_eq!(what(&nothing_leaves(walls()), &inside), confined);
            assert!(is_never(what(&nothing_leaves(walls()), &Hold::Outside)), "{mode:?}");

            let none = without_a_sandbox(walls());
            assert_eq!(what(&none, &inside), ask, "{mode:?} never goes without walls by itself");
            assert_eq!(what(&none, &Hold::Outside), open);
            assert!(is_never(what(&nothing_leaves(none.clone()), &inside)), "{mode:?}");
            assert!(is_never(what(&nothing_leaves(none), &Hold::Outside)), "{mode:?}");

            assert_eq!(what(&switched_off(walls()), &inside), open);
        }
    }

    /// A helper runs without a question, so it never leaves the walls by itself.
    #[test]
    fn what_holds_for_a_helper() {
        use Helper::{Found, Named};
        for mode in [Default, AcceptEdits, Auto, DontAsk, Bypass] {
            for helper in [Found, Named] {
                let inside = walls().confinement(mode, &Hold::sandbox(), &closed()).ok();
                assert_eq!(walls().helper(mode, helper, &closed()), inside, "{mode:?}");
                let open = (helper == Named || mode == Bypass).then_some(Confinement::None);
                for none in [without_a_sandbox(walls()), switched_off(walls())] {
                    assert_eq!(none.helper(mode, helper, &closed()), open, "{mode:?} {helper:?}");
                    assert_eq!(
                        Walls { cautious: true, ..none }.helper(mode, helper, &closed()),
                        None,
                        "{mode:?}"
                    );
                }
                assert_eq!(nothing_leaves(without_a_sandbox(walls())).helper(mode, helper, &closed()), None);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn what_holds_the_commands_of_a_session() {
        let outside = |walls: &Walls, mode, attended| matches!(walls.held(mode, attended), Held::Outside(_));
        for mode in [Default, AcceptEdits, Auto, DontAsk, Bypass, Plan] {
            assert_eq!(walls().held(mode, false), Held::Sandbox { may_leave: true });
            for none in [without_a_sandbox(walls()), switched_off(walls())] {
                assert!(outside(&none, mode, false) && outside(&none, mode, true), "{mode:?}");
                let careful = Walls { cautious: true, ..none };
                assert!(!outside(&careful, mode, false), "{mode:?}, with nobody there");
                assert_eq!(outside(&careful, mode, true), !matches!(mode, Plan | DontAsk), "{mode:?}");
            }
            let never = nothing_leaves(without_a_sandbox(walls()));
            assert!(matches!(never.held(mode, true), Held::NoneRuns(_)), "{mode:?}");
        }
    }
}
