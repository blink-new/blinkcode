//! Where a swarm lives on the disk: a Git repository of its own beside the project, a copy of the
//! project for each worker, and one copy that holds the result.
//!
//! The person's repository is only read. It gets no branch, no worktree, no setting and no hook
//! run from here, so whatever happens to a swarm, it can't happen to them. A project without Git
//! works the same way.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use blinkcode_config::git;
use blinkcode_protocol::report::FileCount;

use crate::{Claim, copying};

/// Folders that are never part of anybody's work, also in a project that forgot to ignore them.
const NEVER_WORK: [&str; 5] = ["__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", "node_modules"];
/// Ignored folders that programs fill again by themselves. Not worth a word when they are missing.
const MADE_AGAIN: [&str; 8] = ["target", ".next", ".turbo", ".gradle", ".cache", "coverage", "dist", "build"];
/// Ignored folders without which nothing runs. They are copied along; where the disk can share
/// the space, that costs almost nothing.
const DEPENDENCIES: [&str; 6] = ["node_modules", ".venv", "venv", "vendor", "Pods", "bower_components"];
/// A list in the project of ignored files that copies need, in the form of `.gitignore`.
const INCLUDE: &str = ".worktreeinclude";
/// The branch that holds what has landed.
const RESULT: &str = "refs/heads/result";
/// The name of the copy that holds the result.
const RESULT_COPY: &str = "result";
/// Git reads a file as it is on the disk, byte for byte, and runs no program over it.
const AS_IT_IS: &str = "* -text !eol !filter !ident !working-tree-encoding !merge !diff\n";
/// So much of a file with a conflict is shown.
const LONGEST_CONFLICT: usize = 6_000;

/// So many files of a copy are shown to its worker at the start, so large each and all together.
const SHOWN: usize = 12;
const SHOWN_FILE: u64 = 48 << 10;
const SHOWN_BYTES: u64 = 96 << 10;
/// A pattern that covers more files than this is a border and no reading list.
const SHOWN_OF_A_PATTERN: usize = 6;

/// The folder of one swarm.
pub struct Home {
    folder: PathBuf,
    repo: PathBuf,
    /// The root of the project, and where in it the person works.
    project: PathBuf,
    /// The same root, written as the session writes its folder: a rule about a file names it so.
    named: PathBuf,
    inside: PathBuf,
    /// Git can't make two worktrees at the same moment.
    making: Mutex<()>,
}

/// A home that was just made.
pub struct Made {
    pub home: Home,
    /// The project as it is, uncommitted changes included.
    pub base: String,
    /// What the copies don't have, and why.
    pub left_out: Vec<String>,
}

/// One file that differs between two states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// From the root of the project, with `/`.
    pub path: String,
    pub old: Option<Entry>,
    pub new: Option<Entry>,
}

/// A file as Git keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub mode: Mode,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    File,
    Program,
    Link,
    /// A Git repository inside the copy. Its files can't be seen from here.
    Repository,
}

/// What a worker did in its copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    /// Absent when it changed nothing.
    pub commit: Option<String>,
    pub changes: Vec<Change>,
}

/// Work that could not be joined with what landed before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub files: Vec<String>,
    /// The files with both sides in them.
    pub text: String,
    /// The result with this work on it and both sides in the files, for [`Home::renew`].
    pub merged: String,
}

/// A file of the result for the person's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivered {
    pub name: String,
    pub path: PathBuf,
    /// `None` deletes it.
    pub content: Option<Vec<u8>>,
    pub is_program: bool,
}

/// What putting the result into the person's folder would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delivery {
    pub files: Vec<Delivered>,
    /// Files that somebody changed in the project since the start.
    pub conflicts: Vec<String>,
    /// Links, which can't be delivered.
    pub links: Vec<String>,
    /// Files that stand there already as the result has them, such as after a program that was killed when
    /// it had written them.
    pub there: Vec<String>,
}

type Outcome<T> = Result<T, String>;

/// Says that a folder is one of ours, and of which project.
const OURS: &str = "ours";
/// Says that the result is in the person's folder.
const APPLIED: &str = "applied";

/// The name of the folder of a swarm: the session it was started in, and which one it is there.
pub(crate) fn name_of_home(session: &str, id: &str) -> String {
    format!("{session}-{id}")
}

/// The session that a swarm with this folder was started in.
fn session_of(home: &str) -> Option<String> {
    let name = Path::new(home).file_name()?.to_str()?;
    name.rsplit_once('-').map(|(session, _)| session.to_owned())
}

/// With less than this left on the disk, that is worth saying beside any trouble with files.
#[cfg(unix)]
const LITTLE_ROOM: u64 = 1 << 30;

/// Git names the file that it could not write, and not that the disk is full.
#[cfg(unix)]
pub(crate) fn with_room(folder: &Path, why: String) -> String {
    let about = folder.ancestors().find_map(|folder| rustix::fs::statvfs(folder).ok());
    let free = about.map(|about| about.f_bavail * about.f_frsize);
    match free.filter(|free| *free < LITTLE_ROOM) {
        Some(free) => format!("{why} Only {} MB are free on this disk.", free >> 20),
        None => why,
    }
}

