//! The change journal, in the form the engine asks for.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_api::FileJournal;
use blinkcode_config::Sessions;
use blinkcode_engine::{Files, NOT_SHOWN, RewindWish, Watch, WentBack};
use blinkcode_protocol::{
    Event,
    report::{self, EarlierPrompt, FileCount, RewindAction},
};
use blinkcode_store::{
    ChangeJournal, ChangeLimits, CleanRules, CommandWatch, FileState, OnConflict, RewindScope, SessionWriter,
    Store, StoreError,
};
use similar::TextDiff;

use crate::presence;

/// How long the first command waits for the project to be saved. What isn't by then can't be
/// taken back for that command.
const FIRST_LOOK: Duration = Duration::from_secs(10);

/// What a reviewer gets to read, in bytes.
const LONGEST_DIFF: usize = 120_000;

/// What the settings say about undo.
pub fn change_limits(sessions: &Sessions) -> ChangeLimits {
    let usual = ChangeLimits::default();
    let disk = sessions.undo_megabytes.map_or(usual.disk, |megabytes| megabytes.saturating_mul(1 << 20));
    ChangeLimits { disk, ..usual }
}

/// Removes what is past its time, away from everybody who waits. Sessions go only when the person
/// set a time for them.
pub fn clean_in_background(store: &Store, sessions: &Sessions) {
    let keep_days = |days: u64| Duration::from_secs(days.saturating_mul(24 * 60 * 60));
    let rules =
        CleanRules { delete_unused_after: sessions.keep_days.map(keep_days), ..CleanRules::default() };
    let store = store.clone();
    tokio::task::spawn_blocking(move || {
        // It is tried again at the next start.
        let _ = store.clean(&rules);
    });
}

/// How many files a plan lists.
const SHOWN: usize = 200;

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

pub struct ProjectFiles {
    pub journal: ChangeJournal,
    pub session: SessionWriter,
    /// Names of files are shown from here.
    pub root: PathBuf,
}

/// Lines around a change, for a reader who has nothing else.
const AROUND: usize = 12;

impl Files for ProjectFiles {
    fn for_agent(&self, agent_id: Option<&str>) -> Arc<dyn FileJournal> {
        Arc::new(self.journal.for_agent(agent_id))
    }

    fn watch(&self, agent_id: Option<&str>, call_id: &str, command: &str) -> Option<Box<dyn Watch>> {
        let watch = self.journal.for_agent(agent_id).watch_command(call_id, command, FIRST_LOOK).ok()?;
        Some(Box::new(Watched { watch, began: Instant::now() }))
    }

