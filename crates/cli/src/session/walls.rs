//! What a command may touch. This is the only place that decides it: whoever says yes to a
//! command asks here what holds for it. Whether to ask the person is decided elsewhere.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_api::Confinement;
use blinkcode_config::{Config, ProjectFiles, SandboxNetwork};
use blinkcode_permissions::Hold;
use blinkcode_protocol::PermissionMode;
use blinkcode_tools::{Formatters, Helper, lsp::Servers};

use super::trial::{SecondLook, Trial};

/// Why a command can't run as it was to. Neither ever turns into a command without walls by
/// itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Nothing can be confined on this computer. It may run outside, after a yes.
    NeedsYes(String),
    /// In no mode, whatever the reason.
    Never(String),
}

/// Places that are closed besides, as the settings and the rules are at this moment.
#[derive(Debug, Clone, Default)]
pub struct Closed {
    /// Nothing changes them.
    pub read_only: Vec<PathBuf>,
    /// Nothing reads them, because the settings or a rule say so.
    pub unreadable: Vec<PathBuf>,
}

/// What holds the commands of a session, for scripts and for the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    Sandbox,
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
    /// Where the whole output of a command goes, for the next one to read.
    outputs: PathBuf,
    /// Besides what the sandbox itself hides.
    hidden: Vec<PathBuf>,
    /// What belongs to the main folder, while the session works in a worktree. It can be read.
    left_alone: Vec<PathBuf>,
    is_on: bool,
    may_leave: bool,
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

impl Walls {
    /// `cautious` means that something that protects the person could not be read.
    pub fn new(config: &Config, trial: &Trial, cwd: &Path, outputs: &Path, cautious: bool) -> Self {
        let settings = &config.settings().sandbox;
        let place = |text: &String| config.paths().resolve(cwd, text);
        let project = &config.project().root;
        let mut folders = vec![project.clone(), cwd.to_owned()];
        folders.extend(config.settings().permissions.additional_directories.iter().map(place));
        let repository = repository_of(project);
        folders.extend(repository.clone());
        folders.extend(settings.writable.iter().map(place));
        let folders: Vec<PathBuf> =
            folders.into_iter().map(|folder| folder.canonicalize().unwrap_or(folder)).collect();
        // The second one has keys of other providers, as text, where there is no keychain.
        let hidden = vec![config.paths().data.clone(), config.paths().config.join("provider-keys.json")];
        // The main folder of a worktree stays as it is, unless the person added it.
        let main = &config.project().main;
        let mut left_alone = Vec::new();
        if main != project && !folders.contains(main) {
            // In the repository, which has to be open for commits, these three belong to the main
            // folder alone. Without them nothing there can be committed, staged or switched. The
            // worktree has its own.
            let own = |git: &PathBuf| ["HEAD", "index", "logs/HEAD"].map(|name| git.join(name));
            left_alone.extend(repository.iter().flat_map(own).filter(|place| place.exists()));
            // A worktree can be made around it.
            left_alone.extend(main.starts_with(project).then(|| main.clone()));
        }
        let may_leave = settings.allow_unconfined != Some(false) && !settings.required;
        Self {
            folders,
            // A folder of their own: commands may write there, and to nothing else that is ours.
            outputs: outputs.join("commands"),
            hidden,
            left_alone,
            is_on: cautious || !may_leave || settings.enabled != Some(false),
            may_leave,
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

    /// Why this computer can't confine a command, if it can't. Waits for the trial of this start.
    pub fn why_unconfined(&self) -> Option<&'static str> {
        self.sandbox.why_unconfined()
    }

    /// Why the mode without questions isn't for this person here: as root a mistake reaches the
    /// whole system, so something has to hold it, our sandbox or a container.
    pub fn needs_questions(&self) -> Option<&'static str> {
        let is_held = || self.is_on && self.why_unconfined().is_none() || is_in_a_container();
        (is_root() && !is_held()).then_some(
            "As root, commands without questions only run in a sandbox or a container, and here is \
             neither. Use another user, or another permission mode.",
        )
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

    /// They run code of the project, so only in one the person trusts.
    pub fn language_servers(&self) -> Option<Arc<Servers>> {
        self.trusted.then(|| Arc::new(Servers::new()))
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
            Ok(Confinement::Sandbox { .. }) => return Held::Sandbox,
            Ok(Confinement::None) => "The sandbox is switched off in the settings.".into(),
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
            Hold::Outside if self.may_leave => return Ok(Confinement::None),
            Hold::Outside => {
                return Err(Refused::Never(
                    "The settings let no command run outside the sandbox (`sandbox.allowUnconfined`).".into(),
                ));
            }
            Hold::Sandbox { .. } if !self.is_on => return Ok(Confinement::None),
            Hold::Sandbox { also_writable } => also_writable,
        };
        if let Some(why) = self.sandbox.why_unconfined() {
            return Err(if self.may_leave {
                Refused::NeedsYes(why.to_owned())
            } else {
                Refused::Never(format!("{why} The settings let none run without the sandbox."))
            });
        }
        let mut writable = vec![self.outputs.clone()];
        // A plan changes nothing. The sandbox gives each session a temporary folder of its own.
        if mode != PermissionMode::Plan {
            writable.extend(self.folders.iter().filter(|folder| !leads_elsewhere(folder)).cloned());
            writable.push("/tmp".into());
            writable.extend_from_slice(also_writable);
        }
        let unreadable = [&*self.hidden, &*closed.unreadable].concat();
        Ok(Confinement::Sandbox {
            writable,
            unreadable,
            read_only: [&*self.left_alone, &*closed.read_only].concat(),
            readable: vec![],
            unix_sockets: vec![],
            network: false,
            only_hosts: None,
        })
    }
}

/// A command can put a link in the place of a folder it may write to. The sandbox then refuses every
/// command. Without that folder the others go on, and the place it leads to stays shut.
fn leads_elsewhere(folder: &Path) -> bool {
    folder.canonicalize().is_ok_and(|real| real != folder)
}

/// Settings that only open something, and can't yet. The person must not count on them.
pub fn without_effect(config: &Config) -> Vec<&'static str> {
    let sandbox = &config.settings().sandbox;
    [
        ("sandbox.readable", !sandbox.readable.is_empty()),
        ("sandbox.network", sandbox.network != SandboxNetwork::default()),
    ]
    .into_iter()
    .filter_map(|(name, is_set)| is_set.then_some(name))
    .collect()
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
            outputs: "/data/outputs/commands".into(),
            hidden: vec!["/data".into()],
            left_alone: Vec::new(),
            is_on: true,
            may_leave: true,
            sandbox: Sandbox::Known(None),
            cautious: false,
            trusted: true,
        }
    }

    pub fn without_a_sandbox(walls: Walls) -> Walls {
        Walls { sandbox: Sandbox::Known(Some("There is no sandbox here.")), ..walls }
    }

    pub fn nothing_leaves(walls: Walls) -> Walls {
        Walls { may_leave: false, ..walls }
    }

    pub fn switched_off(walls: Walls) -> Walls {
        Walls { is_on: false, ..walls }
    }

    fn closed() -> Closed {
        Closed { read_only: vec!["/project/vendor".into()], unreadable: vec!["/project/.env".into()] }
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
                &["/data/outputs/commands", "/project", "/added", "/tmp", "/named"]
            };
            let confined = Ok(Confinement::Sandbox {
                writable: places.iter().map(PathBuf::from).collect(),
                unreadable: vec!["/data".into(), "/project/.env".into()],
                read_only: vec!["/project/vendor".into()],
                readable: vec![],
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
            assert_eq!(walls().held(mode, false), Held::Sandbox);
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
