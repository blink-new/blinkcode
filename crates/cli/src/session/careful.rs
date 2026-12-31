//! What a session may do until the permission engine is part of the program.

use std::path::{Component, Path, PathBuf};

use blinkcode_api::Confinement;
use blinkcode_config::holds_login;
use blinkcode_engine::{PermissionCheck, Permissions, Verdict};
use blinkcode_protocol::{Access, PermissionMode, RuleScope};

use super::walls::{Hold, Refused, Walls};

/// What holds until the permission engine is part of the program. It knows no rules, so it lets
/// only reads inside the project and commands in the sandbox through, and asks about the rest.
pub struct CarefulPermissions {
    /// Resolved once, by [`as_they_are`]. A command can put a link in the place of a folder later, so
    /// what lies there is never asked for again.
    pub roots: Vec<PathBuf>,
    /// Folders of skills and plugins that are on. Only to read, and no key or login in them.
    pub readable: Vec<PathBuf>,
    /// Something that protects the person can't be honoured, so everything is asked about.
    pub cautious: bool,
    pub walls: Walls,
    /// Commands in the sandbox need no question, unless the person wants one.
    pub commands_run_unasked: bool,
}

const NO_RULES: &str = "Your rules can't be applied, so every call is asked about.";

impl Permissions for CarefulPermissions {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        let allow = |by: &str| Verdict::Allow { by: by.into(), confinement: Confinement::None };
        let ask = |reason: String| Verdict::Ask {
            reason,
            suggested_rule: None,
            destructive: false,
            confinement: Confinement::None,
        };
        match request.access {
            Access::Execute { unconfined_reason, .. } => {
                self.command(request.mode, unconfined_reason.as_deref())
            }
            Access::Write { .. } if request.mode == PermissionMode::Plan => Verdict::Deny {
                reason: "Plan mode changes no file. The person has to see your plan first.".into(),
            },
            _ if self.cautious => ask(NO_RULES.into()),
            _ if request.mode == PermissionMode::Bypass => allow("mode bypass"),
            Access::None => allow("touches nothing"),
            Access::Read { paths } if paths.iter().all(|path| self.is_inside(path)) => {
                allow("reads in the project")
            }
            Access::Read { paths }
                if paths.iter().all(|path| self.is_inside(path) || self.is_of_a_skill(path)) =>
            {
                allow("reads what a skill brings")
            }
            Access::Write { paths }
                if request.mode == PermissionMode::AcceptEdits
                    && paths.iter().all(|path| self.is_inside(path) && !is_protected(path)) =>
            {
                allow("mode acceptEdits")
            }
            Access::Write { .. } => ask("Changing files needs your yes in this mode.".into()),
            Access::Read { .. } => ask("This is outside your project.".into()),
            Access::Network { .. } => ask("Going online needs your yes in this mode.".into()),
            Access::Mcp { server, .. } => ask(format!("What {server} offers needs your yes in this mode.")),
        }
    }

    fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
        Err("rules are not part of this version yet".into())
    }
}

impl CarefulPermissions {
    fn command(&self, mode: PermissionMode, leaves_because: Option<&str>) -> Verdict {
        if cfg!(windows) {
            return Verdict::Deny {
                reason: "This version can't run commands on Windows yet. Do what you can with the file \
                         tools, and say which command is left to run."
                    .into(),
            };
        }
        let hold = if leaves_because.is_some() { Hold::Outside } else { Hold::sandbox() };
        let mut why = leaves_because.map(|_| "It wants to run outside the sandbox.".to_owned());
        let mut held = self.walls.confinement(mode, &hold, &[]);
        let mut there_is_none = String::new();
        if let Err(Refused::NeedsYes(reason)) = held {
            there_is_none = format!("{reason} ");
            why = Some(reason);
            held = self.walls.confinement(mode, &Hold::Outside, &[]);
        }
        let confinement = match held {
            Ok(confinement) => confinement,
            Err(Refused::NeedsYes(reason) | Refused::Never(reason)) => return Verdict::Deny { reason },
        };
        let is_confined = confinement != Confinement::None;
        if let Some(reason) = never_outside(mode).filter(|_| !is_confined) {
            return Verdict::Deny { reason: there_is_none + reason };
        }
        let reason = if self.cautious {
            NO_RULES.into()
        } else if mode == PermissionMode::Bypass {
            return Verdict::Allow { by: "mode bypass".into(), confinement };
        } else if is_confined && self.commands_run_unasked {
            return Verdict::Allow { by: "runs in the sandbox".into(), confinement };
        } else if is_confined {
            "Your settings ask about commands in the sandbox too.".into()
        } else {
            why.unwrap_or_else(|| "The sandbox is switched off in your settings.".into())
        };
        Verdict::Ask { reason, suggested_rule: None, destructive: false, confinement }
    }