#[cfg(not(unix))]
pub(crate) fn with_room(_: &Path, why: String) -> String {
    why
}

/// A swarm that has a folder on this computer.
pub struct Left {
    pub folder: PathBuf,
    /// The session it was started in. That can be gone already.
    pub session: String,
    /// The root of the project it worked for.
    pub project: PathBuf,
}

impl Left {
    /// Whether the person never got something that is in it. What can't be looked at may hold something.
    /// Only reads, because the swarm can be at work in another program.
    pub fn holds_work(&self) -> bool {
        let home = Home {
            repo: self.folder.join("repo"),
            folder: self.folder.clone(),
            project: self.project.clone(),
            named: self.project.clone(),
            inside: PathBuf::new(),
            making: Mutex::default(),
        };
        home.holds_work().unwrap_or(true)
    }
}

/// All swarms that have a folder in `homes`.
pub fn left_in(homes: &Path) -> Vec<Left> {
    let folders = fs::read_dir(homes).into_iter().flatten().flatten().map(|entry| entry.path());
    let read = |folder: PathBuf| {
        let ours = fs::read_to_string(folder.join(OURS)).ok()?;
        let project = ours.lines().nth(1)?.into();
        Some(Left { session: session_of(folder.to_str()?)?, project, folder })
    };
    folders.filter_map(read).collect()
}

/// Deletes everything of a swarm. Links are removed and never followed.
pub fn delete_home(folder: &Path) -> Outcome<()> {
    if !folder.join(OURS).is_file() {
        return Err(format!("{} was not made by a swarm, so it stays.", folder.display()));
    }
    fs::remove_dir_all(folder).map_err(|error| format!("{} could not be deleted: {error}", folder.display()))
}

impl Home {
    /// Makes the folder, which must not exist, and takes in the project that `cwd` belongs to.
    pub fn make(folder: &Path, cwd: &Path) -> Outcome<Made> {
        if let Some(parent) = folder.parent() {
            fs::create_dir_all(parent).map_err(|error| no_folder(parent, &error))?;
        }
        // Fails when it is there, so two programs never take the same one.
        make_private(folder).map_err(|error| no_folder(folder, &error))?;
        let made = Self::make_in(folder, cwd);
        if made.is_err() {
            // Begun just now by us, and nobody has worked in it.
            fs::remove_dir_all(folder).ok();
        }
        made
    }

    fn make_in(folder: &Path, given: &Path) -> Outcome<Made> {
        let cwd = real(given)?;
        let theirs = Theirs::find(&cwd)?;
        let project = theirs.as_ref().map_or_else(|| cwd.clone(), |theirs| theirs.root.clone());
        let inside = cwd.strip_prefix(&project).unwrap_or(Path::new("")).to_owned();
        // The project stands in it for whoever deletes what is saved about one.
        fs::write(folder.join(OURS), format!("A swarm of Blink Code lives here.\n{}\n", text(&project)?))
            .map_err(|error| no_folder(folder, &error))?;
        let folder = real(folder)?;
        let repo = folder.join("repo");
        let named = as_given(given, &inside, &project);
        let home = Self { repo, folder, project, named, inside, making: Mutex::default() };
        home.make_repo(theirs.as_ref())?;
        let (base, left_out) = home.take_in(theirs.as_ref())?;
        home.git(&["update-ref", RESULT, &base])?;
        home.copy(RESULT_COPY, &base)?;
        Ok(Made { home, base, left_out })
    }

    /// Goes on with a home that was made earlier, for the project that `cwd` belongs to. Work
    /// that was being brought onto the result when the program ended is taken off it again: it is
    /// still in its worker's copy.
    pub fn open(folder: &Path, given: &Path) -> Outcome<Self> {
        let folder = real(folder)?;
        let cwd = real(given)?;
        let project = Theirs::find(&cwd)?.map_or_else(|| cwd.clone(), |theirs| theirs.root);
        let inside = cwd.strip_prefix(&project).unwrap_or(Path::new("")).to_owned();
        let (repo, named) = (folder.join("repo"), as_given(given, &inside, &project));
        let home = Self { repo, folder, project, named, inside, making: Mutex::default() };
        home.break_locks();
        home.undo()?;
        Ok(home)
    }

