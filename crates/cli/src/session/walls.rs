//! What a command may touch. This is the only place that decides it: whoever says yes to a
//! command asks here what holds for it. Whether to ask the person is decided elsewhere.

use std::path::{Path, PathBuf};

use blinkcode_api::{CommandRunner, Confinement};
use blinkcode_config::Config;
use blinkcode_protocol::PermissionMode;
use blinkcode_sandbox::SandboxRunner;

/// Where a command is to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hold {
    /// In the sandbox. The person said yes to these places too.
    Sandbox { also_writable: Vec<PathBuf> },
    /// Outside, after a yes of the person or in a mode that asks nothing.
    Outside,
}

impl Hold {
    pub fn sandbox() -> Self {
        Self::Sandbox { also_writable: Vec::new() }
    }
}

/// Why a command can't run as it was to. Neither ever turns into a command without walls by
/// itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Nothing can be confined on this computer. It may run outside, after a yes.
    NeedsYes(String),
    /// In no mode, whatever the reason.
    Never(String),
}

/// What holds for the commands of one session.
#[derive(Debug, Clone)]
pub struct Walls {
    /// The project, where the session works, added folders, and what the settings open.
    folders: Vec<PathBuf>,
    /// Where the whole output of a command goes, for the next one to read.
    outputs: PathBuf,
    /// Besides what the sandbox itself hides.
    hidden: Vec<PathBuf>,
    is_on: bool,
    may_leave: bool,
    unconfined_because: Option<String>,
}

impl Walls {
    /// `cautious` means that something that protects the person could not be read.
    pub fn new(
        config: &Config,
        runner: &SandboxRunner,
        cwd: &Path,
        added: &[PathBuf],
        outputs: PathBuf,
        cautious: bool,
    ) -> Self {
        let settings = &config.settings().sandbox;
        let all = |given: &[String]| given.iter().map(|text| config.paths().resolve(cwd, text)).collect();
        let project = &config.project().root;
        let mut folders = vec![project.clone(), cwd.to_owned()];
        folders.extend_from_slice(added);
        folders.extend(repository_of(project));
        folders.extend::<Vec<_>>(all(&settings.writable));
        let mut hidden: Vec<PathBuf> = all(&settings.unreadable);
        hidden.push(config.paths().data.clone());
        let may_leave = settings.allow_unconfined != Some(false) && !settings.required;
        Self {
            folders,
            outputs,
            hidden,
            is_on: cautious || !may_leave || settings.enabled != Some(false),
            may_leave,
            unconfined_because: runner.why_unconfined().map(Into::into),
        }
    }

    /// Whether commands are confined here, as long as nobody lets one out.
    pub fn stand(&self) -> bool {
        self.is_on && self.unconfined_because.is_none()
    }

    /// `refused_files` are those a rule keeps from being read.
    pub fn confinement(
        &self,
        mode: PermissionMode,
        hold: &Hold,
        refused_files: &[PathBuf],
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
        if let Some(why) = &self.unconfined_because {
            return Err(if self.may_leave {
                Refused::NeedsYes(why.clone())
            } else {
                Refused::Never(format!("{why} The settings let none run without the sandbox."))
            });
        }
        let mut writable = vec![self.outputs.clone()];
        // A plan changes nothing. The sandbox gives each session a temporary folder of its own.
        if mode != PermissionMode::Plan {
            writable.extend_from_slice(&self.folders);
            writable.push("/tmp".into());
            writable.extend_from_slice(also_writable);
        }
        let unreadable = [&*self.hidden, refused_files].concat();
        Ok(Confinement::Sandbox { writable, unreadable, network: false })
    }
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
            is_on: true,
            may_leave: true,
            unconfined_because: None,
        }
    }

    pub fn without_a_sandbox(walls: Walls) -> Walls {
        Walls { unconfined_because: Some("There is no sandbox here.".into()), ..walls }
    }

    pub fn nothing_leaves(walls: Walls) -> Walls {
        Walls { may_leave: false, ..walls }
    }

    pub fn switched_off(walls: Walls) -> Walls {
        Walls { is_on: false, ..walls }
    }

    #[test]
    fn what_holds_for_a_command() {
        let inside = Hold::Sandbox { also_writable: vec!["/named".into()] };
        let ask = Err(Refused::NeedsYes("There is no sandbox here.".into()));
        let open = Ok(Confinement::None);
        for mode in [Default, AcceptEdits, Auto, DontAsk, Bypass, Plan] {
            let what = |walls: &Walls, hold: &Hold| walls.confinement(mode, hold, &["/project/.env".into()]);
            let places: &[&str] = if mode == Plan {
                &["/data/outputs/commands"]
            } else {
                &["/data/outputs/commands", "/project", "/added", "/tmp", "/named"]
            };
            let confined = Ok(Confinement::Sandbox {
                writable: places.iter().map(PathBuf::from).collect(),
                unreadable: vec!["/data".into(), "/project/.env".into()],
                network: false,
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
}
