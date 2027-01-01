//! In a worktree, the main folder of the project stays as it is. It has the same files under the
//! same names, so a model that remembers a path from there changes it without meaning to.
//!
//! This is about the file tools. Commands are kept out by the sandbox.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_engine::{Does, Lending, Loan, PermissionCheck, Permissions, Verdict};
use blinkcode_protocol::{Access, PermissionMode, RuleScope, ScriptSum};

use super::Ground;

struct MainFolder {
    path: PathBuf,
    worktree: PathBuf,
    /// Folders the person added. They may lie in the main folder.
    added: Vec<PathBuf>,
    rules: Arc<dyn Permissions>,
}

/// The rules as they are, unless the session works in a worktree.
pub fn left_alone(ground: &Ground<'_>, rules: Arc<dyn Permissions>) -> Arc<dyn Permissions> {
    let project = ground.config.project();
    if project.main == project.root {
        return rules;
    }
    // The first two are the project and the working folder.
    let added = ground.roots.iter().skip(2).filter_map(|root| root.canonicalize().ok()).collect();
    Arc::new(MainFolder { path: project.main.clone(), worktree: project.root.clone(), added, rules })
}

impl Permissions for MainFolder {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        let Access::Write { paths } = request.access else { return self.rules.check(request) };
        match paths.iter().find_map(|path| self.meant(path)) {
            Some(meant) => Verdict::Deny {
                reason: format!(
                    "This session works in the worktree {}. The file is in the main folder {}, which stays as it is. \
                     Change {} instead.",
                    self.worktree.display(),
                    self.path.display(),
                    meant.display()
                ),
            },
            None => self.rules.check(request),
        }
    }

    fn rule_fits(&self, rule: &str, request: &PermissionCheck<'_>) -> bool {
        self.rules.rule_fits(rule, request)
    }

    fn does(&self, command: &str, cwd: &Path) -> Does {
        self.rules.does(command, cwd)
    }

    fn lend(&self, agent_id: Option<&str>, wish: &Lending<'_>) -> Option<Loan> {
        self.rules.lend(agent_id, wish)
    }

    fn begins(&self, request: &PermissionCheck<'_>) -> Option<Box<dyn FnOnce() + Send>> {
        self.rules.begins(request)
    }

    fn advice(&self, mode: PermissionMode) -> Option<String> {
        self.rules.advice(mode)
    }

    fn remember(&self, rule: &str, scope: RuleScope) -> Result<(), String> {
        self.rules.remember(rule, scope)
    }

    fn may_use(&self, mode: PermissionMode) -> Result<(), String> {
        self.rules.may_use(mode)
    }

    fn has_switched(&self, mode: PermissionMode) {
        self.rules.has_switched(mode);
    }

    fn kept_by_a_rule(&self, said: &str) -> Option<String> {
        self.rules.kept_by_a_rule(said)
    }

    fn refuses_questions(&self) -> Option<String> {
        self.rules.refuses_questions()
    }

    fn scripts(&self, request: &PermissionCheck<'_>) -> Result<Vec<ScriptSum>, String> {
        self.rules.scripts(request)
    }

    fn exported(&self, variables: &[(String, String)]) {
        self.rules.exported(variables);
    }
}

impl MainFolder {
    /// The file of the worktree with the same name, for a file in the main folder.
    fn meant(&self, path: &Path) -> Option<PathBuf> {
        let real = real_part(path)?;
        let inside = real.strip_prefix(&self.path).ok()?;
        // Either can lie in the other. The nearer one counts.
        let is_ours = real.starts_with(&self.worktree) && !self.path.starts_with(&self.worktree);
        if is_ours || self.added.iter().any(|added| real.starts_with(added)) {
            return None;
        }
        // The file itself may not be there yet.
        let rest = path.ancestors().find(|part| part.symlink_metadata().is_ok());
        let rest = rest.and_then(|there| path.strip_prefix(there).ok()).unwrap_or(Path::new(""));
        Some(self.worktree.join(inside).components().chain(rest.components()).collect())
    }
}

