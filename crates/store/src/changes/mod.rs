//! What the agent did to the person's files, and the way back.

mod backwards;
pub(crate) mod belongs;
mod core;
mod db;
mod git;
mod hand;
mod path_text;
mod place;
mod project_copy;
mod repository;
mod text;
mod walk;

pub use backwards::{Backwards, Skips};
#[cfg(test)]
pub(crate) use db::Db;
pub use git::{HeadMove, ObjectId, branch, head_moves};

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use blinkcode_api::{FileChange, FileJournal, ToolError};
use blinkcode_protocol::report;
use serde::{Deserialize, Serialize};

pub(crate) use self::place::{open_file, put_new_file, read_some};
pub use self::project_copy::{Fingerprint, ProjectCopy, copy_project, open_folders};
pub use self::text::{Encoding, LineEnd, TextFormat};
use self::{core::Core, db::Origin};
use crate::{Result, SessionWriter};

/// What no undo can reach, to be said wherever undo is offered.
pub const BEYOND_UNDO: [&str; 4] = [
    "requests sent over the network",
    "changes in databases and other services",
    "what Git did: commits, also those that were pushed",
    "files outside the project",
];

/// Every change to a file goes through here: reads are remembered, old contents are saved,
/// and what shell commands changed is found out.
///
/// Every agent has its own handle ([`for_agent`](Self::for_agent)), because what one agent
/// read, another has not seen.
///
/// **Before** a command runs, everything it could destroy is saved already: a deleted file
/// can't be read any more. The first time this takes as long as reading the project
/// ([`prepare`](Self::prepare) does it in the background); after that only files that
/// changed are read. Disks that can share space between files (APFS, Btrfs, XFS) are asked
/// to, for all but small files.
///
/// **What undo covers after a command:** everything in the project, ignored files such as
/// `.env` included, except
/// * version control's own folders, such as `.git`;
/// * folders that can be made again and are large: named by an ignore file, marked as a
///   cache, or called like a dependency folder (`node_modules`), and above
///   [`ChangeLimits::folder_files`] or [`ChangeLimits::folder_bytes`];
/// * files larger than [`ChangeLimits::command_file`], on a disk that can't share space;
/// * what the person excludes.
///
/// The program's own folders are no part of the project, wherever they lie: see [`ChangeLimits::own`].
///
/// [`CommandWatch::uncovered`] names them before the command runs, and
/// [`CommandChanges::uncovered`] says which of them it changed. Edits by the agent's own
/// tools are always covered. See also [`BEYOND_UNDO`].
#[derive(Clone)]
pub struct ChangeJournal {
    core: Arc<Core>,
    agent: Option<String>,
    /// The version of each file this agent knows, by the hash of its content.
    seen: Arc<Mutex<HashMap<PathBuf, String>>>,
}

#[derive(Debug, Clone)]
pub struct ChangeLimits {
    /// Bytes kept for one project. The oldest changes go first.
    pub disk: u64,
    /// Changes older than this are forgotten.
    pub age: Duration,
    /// A file larger than this is not covered when a command changes it, unless the disk can
    /// share its space.
    pub command_file: u64,
    /// In a project with more files than this, undo covers commands only in part.
    pub command_files: usize,
    /// A folder that can be made again is left out when it holds more files than this,
    pub folder_files: usize,
    /// or more bytes than this.
    pub folder_bytes: u64,
    /// Always cover these folders. Patterns as in `.gitignore`.
    pub include: Vec<String>,
    /// Never cover these files and folders. Patterns as in `.gitignore`.
    pub exclude: Vec<String>,
    /// Whether something counts as not there: what the sandbox puts into the project while a command
    /// runs, and nobody made. Asked only about empty folders and very small files.
    pub stands_in: fn(&Path) -> bool,
    /// Folders of the program itself. What commands change there is its own work: never saved, counted or
    /// told, also where they lie in the project. The store adds its own.
    pub own: Vec<PathBuf>,
    /// It has to outlive a power cut. Without that nobody waits for the disk, which can take many seconds
    /// while others write to it. For a project that goes away with its undo.
    pub lasts: bool,
}

