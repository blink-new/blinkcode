//! The change journal, in the form the engine asks for.

use std::{path::Path, sync::Arc, time::Duration};

use blinkcode_api::FileJournal;
use blinkcode_engine::{Files, Watch};
use blinkcode_protocol::report::{FileCount, RewindAction};
use blinkcode_store::{ChangeJournal, CommandWatch, RewindScope};

/// How long the first command waits for the project to be saved. What isn't by then can't be
/// taken back for that command.
const FIRST_LOOK: Duration = Duration::from_secs(10);

/// Folders programs fill by themselves. What changes there is not the work.
const BY_THE_WAY: [&str; 10] = [
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    "node_modules",
    "target",
    ".next",
    ".gradle",
    ".cache",
    "coverage",
];

pub struct ProjectFiles(pub ChangeJournal);

impl Files for ProjectFiles {
    fn for_agent(&self, agent_id: Option<&str>) -> Arc<dyn FileJournal> {
        Arc::new(self.0.for_agent(agent_id))
    }

    fn watch(&self, agent_id: Option<&str>, call_id: &str) -> Option<Box<dyn Watch>> {
        let watch = self.0.for_agent(agent_id).watch_command(call_id, FIRST_LOOK).ok()?;
        Some(Box::new(Watched(watch)))
    }

    fn changed_since(&self, event: u64) -> FileCount {
        let mut count = FileCount::default();
        // Going back would do the opposite of what was done.
        let Ok(plan) = self.0.plan_rewind(event, RewindScope::Files) else { return count };
        for file in self.0.describe(&plan, String::new(), usize::MAX).files {
            if is_by_the_way(Path::new(&file.path)) {
                continue;
            }
            match file.action {
                RewindAction::Restore => count.deleted += 1,
                RewindAction::Revert => count.changed += 1,
                RewindAction::Remove => count.created += 1,
            }
            let (back, away) = file.lines.unwrap_or_default();
            count.lines_added += away;
            count.lines_removed += back;
        }
        count
    }
}

struct Watched(CommandWatch);

impl Watch for Watched {
    fn finish(self: Box<Self>) -> usize {
        let changes = self.0.finish().unwrap_or_default();
        changes.files.iter().filter(|file| !is_by_the_way(&file.path)).count()
    }
}

fn is_by_the_way(path: &Path) -> bool {
    path.components().any(|part| BY_THE_WAY.iter().any(|name| part.as_os_str() == *name))
}
