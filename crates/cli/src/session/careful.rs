//! What a session may do until the permission engine and the sandbox are part of the program.

use std::path::{Component, Path, PathBuf};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, Confinement, RunningCommand};
use blinkcode_config::holds_login;
use blinkcode_engine::{PermissionCheck, Permissions, Verdict};
use blinkcode_protocol::{Access, PermissionMode, RuleScope};

/// Runs nothing, whoever asks.
pub struct NoCommands;

#[async_trait::async_trait]
impl CommandRunner for NoCommands {
    async fn start(&self, _: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        Err(CommandError::Sandbox("this version can't run commands yet".into()))
    }

    fn can_confine(&self) -> bool {
        false
    }
}

/// What holds until the permission engine and the sandbox are part of the program. It knows no
/// rules, so it lets only reads inside the project through and asks about the rest. **No
/// command runs, in no mode**: without the sandbox there would be nothing around it.
pub struct CarefulPermissions {
    /// Resolved once, by [`as_they_are`]. A command can put a link in the place of a folder later, so
    /// what lies there is never asked for again.
    pub roots: Vec<PathBuf>,
    /// Folders of skills and plugins that are on. Only to read, and no key or login in them.
    pub readable: Vec<PathBuf>,
    /// Something that protects the person can't be honoured, so everything is asked about.
    pub cautious: bool,
}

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
            Access::Execute { .. } => Verdict::Deny {
                reason:
                    "This version can't run commands yet, in no permission mode, because its sandbox is not \
                         ready. Do what you can with the file tools, and say which command is left to run."
                        .into(),
            },
            Access::Write { .. } if request.mode == PermissionMode::Plan => Verdict::Deny {
                reason: "Plan mode changes no file. Show your plan with ExitPlanMode first.".into(),
            },
            _ if self.cautious => ask("Your rules can't be applied, so every call is asked about.".into()),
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
    fn is_inside(&self, path: &Path) -> bool {
        real(path).is_some_and(|real| is_in(&self.roots, &real))
    }

    fn is_of_a_skill(&self, path: &Path) -> bool {
        // A search through a folder could show a file with keys in it, so only single files.
        let is_plain = |real: &Path| !holds_login(real) && !real.is_dir();
        real(path).is_some_and(|real| is_in(&self.readable, &real) && is_plain(&real))
    }
}

/// The real folders at this moment.
pub fn as_they_are(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    folders.into_iter().map(|folder| folder.canonicalize().unwrap_or(folder)).collect()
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
    use super::*;
    use serde_json::json;

    fn verdict(mode: PermissionMode, access: Access, root: &Path) -> bool {
        decide(mode, access, root, false)
    }

    fn decide(mode: PermissionMode, access: Access, root: &Path, cautious: bool) -> bool {
        let permissions =
            CarefulPermissions { roots: as_they_are(vec![root.into()]), readable: Vec::new(), cautious };
        let input = json!({});
        let check = PermissionCheck { tool: "T", input: &input, access: &access, mode, cwd: root };
        matches!(permissions.check(&check), Verdict::Allow { .. })
    }

    #[test]
    fn only_reads_inside_the_project_go_through() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("a"), "").unwrap();
        let read = |path: PathBuf| Access::Read { paths: vec![path] };
        let write = |path: PathBuf| Access::Write { paths: vec![path] };
        let run = Access::Execute { command: "ls".into(), cwd: root.clone(), unconfined_reason: None };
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
            assert!(!verdict(mode, run.clone(), &root), "no command runs without a sandbox");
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
}