impl Default for ChangeLimits {
    fn default() -> Self {
        Self {
            disk: 2 << 30,
            age: Duration::from_secs(30 * 24 * 60 * 60),
            command_file: 10 << 20,
            command_files: 200_000,
            folder_files: 2000,
            folder_bytes: 50 << 20,
            include: Vec::new(),
            exclude: Vec::new(),
            stands_in: |_| false,
            own: Vec::new(),
            lasts: true,
        }
    }
}

impl FileJournal for ChangeJournal {
    fn read(&self, real: &Path, file: &File) -> Result<Vec<u8>, ToolError> {
        self.core.read(&self.seen, real, file)
    }

    fn apply(&self, call_id: &str, changes: Vec<FileChange>) -> Result<(), ToolError> {
        self.core.apply(&self.seen, self.agent.as_deref(), call_id, changes)
    }
}

impl ChangeJournal {
    pub(crate) fn open(
        history: belongs::History,
        session: SessionWriter,
        roots: Vec<PathBuf>,
        limits: ChangeLimits,
    ) -> Result<Self> {
        let core = Core::open(history, session, roots, limits)?;
        Ok(Self { core, agent: None, seen: Arc::default() })
    }

    /// The same journal for another agent, which has read nothing yet.
    pub fn for_agent(&self, agent_id: Option<&str>) -> Self {
        Self { core: Arc::clone(&self.core), agent: agent_id.map(str::to_owned), seen: Arc::default() }
    }

    /// Replace the folders this session may write in, after `/add-dir`. The project stays
    /// the first.
    pub fn set_roots(&self, roots: Vec<PathBuf>) -> Result<()> {
        self.core.set_roots(roots)
    }

    /// Somebody allowed this one call of this agent to write these files outside the folders. Pass real
    /// paths: a symlink that leads elsewhere when the write happens is refused. It holds until it is taken
    /// back with an empty list, because one call can write a file twice, as when a formatter follows.
    pub fn allow(&self, call_id: &str, paths: Vec<PathBuf>) {
        self.core.allow(self.agent.as_deref(), call_id, paths);
    }

    /// The person runs a command of their own. Whatever changes until it has ended may be its work, also when
    /// a command of the agent runs beside it, and undo asks before it takes that back.
    pub fn person_begins(&self) {
        self.core.person_begins();
    }

    /// It has ended, or `goes_on` in the background.
    pub fn person_ends(&self, goes_on: bool) {
        self.core.person_ends(goes_on);
    }

    /// Save the project as it is, so that the first command doesn't have to wait.
    /// [`baseline`](Self::baseline) says how far it is.
    pub fn prepare(&self) -> Result<()> {
        self.core.get_ready()
    }

    /// The same beside the caller. Nothing in a session that works in a home folder.
    pub fn prepare_aside(&self) -> Result<()> {
        if self.core.nowhere_to_look().is_some() {
            return Ok(());
        }
        self.core.aside(Duration::ZERO, Core::get_ready).map(drop)
    }

    /// Whether everything a command could destroy is saved.
    pub fn baseline(&self) -> BaselineState {
        self.core.state()
    }

    /// Bring what is saved up to date before a command that may write. Keep the watch until
    /// the command has ended, also for one that goes on in the background.
    ///
    /// Nobody waits longer than `wait`. When that is not enough, the look goes on beside the command, and
    /// the project is in [`CommandWatch::uncovered`]: what the command changes meanwhile may not come back.
    ///
    /// `command` is its text. It helps to tell its work from what the person does meanwhile.
    pub fn watch_command(&self, call_id: &str, command: &str, wait: Duration) -> Result<CommandWatch> {
        let origin = self.core.origin(call_id, self.agent.as_deref());
        let watch = |watch, uncovered, is_whole| {
            let (core, agent) = (Arc::clone(&self.core), self.agent.clone());
            Ok(CommandWatch { core, call: call_id.to_owned(), agent, watch, uncovered, is_whole })
        };
        if let Some(uncovered) = self.core.nowhere_to_look() {
            return watch(None, uncovered, false);
        }
        let not_covered = |reason| vec![Uncovered { path: self.core.path(""), reason, changed: false }];
        match self.core.look_within(wait)? {
            Some(looked) => {
                watch(Some(self.core.start_watch(&origin, command, false)?), looked.uncovered, true)
            }
            // What changes from now on is found, and most of what was there before is saved.
            None if self.core.state() == BaselineState::Ready => {
                let uncovered = not_covered(UncoveredReason::TooManyFiles);
                watch(Some(self.core.start_watch(&origin, command, true)?), uncovered, false)
            }
            None => watch(None, not_covered(UncoveredReason::NotReady), false),
        }
    }

