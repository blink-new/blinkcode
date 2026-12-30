//! What a session may do until the permission engine and the sandbox are part of the program.

use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, Confinement, RunningCommand};
use blinkcode_config::Config;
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
    /// What the company and the settings allow.
    pub config: Arc<Config>,
    pub roots: Vec<PathBuf>,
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

    fn may_use(&self, mode: PermissionMode) -> Result<(), String> {
        self.config.may_use_mode(mode).map_err(|refused| format!("{refused}."))
    }

    fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
        Err("rules are not part of this version yet".into())
    }
}

impl CarefulPermissions {
    /// Follows links in the part of the path that exists, so a link can't lead outside.
    fn is_inside(&self, path: &Path) -> bool {
        if path.components().any(|part| part == Component::ParentDir) {
            return false;
        }
        let existing = path.ancestors().find(|part| part.symlink_metadata().is_ok());
        let Some(real) = existing.and_then(|part| part.canonicalize().ok()) else { return false };
        self.roots.iter().filter_map(|root| root.canonicalize().ok()).any(|root| real.starts_with(root))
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
    use super::*;
    use blinkcode_config::{Options, Paths};
    use serde_json::json;

    fn verdict(mode: PermissionMode, access: Access, root: &Path) -> bool {
        decide(mode, access, root, false)
    }

    fn decide(mode: PermissionMode, access: Access, root: &Path, cautious: bool) -> bool {
        let paths = Paths {
            config: root.join("config"),
            data: root.join("data"),
            home: None,
            company: Vec::new(),
            managed: Vec::new(),
        };
        let config = Arc::new(Config::load(Options::new(paths, root)).unwrap());
        let permissions = CarefulPermissions { config, roots: vec![root.to_path_buf()], cautious };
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
