//! The change journal, in the form the engine asks for.

use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_api::FileJournal;
use blinkcode_engine::{Does, Files, NOT_SHOWN, RewindWish, Touched, Watch, WentBack};
use blinkcode_protocol::{
    Event, EventBody,
    report::{self, FileCount},
};
use blinkcode_store::{
    BaselineState, ChangeJournal, ChangedFile, CommandChanges, CommandWatch, EventKind, FileState,
    OnConflict, Record, RewindScope, SessionWriter, StoreError,
};
use blinkcode_tools::compare;

use crate::presence;

/// How long a command that destroys a lot waits for the project to be saved once. Without it nothing could
/// bring back what it deletes.
const FIRST_LOOK: Duration = Duration::from_secs(10);

/// How long anybody else waits for undo: before a command, after it, and at the end of a turn. What isn't saved
/// by then can't be taken back for that command, and undo says so.
fn patience() -> Duration {
    // A test may not depend on how busy the machine is that runs it. No released program asks.
    let waits = cfg!(debug_assertions) && std::env::var_os("BLINKCODE_TEST_WAITS_FOR_UNDO").is_some();
    if waits { Duration::from_secs(60) } else { Duration::from_millis(150) }
}

/// What a reviewer gets to read, in bytes.
const LONGEST_DIFF: usize = 120_000;
/// The largest file whose lines a person gets to see.
const LONGEST_SHOWN: usize = 1 << 20;
/// What a page shows of one turn, in bytes, and how long somebody waits for it. The other files are counted.
const LONGEST_PAGE: usize = 4 << 20;
const LONGEST_WAIT: Duration = Duration::from_secs(5);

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
    /// The folders whose files are the work.
    pub work: Work,
}

/// The folders of the session. Only what lies below them is looked at, because a project can itself lie in a
/// folder named `target` or `.cache`.
#[derive(Clone)]
pub struct Work(Arc<[PathBuf]>);

impl Work {
    /// The journal writes real paths, and a folder may have been given by a link.
    pub fn new(folders: &[PathBuf]) -> Self {
        let real = folders.iter().filter_map(|folder| folder.canonicalize().ok());
        Self(real.chain(folders.iter().cloned()).collect())
    }

    /// Whether programs fill this file's folder by themselves, so that it isn't the work. Outside of the folders
    /// only what was edited by name is known at all, and that is.
    fn is_by_the_way(&self, path: &Path) -> bool {
        let is = |path: &Path| path.iter().any(|part| BY_THE_WAY.iter().any(|name| part == *name));
        let mut inside = self.0.iter().filter_map(|folder| path.strip_prefix(folder).ok()).peekable();
        if inside.peek().is_some() { inside.all(is) } else { path.is_relative() && is(path) }
    }
}

/// Lines around a change, for a reader who has nothing else.
const AROUND: usize = 12;

impl Files for ProjectFiles {
    fn for_agent(&self, agent_id: Option<&str>) -> Arc<dyn FileJournal> {
        Arc::new(self.journal.for_agent(agent_id))
    }

    fn allow(&self, agent_id: Option<&str>, call_id: &str, places: &[PathBuf]) {
        self.journal.for_agent(agent_id).allow(call_id, places.to_vec());
    }

    fn prepare(&self) {
        // Without it the first command isn't covered, and undo says so.
        let _ = self.journal.prepare_aside();
    }

    fn watch(
        &self,
        agent_id: Option<&str>,
        call_id: &str,
        command: &str,
        does: Does,
    ) -> Option<Box<dyn Watch>> {
        let is_saved = self.journal.baseline() == BaselineState::Ready;
        let wait = if does == Does::Destroys && !is_saved { FIRST_LOOK.max(patience()) } else { patience() };
        let watch = self.journal.for_agent(agent_id).watch_command(call_id, command, wait).ok()?;
        Some(Box::new(Watched { watch, began: Instant::now(), work: self.work.clone() }))
    }

    fn person_begins(&self) {
        self.journal.person_begins();
    }

    fn person_ends(&self, goes_on: bool) {
        self.journal.person_ends(goes_on);
    }

    fn changed_since(&self, event: u64) -> FileCount {
        let skips = |path: &Path, _| self.work.is_by_the_way(path);
        let count = self.journal.backwards(event, patience(), &skips).and_then(|mut all| all.since(event));
        count.unwrap_or_default()
    }