    /// The root of the project that a folder belongs to: of its repository, or the folder itself.
    pub fn root_of(cwd: &Path) -> Outcome<PathBuf> {
        let cwd = real(cwd)?;
        Ok(Theirs::find(&cwd)?.map_or(cwd, |theirs| theirs.root))
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The root of the person's project.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// The root of a copy, and the folder in it where work happens.
    pub fn place(&self, copy: &str) -> (PathBuf, PathBuf) {
        let root = self.folder.join("copies").join(copy);
        let cwd = root.join(&self.inside);
        (root, cwd)
    }

    pub fn has_copy(&self, copy: &str) -> bool {
        self.place(copy).0.is_dir() && self.git(&["rev-parse", "--verify", "-q", &start_of(copy)]).is_ok()
    }

    /// Makes a copy of the project as `commit` has it. Half a copy is never left behind.
    pub fn copy(&self, copy: &str, commit: &str) -> Outcome<()> {
        let _one_at_a_time = self.one_at_a_time();
        let (root, _) = self.place(copy);
        if !self.has_copy(copy) {
            // The program ended while it was being made, so nobody has worked in it.
            self.forget(copy);
        }
        let made = self.copy_in(copy, commit, &root);
        if made.is_err() {
            self.forget(copy);
        }
        made
    }

    fn copy_in(&self, copy: &str, commit: &str, root: &Path) -> Outcome<()> {
        let path = text(root)?;
        self.git(&["worktree", "add", "-q", "--detach", path, commit])?;
        // An index of our own: whatever the worker does with Git, ours still knows the start.
        fs::copy(self.of_copy(copy).join("index"), self.own_index(copy))
            .map_err(|error| no_folder(root, &error))?;
        let along = fs::read_to_string(self.folder.join("along")).unwrap_or_default();
        for name in along.lines() {
            copying::copy(&self.project.join(name), &root.join(name))
                .map_err(|error| format!("{name} could not be copied for {copy}: {error}"))?;
        }
        // Last, because a copy counts as made once this is there.
        self.git(&["update-ref", &start_of(copy), commit]).map(drop)
    }

    /// The files of a copy that a worker is shown at the start: those that are its own and there
    /// already, then those the plan names. Nothing is said about what is left out, because the
    /// worker can still read it.
    pub fn to_show(&self, copy: &str, own: &[String], others: &[String]) -> Outcome<Vec<PathBuf>> {
        let known: Vec<String> = names(&self.in_copy(copy, &["ls-files", "-z"])?).collect();
        let mut wanted: Vec<&String> = Vec::new();
        for (text, most) in
            own.iter().map(|text| (text, SHOWN_OF_A_PATTERN)).chain(others.iter().map(|text| (text, 1)))
        {
            let Ok(claim) = Claim::parse(text) else { continue };
            let covered: Vec<&String> =
                known.iter().filter(|name| claim.covers(name)).take(most + 1).collect();
            if covered.len() <= most {
                wanted.extend(covered);
            }
        }
        let (root, _) = self.place(copy);
        let mut left = SHOWN_BYTES;
        let mut shown: Vec<PathBuf> = Vec::new();
        for path in wanted.into_iter().map(|name| root.join(name)) {
            let size =
                fs::symlink_metadata(&path).ok().filter(fs::Metadata::is_file).map(|about| about.len());
            let Some(size) = size.filter(|size| *size <= left.min(SHOWN_FILE)) else { continue };
            if shown.len() < SHOWN && !shown.contains(&path) && is_text(&path) {
                left -= size;
                shown.push(path);
            }
        }
        Ok(shown)
    }

    /// What stands in a copy now, as a commit on top of where it began.
    pub fn work(&self, copy: &str) -> Outcome<Work> {
        let start = self.commit_of(&start_of(copy))?;
        self.in_copy(copy, &["add", "-A", "--", "."])?;
        let tree = line(self.in_copy(copy, &["write-tree"])?);
        let changes = self.changes(&start, &tree)?;
        if changes.is_empty() {
            return Ok(Work { commit: None, changes });
        }
        let commit = self.commit(&tree, Some(&start), copy)?;
        Ok(Work { commit: Some(commit), changes })
    }

    /// Remembers a copy as it stands now, for [`back_to`](Self::back_to).
    pub fn mark(&self, copy: &str) -> Outcome<String> {
        self.in_copy(copy, &["add", "-A", "--", "."])?;
        Ok(line(self.in_copy(copy, &["write-tree"])?))
    }

    /// Takes everything back that changed in a copy since `mark`. What Git ignores stays, so the next
    /// check doesn't build everything again.
    pub fn back_to(&self, copy: &str, mark: &str) -> Outcome<()> {
        self.in_copy(copy, &["read-tree", "-u", "--reset", mark])?;
        self.in_copy(copy, &["clean", "-q", "-ffd"]).map(drop)
    }

    /// Brings a commit onto the result, to be checked there. It counts only after [`keep`].
    ///
    /// [`keep`]: Self::keep
    pub fn bring(&self, commit: &str) -> Outcome<Result<String, Conflict>> {
        let pick = ["-c", "merge.renames=false", "-c", "merge.conflictStyle=merge", "cherry-pick", commit];
        let Err(why) = self.on_result(&pick) else {
            return Ok(Ok(line(self.on_result(&["rev-parse", "HEAD"])?)));
        };
        let open = self.on_result(&["diff", "--name-only", "--diff-filter=U", "-z"])?;
        let files: Vec<String> =
            split(&open).map(|name| String::from_utf8_lossy(name).into_owned()).collect();
        let (root, _) = self.place(RESULT_COPY);
        let mut both = String::new();
        for name in &files {
            let content = fs::read(root.join(name)).unwrap_or_default();
            let shown: String = String::from_utf8_lossy(&content).chars().take(LONGEST_CONFLICT).collect();
            both.push_str(&format!("{name}:\n{shown}\n"));
        }
        let merged = if files.is_empty() { Err(why) } else { self.as_it_stands() };
        self.undo()?;
        Ok(Err(Conflict { files, text: both, merged: merged? }))
    }

    /// The result's copy with everything in it, also what isn't solved, as a commit on the result.
    fn as_it_stands(&self) -> Outcome<String> {
        self.on_result(&["add", "-A", "--", "."])?;
        let tree = line(self.on_result(&["write-tree"])?);
        self.commit(&tree, Some(&self.result()?), "both sides")
    }

    /// Gives a copy everything that has landed, with its own work on top as it is in `merged`, a
    /// commit whose parent is the result. Without one it had no work. What Git ignores stays.
    pub fn renew(&self, copy: &str, merged: Option<&str>) -> Outcome<()> {
        let (state, start) = match merged {
            Some(merged) => (merged.to_owned(), self.commit_of(&format!("{merged}^"))?),
            None => (self.result()?, self.result()?),
        };
        // Everything in the copy is in a commit already, so nothing is lost here.
        self.in_copy(copy, &["read-tree", "-u", "--reset", &state])?;
        self.git(&["update-ref", &start_of(copy), &start]).map(drop)
    }

    /// The result is now what stands in its copy.
    pub fn keep(&self, commit: &str) -> Outcome<()> {
        let before = self.result()?;
        self.git(&["update-ref", RESULT, commit, &before])?;
        self.undo()
    }

    /// Takes everything off the result's copy that didn't land, also what a check left behind.
    /// What Git ignores stays, so the next check doesn't build everything again.
    pub fn undo(&self) -> Outcome<()> {
        // There is nothing to give up most of the time, and Git calls that an error.
        self.on_result(&["cherry-pick", "--quit"]).ok();
        self.on_result(&["reset", "-q", "--hard", RESULT])?;
        self.on_result(&["clean", "-q", "-ffd"]).map(drop)
    }

    /// The commit that holds everything that has landed.
    pub fn result(&self) -> Outcome<String> {
        self.commit_of(RESULT)
    }

    /// What landed after `base`, oldest first: the copy it came from, and its commit on the
    /// result. This is the truth when a program was killed right after landing.
    pub fn landed(&self, base: &str) -> Outcome<Vec<(String, String)>> {
        let list = self.git(&["log", "--reverse", "--format=%H %s", &format!("{base}..{RESULT}")])?;
        let list = String::from_utf8_lossy(&list).into_owned();
        Ok(list
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(commit, copy)| (copy.into(), commit.into()))
            .collect())
    }