    fn is_inside(&self, path: &Path) -> bool {
        real(path).is_some_and(|real| is_in(&self.roots, &real))
    }

    fn is_of_a_skill(&self, path: &Path) -> bool {
        // A search through a folder could show a file with keys in it, so only single files.
        let is_plain = |real: &Path| !holds_login(real) && !real.is_dir();
        real(path).is_some_and(|real| is_in(&self.readable, &real) && is_plain(&real))
    }
}

/// The real folders at this moment. One that will be made later is taken from where it will be.
pub fn as_they_are(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    let resolved = |folder: PathBuf| {
        let mut above = folder.ancestors();
        let known = above.find_map(|part| Some((part.canonicalize().ok()?, part)));
        let rest = known.and_then(|(real, part)| Some(real.join(folder.strip_prefix(part).ok()?)));
        rest.unwrap_or(folder)
    };
    folders.into_iter().map(resolved).collect()
}

fn is_in(folders: &[PathBuf], real: &Path) -> bool {
    folders.iter().any(|folder| real.starts_with(folder))
}

/// Follows links in the part of the path that exists, so a link can't lead outside.
fn real(path: &Path) -> Option<PathBuf> {
    if path.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    path.ancestors().find(|part| part.symlink_metadata().is_ok())?.canonicalize().ok()
}

/// Modes in which nothing leaves the sandbox, and nobody is asked whether it may.
fn never_outside(mode: PermissionMode) -> Option<&'static str> {
    match mode {
        PermissionMode::Plan => Some(
            "In plan mode no command runs outside the sandbox. Don't try it again: make it a step of your \
             plan, and find out what you need with commands that work inside or with the file tools.",
        ),
        PermissionMode::DontAsk => Some(
            "In this mode nobody is asked, so no command runs outside the sandbox. Don't try it again: go on \
             without it, and say at the end which command is left to run.",
        ),
        _ => None,
    }
}

/// Files that run something or decide what may run.
fn is_protected(path: &Path) -> bool {
    path.components().any(|part| {
        [".git", ".blinkcode", ".claude", ".agents", ".vscode", ".mcp.json"]
            .iter()
            .any(|name| part.as_os_str().eq_ignore_ascii_case(name))
    })
}

#[cfg(test)]
mod tests {
    use super::{
        super::walls::tests::{nothing_leaves, switched_off, walls, without_a_sandbox},
        *,
    };
    use serde_json::json;

    fn careful(root: &Path, walls: Walls, cautious: bool) -> CarefulPermissions {
        CarefulPermissions {
            roots: as_they_are(vec![root.into()]),
            readable: Vec::new(),
            cautious,
            walls,
            commands_run_unasked: true,
        }
    }

    fn verdict(mode: PermissionMode, access: Access, root: &Path) -> bool {
        decide(mode, access, root, false)
    }

    fn decide(mode: PermissionMode, access: Access, root: &Path, cautious: bool) -> bool {
        let permissions = careful(root, walls(), cautious);
        let input = json!({});
        let check =
            PermissionCheck { tool: "T", input: &input, access: &access, mode, cwd: root, agent_id: None };
        matches!(permissions.check(&check), Verdict::Allow { .. })
    }