    /// After which events of this session something changed, oldest first, one for each change.
    pub fn changes_after(&self) -> Result<Vec<u64>> {
        self.core.changes_after()
    }

    /// The files this session has changed itself, and when last, in milliseconds since 1970. Also those that are as
    /// it found them again, and none that is ignored and that only commands have written.
    pub fn touched(&self) -> Result<Vec<(PathBuf, u64)>> {
        let mut ignored = None;
        let mut files = self.core.touched()?;
        files.retain(|(path, touch)| {
            touch.was_edited || !ignored.get_or_insert_with(|| Ignored::new(self.core.path(""))).has(path)
        });
        Ok(files.into_iter().map(|(path, touch)| (path, touch.last)).collect())
    }

    /// Files this session changed since just before an event, compared with then.
    pub fn changed_since(&self, event: u64) -> Result<Vec<ChangedFile>> {
        self.core.changed_between(event, None)
    }

    /// The same for what it changed before `until`: how that left the files.
    pub fn changed_between(&self, event: u64, until: Option<u64>) -> Result<Vec<ChangedFile>> {
        self.core.changed_between(event, until)
    }

    /// A saved content, for a diff.
    pub fn content(&self, id: &ContentId) -> Result<Vec<u8>> {
        self.core.contents()?.bytes(id)
    }

    /// What going back to just before an event would do. Changes nothing.
    ///
    /// Going back to a prompt is undo. Going back to a `Rewound` event is redo.
    pub fn plan_rewind(&self, to_event: u64, scope: RewindScope) -> Result<RewindPlan> {
        self.core.plan(to_event, scope)
    }

    /// The same for the files, without a new look at the project: for whoever has just made another plan.
    pub fn plan_known(&self, to_event: u64) -> Result<RewindPlan> {
        self.core.plan_known(to_event, RewindScope::Files)
    }

