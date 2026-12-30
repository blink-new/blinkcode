//! Agents in a copy of the project: what they may touch there, and what stays out of reach. The
//! copy itself is made by [`Home`](blinkcode_swarm::Home).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_api::Confinement;
use blinkcode_protocol::{Access, PermissionMode, RuleScope};
use blinkcode_swarm::{CopyFiles, Place as Copy};

use crate::{PermissionCheck, Permissions, Verdict, host::AgentHost, meter::Meter, place::Place};

/// Files that run something or decide what may run. A copy is no yes to changing them.
const PROTECTED: [&str; 6] = [".git", ".blinkcode", ".claude", ".agents", ".vscode", ".mcp.json"];

impl AgentHost {
    /// A place in a copy of the project, for an agent that is started there. It changes what
    /// `copy.claims` covers without a question, and nothing else.
    pub(crate) fn place_in(&self, copy: Copy, purse: Option<Arc<Meter>>) -> Place {
        let shared = &self.shared;
        Place {
            cwd: copy.cwd.clone(),
            files: Arc::new(CopyFiles::new(copy.clone())),
            permissions: Arc::new(InCopy {
                copy,
                ours: shared.hooks.scratch().to_owned(),
                rules: Arc::clone(&shared.parts.permissions),
            }),
            purse,
        }
    }
}

/// The rules in a copy. The engine has asked the session's own rules before, and their no is
/// final, so this can only say yes where they would have asked.
struct InCopy {
    copy: Copy,
    /// Where the whole output of a command goes.
    ours: PathBuf,
    rules: Arc<dyn Permissions>,
}

impl Permissions for InCopy {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        let allow = |by: &str| Verdict::Allow { by: by.into(), confinement: Confinement::None };
        match request.access {
            Access::Write { paths } => {
                if let Some(reason) = paths.iter().find_map(|path| self.copy.refuses(path)) {
                    return Verdict::Deny { reason };
                }
                if paths.iter().any(|path| is_protected(path)) || request.mode == PermissionMode::Plan {
                    return self.rules.check(request);
                }
                allow("its own copy of the project")
            }
            Access::Read { paths } if paths.iter().all(|path| self.is_inside(path)) => {
                allow("reads in its copy")
            }
            _ => match self.rules.check(request) {
                Verdict::Allow { by, confinement } => {
                    Verdict::Allow { by, confinement: self.held(confinement) }
                }
                Verdict::Ask { reason, suggested_rule, destructive, confinement } => {
                    Verdict::Ask { reason, suggested_rule, destructive, confinement: self.held(confinement) }
                }
                deny @ Verdict::Deny { .. } => deny,
            },
        }
    }

    fn rule_fits(&self, rule: &str, request: &PermissionCheck<'_>) -> bool {
        self.rules.rule_fits(rule, request)
    }

    fn remember(&self, rule: &str, scope: RuleScope) -> Result<(), String> {
        self.rules.remember(rule, scope)
    }
}

impl InCopy {
    fn held(&self, confinement: Confinement) -> Confinement {
        held_to_copy(confinement, &self.copy.root, &self.ours)
    }

    fn is_inside(&self, path: &Path) -> bool {
        let real = |path: &Path| std::fs::canonicalize(path).ok();
        let full = if path.is_absolute() { path.to_owned() } else { self.copy.cwd.join(path) };
        matches!((real(&full), real(&self.copy.root)), (Some(path), Some(root)) if path.starts_with(&root))
    }
}

fn is_protected(path: &Path) -> bool {
    path.components().any(|part| PROTECTED.iter().any(|name| part.as_os_str().eq_ignore_ascii_case(name)))
}

/// What a command in a copy may write: the copy, in place of the project, and what every command
/// needs for itself. No folder of the person is among it, not even one they opened for the session.
/// Where it could write nothing of the project, as in plan mode, it can't write in the copy either.
pub(crate) fn held_to_copy(confinement: Confinement, copy: &Path, ours: &Path) -> Confinement {
    match confinement {
        Confinement::None => Confinement::None,
        Confinement::Sandbox { writable, unreadable, network } => {
            // Every path begins with an empty one.
            let has_ours = !ours.as_os_str().is_empty();
            let (kept, theirs): (Vec<_>, Vec<_>) =
                writable.into_iter().partition(|path| has_ours && path.starts_with(ours));
            let copy = (!theirs.is_empty()).then(|| copy.to_owned());
            Confinement::Sandbox { writable: copy.into_iter().chain(kept).collect(), unreadable, network }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(writable: &[&str]) -> Confinement {
        let writable = writable.iter().map(PathBuf::from).collect();
        Confinement::Sandbox { writable, unreadable: vec!["/keys".into()], network: false }
    }

    #[test]
    fn a_command_in_a_copy_writes_in_no_folder_of_the_person() {
        let held = |writable: &[&str], ours: &str| {
            held_to_copy(sandbox(writable), Path::new("/copy"), Path::new(ours))
        };
        let usual = ["/project", "/added", "/tmp", "/repo/.git", "/data/out/commands"];
        assert_eq!(held(&usual, "/data/out"), sandbox(&["/copy", "/data/out/commands"]));
        assert_eq!(held(&usual, ""), sandbox(&["/copy"]), "nothing is ours when nobody says what is");
        assert_eq!(held(&["/data/out/commands"], "/data/out"), sandbox(&["/data/out/commands"]), "plan mode");
        assert_eq!(held_to_copy(Confinement::None, Path::new("/copy"), Path::new("/x")), Confinement::None);
    }
}
