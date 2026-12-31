//! What the agent did to the person's files, and the way back.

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

#[cfg(test)]
pub(crate) use db::Db;
pub(crate) use db::Standing;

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
use self::{core::Core, repository::Repository};
use crate::{Result, SessionWriter, StoreError, fsio, session::Lock};

/// What no undo can reach, to be said wherever undo is offered.
pub const BEYOND_UNDO: [&str; 4] = [
    "requests sent over the network",
    "changes in databases and other services",
    "what Git did: commits, also those that were pushed",
    "files outside the project",
];

/// Trims the history of one project, a step at a time. Whoever saves or changes something there
/// meanwhile waits for one step at most, and when somebody is at it already, it is left alone.
pub(crate) fn clean(dir: &Path, limits: &ChangeLimits, standing: &dyn Fn(&str) -> Standing) -> Result<u64> {
    if !db::is_there(dir) {
        return Ok(0);
    }
    let mut db = db::Db::open(dir)?;
    let before = fsio::now_ms().saturating_sub(limits.age.as_millis() as u64);
    let mut freed = 0;
    loop {
        // A look at the project and an edit both save contents before they say whose they are.
        let locks = ["look.lock", "change.lock"].map(|name| Lock::take(&dir.join(name)));
        if locks.iter().any(|lock| matches!(lock, Err(StoreError::InUse { .. }))) {
            return Ok(freed);
        }
        match db.trim(limits.disk, before, standing)? {
            Some(bytes) => {
                freed += bytes;
                // Else somebody who waits would hardly ever be next.
                drop(locks);
                std::thread::sleep(Duration::from_millis(5));
            }
            None => {
                db.drop_stray_clones()?;
                // The copy of Git's folder is only there for changes that can still be undone.
                if db.is_empty()?
                    && let Ok(_alone) = Lock::take(&dir.join("git.lock"))
                {
                    Repository::new(Path::new(""), dir.join("git")).forget(limits.age);
                }
                return Ok(freed);
            }
        }
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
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
        dir: PathBuf,
        session: SessionWriter,
        roots: Vec<PathBuf>,
        limits: ChangeLimits,
    ) -> Result<Self> {
        let core = Core::open(dir, session, roots, limits)?;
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

    /// Other programs of ours can hold places in the project for a moment, and those are nobody's
    /// changes. `is_held` knows them. It is asked about everything new that a look finds.
    pub fn leave_out_held(&self, is_held: Arc<dyn Fn(&Path) -> bool + Send + Sync>) {
        self.core.leave_out_held(is_held);
    }

    /// Save the project as it is, so that the first command doesn't have to wait. Run it in
    /// the background after the first frame. [`baseline`](Self::baseline) says how far it is.
    pub fn prepare(&self) -> Result<()> {
        self.core.end_old_watches()?;
        self.core.look(None, None)?;
        self.core.save_repository();
        Ok(())
    }

    /// Whether everything a command could destroy is saved.
    pub fn baseline(&self) -> BaselineState {
        self.core.state()
    }

    /// Bring what is saved up to date before a command that may write. Keep the watch until
    /// the command has ended, also for one that goes on in the background.
    ///
    /// Waits up to `wait` when the project is being saved for the first time. When that is
    /// not enough, the whole project is in [`CommandWatch::uncovered`], and the person has to
    /// be told before the command runs.
    ///
    /// `command` is its text. It helps to tell its work from what the person does meanwhile.
    pub fn watch_command(&self, call_id: &str, command: &str, wait: Duration) -> Result<CommandWatch> {
        let origin = self.core.origin(call_id, self.agent.as_deref());
        let looked = self.core.look_within(wait)?;
        let (watch, uncovered) = match looked {
            Some(looked) => {
                self.core.save_repository();
                (Some(self.core.start_watch(&origin, command)?), looked.uncovered)
            }
            None => {
                let path = self.core.path("");
                (None, vec![Uncovered { path, reason: UncoveredReason::NotReady, changed: false }])
            }
        };
        let agent = self.agent.clone();
        Ok(CommandWatch { core: Arc::clone(&self.core), call: call_id.to_owned(), agent, watch, uncovered })
    }

    /// Files this session changed since just before an event, compared with then.
    pub fn changed_since(&self, event: u64) -> Result<Vec<ChangedFile>> {
        self.core.changed_since(event)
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

    /// Do it: files first, then the `Rewound` event. After a crash in between, the next
    /// start completes it. What the files hold now is saved first, so this can be undone.
    pub fn rewind(&self, plan: &RewindPlan, on_conflict: OnConflict) -> Result<RewindReport> {
        self.core.rewind(plan, on_conflict)
    }

    /// A plan in the words of the screen: what goes back when conflicts are kept, what happens to each file, how many lines, and
    /// whether Git could have done it. At most `most` files are listed.
    pub fn describe(&self, plan: &RewindPlan, prompt: String, most: usize) -> report::RewindPlan {
        use report::RewindAction::{Remove, Restore, Revert};
        let tracked = git::tracked(&self.core.path(""));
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
            .filter(|file| !plan.conflicts.iter().any(|conflict| conflict.path == file.path))
            .collect::<Vec<_>>();
        let repository = plan.repository.iter().map(|path| report::FileRewind {
            path: shown(path),
            action: Restore,
            lines: None,
            not_in_git: false,
        });
        report::RewindPlan {
            to_event: plan.to_event,
            prompt,
            prompts: None,
            file_count: (files.len() + repository.len()) as u64,
            files: repository
                .chain(files.iter().map(|file| {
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
                        not_in_git: file.after != FileState::Absent
                            && tracked.as_ref().is_none_or(|tracked| !tracked.contains(&file.path)),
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
            uncovered: plan
                .uncovered
                .iter()
                .map(|one| report::Uncovered { path: shown(&one.path), reason: one.reason.to_string() })
                .collect(),
        }
    }

    /// Bytes on disk that are only there for undo in this project.
    pub fn disk_used(&self) -> Result<u64> {
        self.core.disk_used()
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

    /// Compare, save and record. Call it when the command has ended, however it ended.
    pub fn finish(self) -> Result<CommandChanges> {
        let Some(watch) = self.watch else {
            let uncovered =
                self.uncovered.into_iter().map(|one| Uncovered { changed: true, ..one }).collect();
            return Ok(CommandChanges { files: Vec::new(), uncovered });
        };
        let origin = self.core.origin(&self.call, self.agent.as_deref());
        self.core.look(Some(&origin), Some(watch))
    }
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
}

impl std::fmt::Display for UncoveredReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ignored => "large folder that can be made again",
            Self::Excluded => "excluded in your settings",
            Self::VersionControl => "belongs to version control",
            Self::TooLarge => "too large to keep a copy",
            Self::TooManyFiles => "the project has too many files",
            Self::Unreadable => "it can't be read",
            Self::Busy => "it kept changing while it was saved",
            Self::NoSpace => "no space left for undo",
            Self::NotReady => "the project was not saved yet",
            Self::Forgotten => {
                "older changes were forgotten, for their age or because the undo history was full"
            }
            Self::OnlyOnline => "its content is only online",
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