    /// Counts what this session changed, from its last change back to `oldest`. A look that is nearly done is
    /// waited for, but not longer than `wait`.
    pub fn backwards<'a>(
        &'a self,
        oldest: u64,
        wait: Duration,
        skips: &'a Skips<'a>,
    ) -> Result<Backwards<'a>> {
        self.core.is_at_rest(wait);
        Backwards::new(&self.core, self.core.rows_since(oldest)?, skips)
    }

    /// Do it: files first, then the `Rewound` event. After a crash in between, the next
    /// start completes it. What the files hold now is saved first, so this can be undone.
    pub fn rewind(&self, plan: &RewindPlan, on_conflict: OnConflict) -> Result<RewindReport> {
        self.core.rewind(plan, on_conflict)
    }

    /// A plan in the words of the screen: what goes back when conflicts are kept, what happens to each file, how many lines, and
    /// whether Git could have done it. At most `most` files are listed.
    pub fn describe(&self, plan: &RewindPlan, prompt: String, most: usize) -> report::RewindPlan {
        use report::RewindAction::{Remove, Restore, Revert};
        let root = self.core.path("");
        let mut ignored = Ignored::new(root.clone());
        let contents = self.core.contents().ok();
        let text = |state: &FileState| match (state, &contents) {
            (FileState::Absent, _) => Some(Vec::new()),
            // Counting the lines of a huge file is not worth a pause.
            (FileState::File { content, bytes, .. }, Some(contents)) if *bytes < 4 << 20 => {
                contents.bytes(content).ok()
            }
            _ => None,
        };
        let shown = |path: &Path| self.core.name(path);
        let is_folder = |state: &FileState| matches!(state, FileState::Folder { .. });
        let single = plan.files.iter().filter(|file| !is_folder(&file.before) && !is_folder(&file.after));
        let holds: HashSet<&Path> = single.flat_map(|file| file.path.ancestors().skip(1)).collect();
        let files = plan
            .files
            .iter()
            // A folder comes back with its files, and goes with them. One without any, or whose
            // rights changed, stands for itself.
            .filter(|file| is_folder(&file.before) == is_folder(&file.after) || !holds.contains(&*file.path))
            .filter(|file| !plan.conflicts.iter().any(|conflict| conflict.path == file.path));
        let mut files: Vec<(bool, &ChangedFile)> =
            files.map(|file| (ignored.has(&file.path), file)).collect();
        // What a person knows comes first, also when the list is cut.
        files.sort_by_key(|(is_ignored, _)| *is_ignored);
        let repository = plan.repository.iter().map(|path| report::FileRewind {
            path: shown(path),
            action: Restore,
            lines: None,
            not_in_git: false,
            is_ignored: false,
        });
        let mut notes = Vec::new();
        let mut uncovered = plan.uncovered.clone();
        uncovered.retain(|one| match one.note(&root) {
            Some(note) => {
                if !notes.contains(&note) {
                    notes.push(note);
                }
                false
            }
            None => true,
        });
        report::RewindPlan {
            to_event: plan.to_event,
            prompt,
            prompts: None,
            file_count: (files.len() + repository.len()) as u64,
            ignored: files.iter().filter(|(is_ignored, _)| *is_ignored).count() as u64,
            files: repository
                .chain(files.iter().map(|&(is_ignored, file)| {
                    report::FileRewind {
                        path: shown(&file.path),
                        action: match (&file.before, &file.after) {
                            (FileState::Absent, _) => Restore,
                            (_, FileState::Absent) => Remove,
                            _ => Revert,
                        },
                        lines: text(&file.before)
                            .zip(text(&file.after))
                            .and_then(|(old, new)| git::lines(&old, &new)),
                        not_in_git: file.after != FileState::Absent && !ignored.is_tracked(&file.path),
                        is_ignored,
                    }
                }))
                .take(most)
                .collect(),
            conflicts: plan.conflicts.iter().map(|conflict| shown(&conflict.path)).collect(),
            maybe_yours: plan
                .conflicts
                .iter()
                .filter(|conflict| conflict.during_command)
                .map(|conflict| shown(&conflict.path))
                .collect(),
            uncovered: uncovered
                .iter()
                .map(|one| report::Uncovered { path: shown(&one.path), reason: one.reason.to_string() })
                .collect(),
            notes,
            is_only: false,
            new_work: None,
        }
    }

    /// What to say about the commits made since a time, in milliseconds since 1970: undo leaves them.
    pub fn commits_stay(&self, since: u64) -> Option<String> {
        match &git::commits_since(&self.core.path(""), since)[..] {
            [] => None,
            [one] => Some(format!("The commit made since then stays in Git: {one}")),
            commits => Some(format!("{} commits made since then stay in Git", commits.len())),
        }
    }

    /// Bytes on disk that are only there for undo in this project.
    pub fn disk_used(&self) -> Result<u64> {
        self.core.disk_used()
    }

    pub(crate) fn clean(&self, session_exists: &dyn Fn(&str) -> bool) -> Result<u64> {
        self.core.clean(session_exists)
    }
}

/// Which files nobody works on: an ignore file names them, or programs make them again.
struct Ignored {
    root: PathBuf,
    ignores: walk::Ignores,
    tracked: Option<HashSet<PathBuf>>,
}

impl Ignored {
    fn new(root: PathBuf) -> Self {
        Self { ignores: walk::Ignores::new(&root), tracked: git::tracked(&root), root }
    }

    fn is_tracked(&self, path: &Path) -> bool {
        self.tracked.as_ref().is_some_and(|tracked| tracked.contains(path))
    }