    /// On macOS the temporary folder is a link, and outputs are saved in a folder made on first use.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_comes_later_counts_and_a_link_in_its_place_does_not() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path().canonicalize().unwrap();
        std::fs::create_dir(top.join("real")).unwrap();
        std::os::unix::fs::symlink(top.join("real"), top.join("link")).unwrap();
        let later = top.join("link/later");
        let roots = as_they_are(vec![later.clone()]);
        assert_eq!(roots, [top.join("real/later")]);
        let is_free = |path: &Path| real(path).is_some_and(|real| is_in(&roots, &real));
        std::fs::create_dir(&later).unwrap();
        std::fs::write(later.join("a"), "").unwrap();
        assert!(is_free(&later.join("a")));
        std::fs::rename(&later, top.join("real/moved")).unwrap();
        std::os::unix::fs::symlink(top.join("real/moved"), &later).unwrap();
        assert!(!is_free(&later.join("a")));
    }

    #[test]
    fn only_reads_inside_the_project_go_through() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("a"), "").unwrap();
        let read = |path: PathBuf| Access::Read { paths: vec![path] };
        let write = |path: PathBuf| Access::Write { paths: vec![path] };
        use PermissionMode::{AcceptEdits, Bypass, Default};
        assert!(verdict(Default, read(root.join("a")), &root));
        assert!(!verdict(Default, read(folder.path().join("b")), &root));
        assert!(!verdict(Default, read(root.join("../b")), &root));
        assert!(!verdict(Default, write(root.join("a")), &root));
        assert!(verdict(AcceptEdits, write(root.join("new/file")), &root));
        assert!(!verdict(AcceptEdits, write(root.join(".git/hooks/pre-commit")), &root));
        assert!(verdict(Bypass, write(root.join("a")), &root));
        assert!(!verdict(PermissionMode::Plan, write(root.join("a")), &root));
        assert!(verdict(PermissionMode::Plan, read(root.join("a")), &root));
        for mode in [Default, AcceptEdits, Bypass] {
            assert!(
                !decide(mode, read(root.join("a")), &root, true),
                "with broken rules even a read is asked about"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(folder.path(), root.join("out")).unwrap();
            assert!(!verdict(Default, read(root.join("out/b")), &root), "a link leads outside");
        }
    }

    /// F-0466, F-0467: what is asked about, and what holds after the yes.
    #[cfg(unix)]
    #[test]
    fn commands_run_in_the_sandbox_or_after_a_yes() {
        use PermissionMode::{AcceptEdits, Auto, Bypass, Default, DontAsk, Plan};
        #[derive(Debug, PartialEq)]
        enum Said {
            Runs,
            Asks,
            Never,
        }
        use Said::{Asks, Never, Runs};
        let say = |walls: &Walls, mode, leaves: bool, cautious| {
            let input = json!({});
            let unconfined_reason = leaves.then(|| "it needs the network".to_owned());
            let access = Access::Execute { command: "ls".into(), cwd: "/".into(), unconfined_reason };
            let check = PermissionCheck {
                tool: "Bash",
                input: &input,
                access: &access,
                mode,
                cwd: Path::new("/"),
                agent_id: None,
            };
            match careful(Path::new("/"), walls.clone(), cautious).check(&check) {
                Verdict::Allow { confinement, .. } => (Runs, confinement != Confinement::None),
                Verdict::Ask { confinement, .. } => (Asks, confinement != Confinement::None),
                Verdict::Deny { .. } => (Never, true),
            }
        };
        for mode in [Default, AcceptEdits, Auto, DontAsk, Plan, Bypass] {
            let asks = || match mode {
                Bypass => Runs,
                Plan | DontAsk => Never,
                _ => Asks,
            };
            // A refusal has no walls to speak of.
            let outside = || (asks(), asks() == Never);
            assert_eq!(say(&walls(), mode, false, false), (Runs, true), "{mode:?}");
            assert_eq!(say(&walls(), mode, true, false), outside(), "{mode:?}");
            assert_eq!(say(&without_a_sandbox(walls()), mode, false, false), outside(), "{mode:?}");
            assert_eq!(say(&switched_off(walls()), mode, false, false), outside(), "{mode:?}");
            let kept = nothing_leaves(walls());
            assert_eq!(say(&kept, mode, false, false), (Runs, true), "{mode:?}");
            assert_eq!(say(&kept, mode, true, false), (Never, true), "{mode:?}");
            assert_eq!(say(&without_a_sandbox(kept), mode, false, false), (Never, true), "{mode:?}");
            // With rules nobody can apply, also in the mode that asks nothing.
            assert_eq!(say(&walls(), mode, false, true), (Asks, true), "{mode:?}");
            let asked = if asks() == Never { (Never, true) } else { (Asks, false) };
            assert_eq!(say(&walls(), mode, true, true), asked, "{mode:?}");
        }
        let mut wants_questions = careful(Path::new("/"), walls(), false);
        wants_questions.commands_run_unasked = false;
        assert!(matches!(wants_questions.command(Default, None), Verdict::Ask { .. }));
    }
}