/// The part of a path that exists, with its links followed.
fn real_part(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|part| part.symlink_metadata().is_ok())?.canonicalize().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_api::Confinement;
    use blinkcode_engine::Author;
    use blinkcode_protocol::PermissionMode;
    use serde_json::json;

    /// Lets everything through, so that a refusal is ours. It keeps the names of the variables it hears of.
    #[derive(Default)]
    struct Open(std::sync::Mutex<Vec<String>>);

    impl Permissions for Open {
        fn check(&self, _: &PermissionCheck<'_>) -> Verdict {
            Verdict::Allow { by: "test".into(), confinement: Confinement::None }
        }

        fn rule_fits(&self, _: &str, _: &PermissionCheck<'_>) -> bool {
            false
        }

        fn does(&self, _: &str, _: &Path) -> Does {
            Does::OnlyReads
        }

        fn lend(&self, _: Option<&str>, _: &Lending<'_>) -> Option<Loan> {
            Some(Loan::new((), Vec::new()))
        }

        fn exported(&self, variables: &[(String, String)]) {
            self.0.lock().unwrap().extend(variables.iter().map(|(name, _)| name.clone()));
        }

        fn scripts(&self, _: &PermissionCheck<'_>) -> Result<Vec<ScriptSum>, String> {
            Ok(Vec::new())
        }

        fn begins(&self, _: &PermissionCheck<'_>) -> Option<Box<dyn FnOnce() + Send>> {
            None
        }

        fn advice(&self, _: PermissionMode) -> Option<String> {
            None
        }

        fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
            Ok(())
        }

        fn may_use(&self, _: PermissionMode) -> Result<(), String> {
            Ok(())
        }
    }

    /// F-0276, also through a link, with `..`, for a new file, and with a worktree inside.
    #[test]
    fn only_edits_in_the_main_folder_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let top = temp.path().canonicalize().unwrap();
        for folder in ["main/src", "main/docs", "main/trees/a/src", "other"] {
            std::fs::create_dir_all(top.join(folder)).unwrap();
        }
        std::fs::write(top.join("main/src/a.rs"), "").unwrap();
        let open = Arc::<Open>::default();
        let rules = MainFolder {
            path: top.join("main"),
            worktree: top.join("main/trees/a"),
            added: vec![top.join("main/docs")],
            rules: open.clone(),
        };
        let refused = |access: Access| {
            let input = json!({});
            let mode = PermissionMode::Bypass;
            match rules.check(&PermissionCheck {
                secrets: &[],
                agent_id: None,
                tool: "T",
                input: &input,
                access: &access,
                mode,
                cwd: &top,
            }) {
                Verdict::Deny { reason } => Some(reason.replace(std::path::MAIN_SEPARATOR, "/")),
                _ => None,
            }
        };
        let write = |path: &str| refused(Access::Write { paths: vec![top.join(path)] });
        for path in ["main/src/a.rs", "main/new/b.rs", "other/../main/src/a.rs", "main/trees/b/x"] {
            assert!(write(path).is_some(), "{path}");
        }
        assert!(write("main/new/b.rs").unwrap().contains("main/trees/a/new/b.rs instead"));
        assert!(write("main/src/a.rs").unwrap().contains("main/trees/a/src/a.rs instead"));
        for path in ["main/trees/a/src/a.rs", "main/trees/a/new", "main/docs/x.md", "other/x"] {
            assert_eq!(write(path), None, "{path}");
        }
        assert_eq!(refused(Access::Read { paths: vec![top.join("main/src/a.rs")] }), None);

        // Everything else is asked of the rules. None of them answers as the trait does by itself.
        let (input, access) = (json!({}), Access::Read { paths: vec![] });
        let call = PermissionCheck {
            secrets: &[],
            agent_id: None,
            tool: "T",
            input: &input,
            access: &access,
            mode: PermissionMode::Default,
            cwd: &top,
        };
        let wish = Lending { skill: "s", from: Author::Person, allow: &[], deny: &[], approved: None };
        assert_eq!(rules.does("ls", &top), Does::OnlyReads);
        assert!(
            rules.lend(None, &wish).is_some() && !rules.rule_fits("T", &call) && rules.scripts(&call).is_ok()
        );

        // A `PATH` of a hook decides which program a command finds, also one that leaves the sandbox.
        rules.exported(&[("PATH".into(), "bin".into())]);
        assert_eq!(*open.0.lock().unwrap(), ["PATH"]);

        let around = MainFolder {
            path: top.join("main"),
            worktree: top.clone(),
            added: vec![],
            rules: Arc::<Open>::default(),
        };
        assert!(around.meant(&top.join("main/src/a.rs")).is_some(), "a worktree around the main folder");
        assert_eq!(around.meant(&top.join("other/x")), None);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(top.join("main/src"), top.join("main/trees/a/link")).unwrap();
            assert!(write("main/trees/a/link/a.rs").unwrap().contains("main/trees/a/src/a.rs instead"));
        }
    }
}