    /// Git goes on with a file it knows, whatever an ignore file says later.
    fn has(&mut self, path: &Path) -> bool {
        (self.ignores.name(path) || walk::can_be_made_again(&self.root, path)) && !self.is_tracked(path)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaselineState {
    NotStarted,
    /// So many files are saved.
    Building {
        files: usize,
    },
    Ready,
}

/// The project as it was before a command. When it is dropped without
/// [`finish`](Self::finish), what changed is found at the next look and still belongs to
/// this command.
#[must_use = "what the command changed is found when it is finished"]
pub struct CommandWatch {
    core: Arc<Core>,
    call: String,
    agent: Option<String>,
    /// `None` when the project was not saved in time.
    watch: Option<i64>,
    uncovered: Vec<Uncovered>,
    /// The project was looked at completely before the command.
    is_whole: bool,
}

impl CommandWatch {
    /// What undo won't cover for this command, known before it runs.
    pub fn uncovered(&self) -> &[Uncovered] {
        &self.uncovered
    }

    /// The person was at this terminal from the start of the command to its end. So no change is
    /// theirs, and undo doesn't have to ask.
    pub fn nobody_else(&self) -> Result<()> {
        self.watch.map_or(Ok(()), |watch| self.core.nobody_else(watch))
    }

    /// The command goes on in the background, or `began_there`. What it has changed until now is its work.
    /// Whatever changes from now on may be somebody else's as well, so undo asks before it takes that back.
    /// Like [`finish_within`](Self::finish_within), and the watch stays.
    pub fn goes_on(&mut self, began_there: bool, wait: Duration) -> Result<Option<CommandChanges>> {
        let Some(watch) = self.watch else { return Ok(None) };
        let origin = self.core.origin(&self.call, self.agent.as_deref());
        // First the new one, so that nothing falls between the two.
        self.watch = Some(self.core.watch_behind(watch, began_there)?);
        self.core.end_watch(watch)?;
        self.core.aside(wait, move |core| core.look(Some(&origin), Some(watch)))
    }

    fn ends(&self) -> Result<()> {
        self.watch.map_or(Ok(()), |watch| self.core.end_watch(watch))
    }

    /// Compare, save and record. Call it when the command has ended, however it ended.
    pub fn finish(self) -> Result<CommandChanges> {
        self.ends()?;
        let origin = self.core.origin(&self.call, self.agent.as_deref());
        compare(&self.core, &origin, self.watch, self.uncovered, self.is_whole)
    }

    /// The same for whoever waits no longer than this. `None`: it goes on beside them, or nobody can say
    /// what changed.
    pub fn finish_within(self, wait: Duration) -> Result<Option<CommandChanges>> {
        self.ends()?;
        let origin = self.core.origin(&self.call, self.agent.as_deref());
        let Self { core, watch, uncovered, is_whole, .. } = self;
        let wait = if watch.is_some() { wait } else { Duration::ZERO };
        let looked = core.aside(wait, move |core| compare(core, &origin, watch, uncovered, is_whole))?;
        Ok(looked.filter(|_| watch.is_some()))
    }
}

fn compare(
    core: &Core,
    origin: &Origin,
    watch: Option<i64>,
    uncovered: Vec<Uncovered>,
    is_whole: bool,
) -> Result<CommandChanges> {
    if !is_whole {
        core.note_uncovered(origin, &uncovered)?;
    }
    if watch.is_some() {
        return core.look(Some(origin), watch);
    }
    let uncovered = uncovered.into_iter().map(|one| Uncovered { changed: true, ..one }).collect();
    Ok(CommandChanges { files: Vec::new(), uncovered })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandChanges {
    pub files: Vec<ChangedFile>,
    /// What is not covered. Those with `changed` can't be taken back.
    pub uncovered: Vec<Uncovered>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uncovered {
    pub path: PathBuf,
    pub reason: UncoveredReason,
    /// It did change, as far as can be told, and that change can't be undone.
    pub changed: bool,
}

impl Uncovered {
    /// A sentence for a person when this is about a whole folder. Nobody knows of a file that is lost.
    fn note(&self, project: &Path) -> Option<String> {
        use UncoveredReason::*;
        let is_all = self.path == project;
        let place = self.path.display();
        Some(match self.reason {
            TooWide => {
                let homes = ["HOME", "USERPROFILE"].into_iter().filter_map(std::env::var_os);
                let is_home =
                    homes.filter_map(|home| crate::project::real(home.as_ref()).ok()).any(|h| h == self.path);
                match (is_home, is_all) {
                    (true, true) => "Changes made by commands can't be undone here, because this is your \
                                     home folder. Edits can."
                        .into(),
                    (true, false) => format!(
                        "Changes made by commands in {place} can't be undone, because it is your home folder. \
                         Edits can."
                    ),
                    _ => format!(
                        "Changes made by commands in {place} can't be undone, because it holds home folders. \
                         Edits can."
                    ),
                }
            }
            Elsewhere => {
                format!("This session also changed files in {place}. Use /undo there to undo those.")
            }
            Replaced => format!(
                "This session also changed files in an earlier folder at {place}. This is another one, so they \
                 are left alone."
            ),
            Forgotten if is_all => "Older changes were cleaned up and can't be undone.".into(),
            NotReady if is_all => {
                "A command ran before the project was saved, so its changes can't be undone.".into()
            }
            TooManyFiles if is_all => {
                "This project has too many files, so not all changes made by commands can be undone.".into()
            }
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum UncoveredReason {
    Ignored,
    Excluded,
    VersionControl,
    TooLarge,
    TooManyFiles,
    Unreadable,
    Busy,
    NoSpace,
    NotReady,
    Forgotten,
    OnlyOnline,
    TooWide,
    /// The session went on in another folder, and the change is in this one.
    Elsewhere,
    /// The same, and another folder has the place of that one now.
    Replaced,
}

impl std::fmt::Display for UncoveredReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ignored => "large folder that can be recreated",
            Self::Excluded => "excluded in your settings",
            Self::VersionControl => "belongs to version control",
            Self::TooLarge => "too large to keep a copy",
            Self::TooManyFiles => "the project has too many files",
            Self::Unreadable => "it can't be read",
            Self::Busy => "kept changing during the save",
            Self::NoSpace => "no space left for undo",
            Self::NotReady => "the project hasn't been saved yet",
            Self::Forgotten => "older changes were cleaned up",
            Self::OnlyOnline => "available online only",
            Self::TooWide => "Blink Code never scans the entire home folder",
            Self::Elsewhere => "changed there, use /undo in that folder",
            Self::Replaced => "changed in an earlier folder at this path",
        })
    }
}

/// Names a content.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ContentId(pub(crate) String);

/// What was, or is, at a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileState {
    Absent,
    File {
        content: ContentId,
        bytes: u64,
        mode: u32,
    },
    Link {
        #[serde(with = "path_text")]
        target: PathBuf,
    },
    Folder {
        mode: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub before: FileState,
    pub after: FileState,
    pub source: ChangeSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSource {
    Edit,
    Command,
    Rewind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RewindScope {
    #[default]
    Both,
    Files,
    Conversation,
}

/// What a rewind would do, to show before it happens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RewindPlan {
    pub to_event: u64,
    pub scope: RewindScope,
    /// Each file as it is now (`before`) and as it will be (`after`).
    pub files: Vec<ChangedFile>,
    /// Files among them that somebody else changed since the agent did.
    pub conflicts: Vec<Conflict>,
    /// Changes in this stretch that can't be taken back.
    pub uncovered: Vec<Uncovered>,
    /// Git's own folder, when a command destroyed it. It comes back as it was before.
    pub repository: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub path: PathBuf,
    /// What the agent left there.
    pub expected: FileState,
    /// What somebody else made of it.
    pub found: FileState,
    /// It changed while a command ran, and nothing says that the command did it.
    pub during_command: bool,
}

/// What to do with files somebody else changed since. There is no default on purpose: the
/// person chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnConflict {
    /// Change nothing at all when there is a conflict.
    Stop,
    /// Leave those files as they are and restore the rest.
    Keep,
    /// Restore these too. Their present content is saved first.
    Overwrite(Vec<PathBuf>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RewindReport {
    pub restored: Vec<PathBuf>,
    /// Left alone because somebody else had changed them.
    pub kept: Vec<PathBuf>,
    /// The `Rewound` event. Rewind to it to take this back.
    pub event: Option<u64>,
}