    /// The files that differ between two commits or trees.
    pub fn changes(&self, from: &str, to: &str) -> Outcome<Vec<Change>> {
        let raw = self.git(&["diff-tree", "-r", "-z", "--raw", "--no-renames", "--no-abbrev", from, to])?;
        let mut parts = split(&raw);
        let mut changes = Vec::new();
        while let (Some(about), Some(path)) = (parts.next(), parts.next()) {
            let about = String::from_utf8_lossy(about).into_owned();
            let fields: Vec<&str> = about.trim_start_matches(':').split(' ').collect();
            let [old_mode, new_mode, old_id, new_id, _] = fields[..] else {
                return Err("Git gave a list of changes that can't be read.".into());
            };
            let path = std::str::from_utf8(path)
                .map_err(|_| format!("{} has a name that isn't text.", String::from_utf8_lossy(path)))?;
            let entry = |mode, id: &str| Mode::of(mode).map(|mode| Entry { mode, id: id.into() });
            changes.push(Change {
                path: path.into(),
                old: entry(old_mode, old_id),
                new: entry(new_mode, new_id),
            });
        }
        Ok(changes)
    }

    pub fn count(&self, from: &str, to: &str) -> Outcome<FileCount> {
        let mut count = FileCount::default();
        for change in self.changes(from, to)? {
            match (change.old, change.new) {
                (None, _) => count.created += 1,
                (_, None) => count.deleted += 1,
                _ => count.changed += 1,
            }
        }
        let lines = self.git(&["diff-tree", "-r", "-z", "--numstat", "--no-renames", from, to])?;
        for entry in split(&lines) {
            // Files that aren't text have a dash there.
            let entry = String::from_utf8_lossy(entry).into_owned();
            let mut numbers = entry.split('\t').map(|number| number.parse::<u64>().unwrap_or_default());
            count.lines_added += numbers.next().unwrap_or_default();
            count.lines_removed += numbers.next().unwrap_or_default();
        }
        Ok(count)
    }

    /// The change as text, for somebody who reads it.
    pub fn patch(&self, from: &str, to: &str) -> Outcome<String> {
        let args = ["diff-tree", "-r", "-p", "--no-renames", "--no-ext-diff", "--no-textconv", from, to];
        self.git(&args).map(|patch| String::from_utf8_lossy(&patch).into_owned())
    }