    fn changed_since(&self, event: u64) -> FileCount {
        let mut count = FileCount::default();
        // Going back would do the opposite of what was done.
        let Ok(mut plan) = self.journal.plan_rewind(event, RewindScope::Files) else { return count };
        // It changed, whoever did it.
        plan.conflicts.clear();
        for file in self.journal.describe(&plan, String::new(), usize::MAX).files {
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

    fn diff_since(&self, event: u64) -> String {
        let mut diff = String::new();
        let mut left_out = Vec::new();
        for file in self.journal.changed_since(event).unwrap_or_default() {
            if is_by_the_way(&file.path) {
                continue;
            }
            let name = self.name(&file.path);
            let part = self.text_of(&file.before).zip(self.text_of(&file.after)).map(|(before, after)| {
                let lines = TextDiff::from_lines(&before, &after);
                lines
                    .unified_diff()
                    .context_radius(AROUND)
                    .header(&format!("a/{name}"), &format!("b/{name}"))
                    .to_string()
            });
            match part {
                Some(part) if diff.len() + part.len() <= LONGEST_DIFF => diff.push_str(&part),
                _ => left_out.push(name),
            }
        }
        if !left_out.is_empty() {
            diff.push_str(&format!("{NOT_SHOWN}{}\n", left_out.join(", ")));
        }
        diff
    }

    fn changed_files(&self) -> Vec<String> {
        let files = self.journal.changed_since(0).unwrap_or_default();
        let ours = files.iter().filter(|file| !is_by_the_way(&file.path) && file.before != file.after);
        ours.map(|file| self.name(&file.path)).collect()
    }

    fn prompts(&self) -> Result<Vec<EarlierPrompt>, String> {
        let prompts = self.session.reader().and_then(|reader| reader.prompts()).map_err(words)?;
        let events: Vec<u64> = prompts.iter().map(|prompt| prompt.seq).collect();
        let files = self.journal.files_since_each(&events).map_err(words)?;
        let all = prompts.into_iter().zip(files).rev().zip(1..);
        Ok(all
            .map(|((prompt, files), prompts)| EarlierPrompt {
                seq: prompt.seq,
                at: prompt.at,
                text: prompt.text,
                files: files as u64,
                prompts,
            })
            .collect())
    }

    fn plan_rewind(&self, to_event: Option<u64>) -> Result<report::RewindPlan, String> {
        let prompts = self.session.reader().and_then(|reader| reader.prompts()).map_err(words)?;
        let to_event = to_event.or(prompts.last().map(|prompt| prompt.seq));
        let to_event = to_event.ok_or("There is nothing to take back.")?;
        // Redo goes to an event that is no prompt.
        let at = prompts.iter().position(|prompt| prompt.seq == to_event);
        let text = at.map(|at| prompts[at].text.clone()).unwrap_or_default();
        let plan = self.journal.plan_rewind(to_event, RewindScope::Both).map_err(words)?;
        let plan = self.journal.describe(&plan, text, SHOWN);
        Ok(report::RewindPlan { prompts: at.map(|at| (prompts.len() - at) as u64), ..plan })
    }

    fn rewind(&self, wish: &RewindWish) -> Result<WentBack, String> {
        let scope = match (wish.files, wish.conversation) {
            (true, true) => RewindScope::Both,
            (true, false) => RewindScope::Files,
            (false, true) => RewindScope::Conversation,
            (false, false) => return Err("Choose files, the conversation, or both.".into()),
        };
        let plan = self.journal.plan_rewind(wish.to_event, scope).map_err(words)?;
        let names = self.journal.describe(&plan, String::new(), 0).conflicts;
        let conflicts = plan.conflicts.iter().zip(&names);
        let overwrite: Vec<PathBuf> = conflicts
            .filter(|(_, name)| wish.overwrite.contains(name))
            .map(|(conflict, _)| conflict.path.clone())
            .collect();
        let on_conflict =
            if overwrite.is_empty() { OnConflict::Keep } else { OnConflict::Overwrite(overwrite) };
        let report = self.journal.rewind(&plan, on_conflict).map_err(words)?;
        let number = report.event.ok_or("Nothing was changed.")?;
        let reader = self.session.reader().map_err(words)?;
        let at = reader.position(number).ok_or("The session file does not have the step back.")?;
        let record = reader.records(at..at + 1).map_err(words)?.into_iter().next();
        let event = record.and_then(|record| {
            let body = record.known()?.clone();
            Some(Event { seq: record.seq, at: record.at, agent_id: record.agent_id.clone(), body })
        });
        let event = event.ok_or("The session file does not have the step back.")?;
        Ok(WentBack { event, now: super::saved::replay(&self.session).map_err(words)? })
    }
}

impl ProjectFiles {
    /// As the person would write it: from the project, or the whole path for a file elsewhere.
    fn name(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).unwrap_or(path).display().to_string()
    }

    /// `None` for what isn't text or is too long to read.
    fn text_of(&self, state: &FileState) -> Option<String> {
        match state {
            FileState::Absent => Some(String::new()),
            FileState::File { content, bytes, .. } if *bytes <= LONGEST_DIFF as u64 => {
                String::from_utf8(self.journal.content(content).ok()?).ok()
            }
            _ => None,
        }
    }
}

fn words(error: StoreError) -> String {
    error.to_string()
}

struct Watched {
    watch: CommandWatch,
    began: Instant,
}

impl Watch for Watched {
    fn finish(self: Box<Self>) -> usize {
        if presence::TERMINAL.was_in_front_since(self.began) {
            // Without this, undo asks about more files than it has to.
            let _ = self.watch.nobody_else();
        }
        let changes = self.watch.finish().unwrap_or_default();
        changes.files.iter().filter(|file| !is_by_the_way(&file.path)).count()
    }
}

fn is_by_the_way(path: &Path) -> bool {
    path.components().any(|part| BY_THE_WAY.iter().any(|name| part.as_os_str() == *name))
}