    fn diff_since(&self, event: u64) -> String {
        let mut diff = String::new();
        let mut left_out = Vec::new();
        for file in self.journal.changed_since(event).unwrap_or_default() {
            if self.work.is_by_the_way(&file.path) {
                continue;
            }
            let name = self.name(&file.path);
            let part = self
                .text_of(&file.before, LONGEST_DIFF)
                .zip(self.text_of(&file.after, LONGEST_DIFF))
                .map(|(before, after)| {
                    let names = [format!("a/{name}"), format!("b/{name}")];
                    compare::unified(&before, &after, AROUND, Some((&names[0], &names[1])))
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

    fn state(&self) -> Option<u64> {
        let files = self.ours().ok()?;
        let mut hold: Vec<_> = files.iter().map(|file| format!("{:?} {:?}", file.path, file.after)).collect();
        hold.sort();
        let mut hasher = DefaultHasher::new();
        hold.hash(&mut hasher);
        Some(hasher.finish())
    }

    fn changed_files(&self) -> Vec<String> {
        self.ours().unwrap_or_default().iter().map(|file| self.name(&file.path)).collect()
    }

    fn touched(&self) -> Touched {
        let mut files = self.journal.touched().unwrap_or_default();
        files.retain(|(path, _)| !self.work.is_by_the_way(path));
        let files = files.into_iter().map(|(path, last)| (self.name(&path), last)).collect();
        Touched { since: self.session.created_at(), files }
    }

    fn diff_of(&self, names: &HashSet<String>) -> (String, u64) {
        let mut files = self.journal.changed_since(0).unwrap_or_default();
        files.retain(|file| names.contains(&self.name(&file.path)));
        self.unified(&files)
    }

    fn plan_rewind(&self, to_event: Option<u64>) -> Result<report::RewindPlan, String> {
        let prompts = self.session.reader().and_then(|reader| reader.prompts()).map_err(words)?;
        let to_event = to_event.or(prompts.last().map(|prompt| prompt.seq));
        let to_event = to_event.ok_or("Nothing to undo")?;
        let is_only = prompts.len() < 2;
        // Redo goes to an event that is no prompt.
        let at = prompts.iter().position(|prompt| prompt.seq == to_event);
        let text = at.map(|at| prompts[at].text.clone()).unwrap_or_default();
        let plan = self.journal.plan_rewind(to_event, RewindScope::Both).map_err(words)?;
        let mut plan = self.journal.describe(&plan, text, SHOWN);
        plan.notes.extend(at.and_then(|at| self.journal.commits_stay(prompts[at].at)));
        let new_work = self.new_work(to_event, !plan.conflicts.is_empty())?;
        let prompts = at.map(|at| (prompts.len() - at) as u64);
        Ok(report::RewindPlan { is_only, prompts, new_work, ..plan })
    }

    fn count_rewinds(&self, prompts: &[u64], found: &mut dyn FnMut(u64, FileCount) -> bool) {
        let Some(oldest) = prompts.iter().min() else { return };
        // What `/undo` doesn't list doesn't count here either.
        let skips = |path: &Path, is_ignored: bool| is_ignored || self.work.is_by_the_way(path);
        let Ok(mut all) = self.journal.backwards(*oldest, patience(), &skips) else { return };
        for prompt in prompts {
            let Ok(count) = all.since(*prompt) else { return };
            if !found(*prompt, count) {
                return;
            }
        }
    }

    fn diff_between(&self, from: u64, until: Option<u64>) -> Option<(String, u64)> {
        let is_then = |event: &u64| *event >= from && until.is_none_or(|until| *event < until);
        if !self.journal.changes_after().ok()?.iter().any(is_then) {
            return None;
        }
        let is_folder = |state: &FileState| matches!(state, FileState::Folder { .. });
        let mut files = self.journal.changed_between(from, until).ok()?;
        files.retain(|file| {
            !is_folder(&file.before) && !is_folder(&file.after) && !self.work.is_by_the_way(&file.path)
        });
        Some(self.unified(&files))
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
        if !wish.new_work
            && let Some(new) = self.new_work(wish.to_event, !names.is_empty())?
        {
            return Err(format!(
                "Nothing was changed. {} came after the step back, and a redo would take that away. On the screen \
                 /redo asks first. A program says yes with `\"new_work\": true`.",
                new.in_words()
            ));
        }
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
        let at = reader.position(number).ok_or("The session file is missing the undo record")?;
        let record = reader.records(at..at + 1).map_err(words)?.into_iter().next();
        let event = record.and_then(|record| {
            let body = record.known()?.clone();
            Some(Event { seq: record.seq, at: record.at, agent_id: record.agent_id.clone(), body })
        });
        let event = event.ok_or("The session file is missing the undo record")?;
        Ok(WentBack { event, now: super::saved::replay(&self.session).map_err(words)?.resume })
    }
}

impl ProjectFiles {
    /// What was done after a step back, when this event is one. `None` when going back to before it takes nothing
    /// away, and when it is no step back: whoever undoes a prompt wants what came after it to go.
    fn new_work(&self, step: u64, has_changed_by_hand: bool) -> Result<Option<report::NewWork>, String> {
        let reader = self.session.reader().map_err(words)?;
        let Some(at) = reader.position(step).filter(|at| reader.kind(*at) == Some(EventKind::Rewound)) else {
            return Ok(None);
        };
        let mut new = report::NewWork::default();
        if at + 1 < reader.len() {
            let is_own = |record: &Record| matches!(record.known(), Some(EventBody::OwnStarted { .. }));
            // One by one, and only those that can be one: a day of work may lie behind the step.
            for at in (at + 1..reader.len()).filter(|at| reader.kind(*at) == Some(EventKind::State)) {
                new.commands +=
                    reader.records(at..at + 1).map_err(words)?.iter().filter(|one| is_own(one)).count()
                        as u64;
            }
            let prompts = reader.prompts().map_err(words)?;
            new.prompts = prompts.iter().filter(|prompt| prompt.seq > step).count() as u64;
            let plan = self.journal.plan_known(step + 1).map_err(words)?;
            let plan = self.journal.describe(&plan, String::new(), SHOWN);
            new.file_count = plan.file_count - plan.ignored;
            new.files = plan.files.into_iter().filter(|file| !file.is_ignored).collect();
        }
        let is_new = new.commands + new.prompts + new.file_count > 0;
        Ok((is_new || has_changed_by_hand).then_some(new))
    }

    /// What the session has changed and is still other than it was.
    fn ours(&self) -> Result<Vec<ChangedFile>, StoreError> {
        let mut files = self.journal.changed_since(0)?;
        files.retain(|file| !self.work.is_by_the_way(&file.path) && file.before != file.after);
        Ok(files)
    }

    /// As the person would write it: from the project, or the whole path for a file elsewhere.
    fn name(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).unwrap_or(path).display().to_string()
    }

    /// As much of it as a page has room for, and how many files more there are.
    fn unified(&self, files: &[ChangedFile]) -> (String, u64) {
        let (mut diff, mut more, began) = (String::new(), 0, Instant::now());
        for file in files {
            if diff.len() >= LONGEST_PAGE || began.elapsed() >= LONGEST_WAIT {
                more += 1;
            } else {
                diff.push_str(&self.as_git(file));
            }
        }
        (diff, more)
    }

    /// One file of a diff as Git writes it.
    fn as_git(&self, file: &ChangedFile) -> String {
        let name = self.name(&file.path).replace('\\', "/");
        let [old, new] = [("a/", &file.before), ("b/", &file.after)].map(|(side, state)| match state {
            FileState::Absent => "/dev/null".to_owned(),
            _ => format!("{side}{name}"),
        });
        let head = match (&file.before, &file.after) {
            (FileState::Absent, _) => "new file mode 100644\n",
            (_, FileState::Absent) => "deleted file mode 100644\n",
            _ => "",
        };
        let lines =
            match self.text_of(&file.before, LONGEST_SHOWN).zip(self.text_of(&file.after, LONGEST_SHOWN)) {
                Some((before, after)) => compare::unified(&before, &after, 3, Some((&old, &new))),
                None => format!("Binary files {old} and {new} differ\n"),
            };
        format!("diff --git a/{name} b/{name}\n{head}{lines}")
    }

    /// `None` for what isn't text or is too long to read.
    fn text_of(&self, state: &FileState, most: usize) -> Option<String> {
        match state {
            FileState::Absent => Some(String::new()),
            FileState::File { content, bytes, .. } if *bytes <= most as u64 => {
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
    work: Work,
}

fn count(work: &Work, changes: &CommandChanges) -> usize {
    changes.files.iter().filter(|file| !work.is_by_the_way(&file.path)).count()
}

impl Watch for Watched {
    fn finish(self: Box<Self>) -> Option<usize> {
        if presence::TERMINAL.was_in_front_since(self.began) {
            // Without this, undo asks about more files than it has to.
            let _ = self.watch.nobody_else();
        }
        let changes = self.watch.finish_within(patience()).ok().flatten()?;
        Some(count(&self.work, &changes))
    }

    fn goes_on(&mut self, began_there: bool) -> Option<usize> {
        if presence::TERMINAL.was_in_front_since(self.began) {
            let _ = self.watch.nobody_else();
        }
        let changes = self.watch.goes_on(began_there, patience()).ok().flatten()?;
        Some(count(&self.work, &changes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_lies_below_the_work_can_be_by_the_way() {
        // On Windows a path without a drive isn't a whole one.
        let whole = |path: &str| match path.strip_prefix('/') {
            Some(rest) if cfg!(windows) => PathBuf::from(format!("C:/{rest}")),
            _ => PathBuf::from(path),
        };
        let work = Work::new(&["/home/me/.cache/app", "/home/me/.cache/app/target/made"].map(whole));
        for (path, wanted) in [
            ("/home/me/.cache/app/src/a.rs", false),
            ("src/a.rs", false),
            ("/home/me/.cache/app/target/a.o", true),
            ("target/a.o", true),
            // Somebody added that folder.
            ("/home/me/.cache/app/target/made/a.rs", false),
            ("/home/me/.cache/app/target/made/node_modules/a.js", true),
            // Elsewhere only what was edited by name is known, and somebody wanted that.
            ("/home/me/.cache/other/a.rs", false),
            ("/home/me/notes.md", false),
        ] {
            assert_eq!(work.is_by_the_way(&whole(path)), wanted, "{path}");
        }
    }
}