    /// The contents of files, in the order asked for.
    pub fn contents(&self, ids: &[&str]) -> Outcome<Vec<Vec<u8>>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let asked = ids.join("\n") + "\n";
        let repo = text(&self.repo)?;
        let args = ["--git-dir", repo, "cat-file", "--batch"];
        let all = git::run(&self.folder, &args, &[], Some(asked.into_bytes()))?;
        let mut rest = all.as_slice();
        let mut contents = Vec::new();
        for id in ids {
            let missing = || format!("Git no longer has the content {id}.");
            let end = rest.iter().position(|byte| *byte == b'\n').ok_or_else(missing)?;
            let head = String::from_utf8_lossy(&rest[..end]).into_owned();
            let size: usize =
                head.rsplit(' ').next().and_then(|size| size.parse().ok()).ok_or_else(missing)?;
            let content = rest.get(end + 1..end + 1 + size).ok_or_else(missing)?;
            contents.push(content.to_vec());
            rest = rest.get(end + 2 + size..).unwrap_or_default();
        }
        Ok(contents)
    }

    /// What has to be written into the person's folder, and what stands in the way. Writes nothing.
    pub fn delivery(&self, base: &str) -> Outcome<Delivery> {
        let changes = self.changes(base, &self.result()?)?;
        let mut delivery = Delivery::default();
        let mut wanted = Vec::new();
        for change in changes {
            let is_link =
                |entry: &Option<Entry>| entry.as_ref().is_some_and(|entry| entry.mode == Mode::Link);
            if is_link(&change.old) || is_link(&change.new) {
                delivery.links.push(change.path);
            } else {
                wanted.push(change);
            }
        }
        let ids: Vec<&str> =
            wanted.iter().flat_map(|c| [&c.old, &c.new]).flatten().map(|entry| entry.id.as_str()).collect();
        let mut contents = self.contents(&ids)?.into_iter();
        for change in wanted {
            let old = change.old.as_ref().and_then(|_| contents.next());
            let new = change.new.as_ref().and_then(|_| contents.next());
            let path = change.path.split('/').fold(self.named.clone(), |path, name| path.join(name));
            let now = self.now(&change.path)?;
            let is_program = change.new.is_some_and(|entry| entry.mode == Mode::Program);
            if now == Now::File(new.clone()) {
                // The right to run it comes after its content, and could be missing.
                if !is_program || may_run(&path) {
                    delivery.there.push(change.path);
                    continue;
                }
            } else if now != Now::File(old) {
                delivery.conflicts.push(change.path);
                continue;
            }
            delivery.files.push(Delivered { name: change.path, path, content: new, is_program });
        }
        Ok(delivery)
    }

    /// What stands in the person's folder under this name.
    fn now(&self, name: &str) -> Outcome<Now> {
        let mut path = self.project.clone();
        let mut names = name.split('/').peekable();
        while let Some(part) = names.next() {
            path.push(part);
            let kind = match fs::symlink_metadata(&path) {
                Ok(about) => about.file_type(),
                Err(error)
                    if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) =>
                {
                    return Ok(Now::File(None));
                }
                Err(error) => return Err(format!("{name} can't be read: {error}")),
            };
            // Writing through a link could end anywhere.
            let fits = if names.peek().is_some() { kind.is_dir() } else { kind.is_file() };
            if !fits {
                return Ok(Now::SomethingElse);
            }
        }
        fs::read(&path)
            .map(|content| Now::File(Some(content)))
            .map_err(|error| format!("{name} can't be read: {error}"))
    }

    /// Copies with work that isn't on the result, each with the count of its files.
    pub fn unlanded(&self, copies: impl IntoIterator<Item = String>) -> Vec<(String, usize)> {
        let count = |copy: &String| match self.work(copy) {
            Ok(work) => work.changes.len(),
            // What can't be looked at may hold something.
            Err(_) => usize::from(self.place(copy).0.is_dir()),
        };
        copies
            .into_iter()
            .map(|copy| (count(&copy), copy))
            .filter(|(n, _)| *n > 0)
            .map(|(n, c)| (c, n))
            .collect()
    }

    /// Files that a worker made and Git ignores, so they are no part of its work and don't come along with
    /// it. Without what programs make again by themselves, and what was copied in at the start.
    pub fn ignored(&self, copy: &str) -> Outcome<Vec<String>> {
        let along = fs::read_to_string(self.folder.join("along")).unwrap_or_default();
        let is_known = |name: &str| {
            let is_part = |one: &str| one == name || one.ends_with('/') && name.starts_with(one);
            // A folder that holds some of them is named as a whole.
            along.lines().any(|one| is_part(one) || name.ends_with('/') && one.starts_with(name))
        };
        let found =
            self.in_copy(copy, &["ls-files", "-o", "-i", "--exclude-standard", "--directory", "-z"])?;
        let is_work = |name: &String| {
            let last = name.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
            !DEPENDENCIES.contains(&last) && !fills_itself(last) && !is_known(name)
        };
        Ok(names(&found).filter(is_work).collect())
    }

    /// The result is in the person's folder, and the copies stay for what didn't come along.
    pub fn mark_applied(&self) {
        // Without it somebody is only told once too often that there is work in here.
        fs::write(self.folder.join(APPLIED), "").ok();
    }

    /// A result that was not applied, work that didn't land, or files that Git ignores.
    fn holds_work(&self) -> Outcome<bool> {
        let landed = self.landed(&self.commit_of(&start_of(RESULT_COPY))?)?;
        if !landed.is_empty() && !self.folder.join(APPLIED).exists() {
            return Ok(true);
        }
        let copies = fs::read_dir(self.folder.join("copies")).map_err(|error| error.to_string())?;
        for copy in copies.flatten().filter_map(|copy| copy.file_name().into_string().ok()) {
            // One without a start was never finished, so nobody has worked in it.
            if copy == RESULT_COPY || !self.has_copy(&copy) {
                continue;
            }
            let has_landed = landed.iter().any(|(name, _)| *name == copy);
            if !has_landed && self.is_changed(&copy)? || !self.ignored(&copy)?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Like [`work`](Self::work), and leaves everything as it is.
    fn is_changed(&self, copy: &str) -> Outcome<bool> {
        let start = start_of(copy);
        let same = self.in_copy(copy, &["diff", "--quiet", "--no-ext-diff", "--no-textconv", &start, "--"]);
        Ok(same.is_err() || !self.in_copy(copy, &["ls-files", "-o", "--exclude-standard", "-z"])?.is_empty())
    }

    /// Deletes one copy, whatever is in it. The caller has made sure that nothing is lost.
    pub fn remove_copy(&self, copy: &str) {
        let _one_at_a_time = self.one_at_a_time();
        self.forget(copy);
    }

    fn forget(&self, copy: &str) {
        self.git(&["update-ref", "-d", &start_of(copy)]).ok();
        // Links are removed and never followed. What a program still holds stays until later.
        fs::remove_dir_all(self.place(copy).0).ok();
        fs::remove_dir_all(self.of_copy(copy)).ok();
    }

    /// Deletes everything of this swarm. Links are removed and never followed.
    pub fn remove(&self) -> Outcome<()> {
        delete_home(&self.folder)
    }

    fn make_repo(&self, theirs: Option<&Theirs>) -> Outcome<()> {
        let repo = text(&self.repo)?;
        let format = theirs.map_or("sha1", |theirs| theirs.format.as_str());
        let format = format!("--object-format={format}");
        git::run(&self.folder, &["init", "-q", "--bare", "--template=", &format, repo], &[], None)?;
        for (name, value) in [
            ("core.hooksPath", if cfg!(windows) { "NUL" } else { "/dev/null" }),
            ("core.autocrlf", "false"),
            ("core.longpaths", "true"),
            ("core.compression", "1"),
            ("gc.auto", "0"),
            ("maintenance.auto", "false"),
            ("commit.gpgSign", "false"),
            ("user.name", "Blink Code"),
            ("user.email", "swarm@localhost"),
        ] {
            self.git(&["config", name, value])?;
        }
        let info = self.repo.join("info");
        fs::create_dir_all(&info).map_err(|error| no_folder(&info, &error))?;
        let mut exclude = NEVER_WORK.map(|name| format!("{name}/\n")).concat();
        if let Some(theirs) = theirs {
            let objects = text(&theirs.objects)?;
            write(&self.repo.join("objects/info/alternates"), &format!("{objects}\n"))?;
            // Without it Git would look for the history before a shallow clone.
            if let Ok(shallow) = fs::read_to_string(&theirs.shallow) {
                write(&self.repo.join("shallow"), &shallow)?;
            }
            exclude.push_str(&fs::read_to_string(&theirs.exclude).unwrap_or_default());
        }
        if let Ok(own) = self.folder.strip_prefix(&self.project) {
            exclude.push_str(&format!("\n/{}/\n", text(own)?.replace('\\', "/")));
        }
        write(&info.join("exclude"), &exclude)?;
        write(&info.join("attributes"), AS_IT_IS)
    }

    /// Saves the project as it is on the disk. Gives the commit and what is not in it.
    fn take_in(&self, theirs: Option<&Theirs>) -> Outcome<(String, Vec<String>)> {
        let index = self.repo.join("base-index");
        let project = text(&self.project)?.to_owned();
        let repo = text(&self.repo)?.to_owned();
        let run = |args: &[&str]| {
            let all = [&["--git-dir", &repo, "--work-tree", &project], args].concat();
            git::run(&self.project, &all, &[("GIT_INDEX_FILE", index.as_os_str())], None)
        };
        let mut left_out = Vec::new();
        // Their index says which files haven't changed since Git last read them, which saves
        // reading them. It counts only where Git keeps files as they are on the disk.
        let known = theirs.filter(|theirs| theirs.keeps_bytes).is_some_and(|theirs| {
            fs::copy(&theirs.index, &index).is_ok() && run(&["add", "-A", "--", "."]).is_ok()
        });
        if !known {
            fs::remove_file(&index).ok();
            if let Err(why) = run(&["add", "-A", "--ignore-errors", "--", "."]) {
                left_out.push(format!("files that can't be read ({why})"));
            }
        }
        let listed = run(&["ls-files", "-s", "-z"])?;
        for entry in split(&listed).filter(|entry| entry.starts_with(b"160000 ")) {
            let entry = String::from_utf8_lossy(entry).into_owned();
            let name = entry.split_once('\t').map_or("", |(_, name)| name);
            left_out.push(format!("{name}/: a Git repository of its own"));
        }
        let ignored = run(&["ls-files", "-o", "-i", "--exclude-standard", "--directory", "-z"])?;
        let include = self.project.join(INCLUDE);
        let listed = if include.is_file() {
            run(&["ls-files", "-o", "-i", &format!("--exclude-from={INCLUDE}"), "-z"])?
        } else {
            Vec::new()
        };
        let mut along: BTreeSet<String> = names(&listed).collect();
        for name in names(&ignored) {
            let last = name.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_owned();
            if DEPENDENCIES.contains(&last.as_str()) {
                along.insert(name);
                continue;
            }
            if fills_itself(&last) {
                continue;
            }
            // Git gives a folder in which everything is ignored as one name.
            let (inside, has_more) =
                if name.ends_with('/') { look_inside(&self.project, &name) } else { (vec![], true) };
            along.extend(inside);
            let is_part = |known: &String| *known == name || name.ends_with('/') && known.starts_with(&name);
            if has_more && !names(&listed).any(|known| is_part(&known)) {
                left_out.push(format!("{name}: ignored by Git"));
            }
        }
        let along: String =
            along.iter().filter(|name| !name.contains('\n')).map(|name| format!("{name}\n")).collect();
        write(&self.folder.join("along"), &along)?;
        let tree = line(run(&["write-tree"])?);
        let head = theirs.and_then(|theirs| theirs.head.as_deref());
        Ok((self.commit(&tree, head, "the project at the start")?, left_out))
    }

    fn commit(&self, tree: &str, parent: Option<&str>, words: &str) -> Outcome<String> {
        let mut args = vec!["commit-tree", tree, "-m", words];
        if let Some(parent) = parent {
            args.extend(["-p", parent]);
        }
        self.git(&args).map(line)
    }

    fn commit_of(&self, name: &str) -> Outcome<String> {
        self.git(&["rev-parse", "--verify", &format!("{name}^{{commit}}")]).map(line)
    }

    fn git(&self, args: &[&str]) -> Outcome<Vec<u8>> {
        git::run(&self.folder, &[&["--git-dir", text(&self.repo)?], args].concat(), &[], None)
    }

    fn on_result(&self, args: &[&str]) -> Outcome<Vec<u8>> {
        self.at_copy(RESULT_COPY, args, &[])
    }

    /// Git with our own index for a copy.
    fn in_copy(&self, copy: &str, args: &[&str]) -> Outcome<Vec<u8>> {
        self.at_copy(copy, args, &[("GIT_INDEX_FILE", self.own_index(copy).as_os_str())])
    }

    /// Names the repository each time: the `.git` file in a copy belongs to whoever works there,
    /// and could lead Git anywhere.
    fn at_copy(&self, copy: &str, args: &[&str], env: &[(&str, &OsStr)]) -> Outcome<Vec<u8>> {
        let (root, _) = self.place(copy);
        let repo = self.of_copy(copy);
        let all = [&["--git-dir", text(&repo)?, "--work-tree", text(&root)?], args].concat();
        git::run(&root, &all, env, None)
    }

    /// Where Git keeps what it knows about one copy.
    fn of_copy(&self, copy: &str) -> PathBuf {
        self.repo.join("worktrees").join(copy)
    }

    fn own_index(&self, copy: &str) -> PathBuf {
        self.of_copy(copy).join("swarm-index")
    }

    /// A program that was killed leaves its locks. The session lets only one program in here.
    fn break_locks(&self) {
        let copies = fs::read_dir(self.repo.join("worktrees")).into_iter().flatten().flatten();
        let folders = copies.map(|copy| copy.path()).chain([self.repo.clone(), self.repo.join("refs/heads")]);
        for entry in folders.filter_map(|folder| fs::read_dir(folder).ok()).flatten().flatten() {
            if entry.path().extension() == Some(OsStr::new("lock")) {
                fs::remove_file(entry.path()).ok();
            }
        }
    }

    fn one_at_a_time(&self) -> MutexGuard<'_, ()> {
        self.making.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(PartialEq, Eq)]
enum Now {
    File(Option<Vec<u8>>),
    /// A link, a folder, or something behind a link.
    SomethingElse,
}

impl Mode {
    fn of(mode: &str) -> Option<Self> {
        match mode {
            "000000" => None,
            "100755" => Some(Self::Program),
            "120000" => Some(Self::Link),
            "160000" => Some(Self::Repository),
            _ => Some(Self::File),
        }
    }
}

/// The person's repository, which is only read.
struct Theirs {
    root: PathBuf,
    objects: PathBuf,
    index: PathBuf,
    exclude: PathBuf,
    shallow: PathBuf,
    format: String,
    /// Absent before the first commit.
    head: Option<String>,
    /// Git changes no line end and runs no filter on the way in and out.
    keeps_bytes: bool,
}

impl Theirs {
    /// `None` when the folder belongs to no repository.
    fn find(cwd: &Path) -> Outcome<Option<Self>> {
        let ask = |args: &[&str]| git::run(cwd, &[&["rev-parse"], args].concat(), &[], None).map(line);
        // Looking for the marker ourselves keeps "no repository" apart from every other trouble.
        if !cwd.ancestors().any(|folder| folder.join(".git").exists()) {
            return if ask(&["--is-bare-repository"]).as_deref() == Ok("true") {
                Err("This is a repository without files. Start in a folder that has the project.".into())
            } else {
                git::run(cwd, &["--version"], &[], None).map(|_| None)
            };
        }
        let root = real(Path::new(&ask(&["--show-toplevel"])?))?;
        let path = |name: &str| ask(&["--path-format=absolute", "--git-path", name]).map(PathBuf::from);
        // The runner sets this one itself, so it has to be read from the files.
        let converts = git::run(&root, &["config", "--show-origin", "--get-all", "core.autocrlf"], &[], None)
            .map(|all| String::from_utf8_lossy(&all).into_owned())
            .unwrap_or_default()
            .lines()
            .filter(|line| !line.starts_with("command line:"))
            .any(|line| !line.ends_with("false"));
        let attributes = git::run(
            &root,
            &[
                "ls-files",
                "-c",
                "-o",
                "--exclude-standard",
                "-z",
                "--",
                ".gitattributes",
                "**/.gitattributes",
            ],
            &[],
            None,
        );
        let has_attributes = attributes.is_ok_and(|found| !found.is_empty())
            || fs::metadata(path("info/attributes")?).is_ok_and(|about| about.len() > 0)
            || git::run(&root, &["var", "GIT_ATTR_GLOBAL"], &[], None)
                .is_ok_and(|path| fs::metadata(line(path)).is_ok_and(|about| about.len() > 0));
        Ok(Some(Self {
            objects: path("objects")?,
            index: path("index")?,
            exclude: path("info/exclude")?,
            shallow: path("shallow")?,
            format: ask(&["--show-object-format"])?,
            head: ask(&["--verify", "-q", "HEAD^{commit}"]).ok(),
            keeps_bytes: !converts && !has_attributes,
            root,
        }))
    }
}

/// Folders of dependencies inside an ignored folder, and whether it holds anything else.
fn look_inside(project: &Path, name: &str) -> (Vec<String>, bool) {
    let (mut found, mut has_more) = (Vec::new(), false);
    let mut open = vec![name.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(project.join(&folder)).into_iter().flatten().flatten() {
            let last = entry.file_name().to_string_lossy().into_owned();
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                has_more = true;
            } else if DEPENDENCIES.contains(&last.as_str()) {
                found.push(format!("{folder}{last}/"));
            } else if !fills_itself(&last) {
                open.push(format!("{folder}{last}/"));
            }
        }
    }
    (found, has_more)
}

