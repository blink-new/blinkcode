//! Fits the crates of the program to what the engine asks for.

use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

use blinkcode_api::Confinement;
use blinkcode_config::ModelSettings;
use blinkcode_engine::{ModelCatalog, ModelInfo, PermissionCheck, Permissions, Price, SessionLog, Verdict};
use blinkcode_models::Client;
use blinkcode_protocol::{Access, Event, EventBody, PermissionMode, RuleScope};
use blinkcode_store::SessionWriter;

/// What the provider, the model's profile and the person say about each model.
pub struct Models {
    pub client: Client,
    pub settings: BTreeMap<String, ModelSettings>,
}

impl ModelCatalog for Models {
    fn info(&self, model: &str) -> ModelInfo {
        let known = self.client.model(model);
        let own = self.settings.get(model);
        let wanted = own.and_then(|own| own.max_output_tokens).or(self
            .client
            .profile(model)
            .output_tokens
            .map(u64::from));
        let most = match (wanted, known.max_output) {
            (Some(wanted), Some(most)) => Some(wanted.min(most)),
            (wanted, most) => wanted.or(most),
        };
        ModelInfo {
            context_window: own.and_then(|own| own.context_window).unwrap_or(known.window().0),
            max_output_tokens: most.map(|most| u32::try_from(most).unwrap_or(u32::MAX)),
            price: known.prices.as_ref().map(|prices| Price {
                input: prices.base.input,
                cached_input: prices.base.cache_read.unwrap_or(prices.base.input),
                output: prices.base.output,
            }),
            compact_at: own.and_then(|own| own.compact_at).or(self.client.profile(model).compact_at),
        }
    }
}

/// The session file.
pub struct Log(pub SessionWriter);

impl SessionLog for Log {
    fn append(&self, agent_id: Option<&str>, body: EventBody) -> Event {
        match self.0.append(agent_id, body.clone()) {
            Ok(appended) => appended.event,
            // This session takes nothing more. `unsaved` says so before the next paid call.
            Err(_) => Event { seq: self.0.last_seq(), at: 0, agent_id: agent_id.map(str::to_owned), body },
        }
    }

    fn unsaved(&self) -> Option<String> {
        self.0.unsaved().map(|problem| problem.reason)
    }
}

/// Stands in until the permission engine is part of the program. It knows no rules for
/// commands and paths, so it only lets reads inside the project through; everything else
/// needs a person, or the mode that never asks.
pub struct CarefulPermissions {
    pub roots: Vec<PathBuf>,
}

impl Permissions for CarefulPermissions {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        let allow = |by: &str| Verdict::Allow { by: by.into(), confinement: Confinement::None };
        match request.access {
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
            _ => Verdict::Ask {
                reason: format!("{} is not allowed by any rule.", request.tool),
                suggested_rule: None,
                // Nothing is known about commands here, so each one counts as dangerous.
                destructive: matches!(request.access, Access::Execute { .. }),
                confinement: Confinement::None,
            },
        }
    }

    fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
        Err("rules are not part of this build yet".into())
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
    use serde_json::json;

    fn verdict(mode: PermissionMode, access: Access, root: &Path) -> bool {
        let permissions = CarefulPermissions { roots: vec![root.to_path_buf()] };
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
        assert!(!verdict(Default, run.clone(), &root));
        assert!(verdict(AcceptEdits, write(root.join("new/file")), &root));
        assert!(!verdict(AcceptEdits, write(root.join(".git/hooks/pre-commit")), &root));
        assert!(!verdict(AcceptEdits, run.clone(), &root));
        assert!(verdict(Bypass, run, &root));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(folder.path(), root.join("out")).unwrap();
            assert!(!verdict(Default, read(root.join("out/b")), &root), "a link leads outside");
        }
    }
}