fn fills_itself(folder: &str) -> bool {
    NEVER_WORK.contains(&folder) || MADE_AGAIN.contains(&folder)
}

/// As far as its beginning tells.
fn is_text(path: &Path) -> bool {
    let mut start = Vec::new();
    let read = fs::File::open(path).and_then(|file| file.take(1_024).read_to_end(&mut start));
    read.is_ok() && !start.contains(&0)
}

#[cfg(unix)]
fn may_run(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(file).is_ok_and(|about| about.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn may_run(_: &Path) -> bool {
    true
}

fn start_of(copy: &str) -> String {
    format!("refs/start/{copy}")
}

fn split(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|byte| *byte == 0).filter(|entry| !entry.is_empty())
}

fn names(list: &[u8]) -> impl Iterator<Item = String> {
    split(list).filter_map(|name| std::str::from_utf8(name).ok()).map(str::to_owned)
}

fn line(output: Vec<u8>) -> String {
    String::from_utf8_lossy(&output).trim().to_owned()
}

fn text(path: &Path) -> Outcome<&str> {
    path.to_str().ok_or_else(|| format!("The name of the folder {} isn't text.", path.display()))
}

/// The one true name of a folder, without the `\\?\` that Git on Windows can't read.
pub fn real(path: &Path) -> Outcome<PathBuf> {
    let real = fs::canonicalize(path).map_err(|error| no_folder(path, &error))?;
    let plain =
        real.to_str().and_then(|text| text.strip_prefix(r"\\?\")).filter(|text| !text.starts_with("UNC"));
    Ok(plain.map(PathBuf::from).unwrap_or(real))
}

/// The root of the project in the words of `given`, a folder that lies `inside` it.
fn as_given(given: &Path, inside: &Path, project: &Path) -> PathBuf {
    let root = given.ancestors().nth(inside.components().count());
    // Behind a link the folders above are others.
    let root = root.filter(|root| real(root).is_ok_and(|root| root == project));
    root.unwrap_or(project).to_owned()
}

fn no_folder(path: &Path, error: &io::Error) -> String {
    format!("The folder {} can't be used: {error}", path.display())
}

fn write(path: &Path, text: &str) -> Outcome<()> {
    fs::write(path, text).map_err(|error| format!("{} can't be written: {error}", path.display()))
}

/// Copies of private code are nobody else's business.
fn make_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}
