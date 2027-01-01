//! Git's own folder, for the case that a command destroys it.
//!
//! Undo never takes back what Git did: a commit stays a commit. But after `rm -rf .git` there is
//! nothing left to protect, so then the repository comes back as it was before that command.
//!
//! The second copy costs almost no space: Git never changes an object once it is written, so
//! objects are shared with it, by a clone or a second name. Where the disk can do neither,
//! only a small repository is copied, and a large one is not covered.
//!
//! Commands write in Git's folder all the time, so nothing in it is trusted to stay what it was a
//! moment ago: see `place`.

use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use super::place::{self, Extra, Folder, Kind, Source};
use crate::fsio;

/// What is copied when nothing can be shared.
const MOST_COPIED: u64 = 100 << 20;
/// A repository with more loose files than this would hold up every command.
const MOST_FILES: usize = 100_000;

#[derive(Debug)]
pub(super) struct Repository {
    /// `.git` in the project.
    git: PathBuf,
    copy: PathBuf,
    /// Folders of objects, with the time they had when they were last the same as in the copy.
    same: HashMap<PathBuf, SystemTime>,
    copied: u64,
    /// It is too large for this disk. Said once, and not tried again.
    too_large: bool,
}

impl Repository {
    pub fn new(project: &Path, copy: PathBuf) -> Self {
        Self { git: project.join(".git"), copy, same: HashMap::new(), copied: 0, too_large: false }
    }

    pub fn folder(&self) -> &Path {
        &self.git
    }

    /// Makes the copy the same as the repository, unless that is broken: then the copy is all
    /// there is.
    pub fn save(&mut self) -> io::Result<()> {
        if self.too_large || self.is_destroyed() {
            return Ok(());
        }
        self.copied = 0;
        let mark = self.copy.join(WHOLE);
        fsio::private_dir(&self.copy)?;
        let done = self.save_folder(Path::new(""), &mut 0);
        if let Err(error) = done {
            // Half a repository would be worse than none.
            let _ = fs::remove_file(&mark);
            self.same.clear();
            if error.kind() == io::ErrorKind::FileTooLarge {
                self.too_large = true;
                let _ = fs::remove_dir_all(&self.copy);
                return Ok(());
            }
            return Err(error);
        }
        // Its time says when the copy was last of use.
        fs::write(mark, "")
    }

    /// Removes a copy that nothing has needed for so long.
    pub fn forget(&mut self, age: Duration) {
        let time = fs::metadata(self.copy.join(WHOLE)).and_then(|meta| meta.modified()).ok();
        let unused = time.and_then(|time| SystemTime::now().duration_since(time).ok());
        if unused.is_some_and(|unused| unused > age) {
            self.same.clear();
            // What stays is not whole any more, and goes the next time.
            let _ = fs::remove_file(self.copy.join("HEAD")).and_then(|()| fs::remove_dir_all(&self.copy));
        }
    }

    fn save_folder(&mut self, inside: &Path, count: &mut usize) -> io::Result<()> {
        let (from, to) = (self.git.join(inside), self.copy.join(inside));
        // Files come and go here, and none ever changes.
        let is_objects = inside.iter().any(|part| part == "objects");
        let time = fs::metadata(&from)?.modified()?;
        let holds_folders = inside.file_name().is_none_or(|name| name == "objects") || !is_objects;
        if !holds_folders && self.same.get(inside) == Some(&time) {
            return Ok(());
        }
        fs::create_dir_all(&to)?;
        let mut there: HashSet<OsString> = HashSet::new();
        for entry in fs::read_dir(&from)? {
            let entry = entry?;
            let (name, kind) = (entry.file_name(), entry.file_type()?);
            if is_passing(&name.to_string_lossy()) {
                continue;
            }
            let path = inside.join(&name);
            if kind.is_dir() {
                self.save_folder(&path, count)?;
            } else if kind.is_file() {
                *count += 1;
                if *count > MOST_FILES {
                    return Err(io::ErrorKind::FileTooLarge.into());
                }
                match self.save_file(&path, is_objects) {
                    // Git took it away in the meantime.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    other => other?,
                }
            } else {
                continue;
            }
            there.insert(name);
        }
        for entry in fs::read_dir(&to)?.flatten() {
            let name = entry.file_name();
            if there.contains(&name) || (inside.as_os_str().is_empty() && name == WHOLE) {
                continue;
            }
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        if !holds_folders {
            self.same.insert(inside.to_owned(), time);
        }
        Ok(())
    }

    fn save_file(&mut self, inside: &Path, never_changes: bool) -> io::Result<()> {
        let (from, to) = (self.git.join(inside), self.copy.join(inside));
        let (file, meta) = place::open_inside(&from)?;
        if let Ok(old) = fs::symlink_metadata(&to) {
            if old.len() == meta.len() && (never_changes || old.modified()? == meta.modified()?) {
                return Ok(());
            }
            fs::remove_file(&to)?;
        }
        if never_changes && share(&file, &meta, &from, &to).is_ok() {
            // A clone is a new file, which anybody of ours may write to.
            return fs::set_permissions(&to, meta.permissions());
        }
        self.copied += meta.len();
        if self.copied > MOST_COPIED {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let mut copy = fs::File::create_new(&to)?;
        io::copy(&mut &file, &mut copy)?;
        // With the same time it is known to be the same at the next look.
        copy.set_modified(meta.modified()?).ok();
        copy.set_permissions(meta.permissions())
    }

    /// Whether a command destroyed the repository and it can come back.
    pub fn can_come_back(&self) -> bool {
        self.copy.join(WHOLE).exists() && is_whole(&self.copy) && self.is_destroyed()
    }

    /// It was whole once, and now Git can't work with it, or only without its branches or its index.
    pub fn is_destroyed(&self) -> bool {
        !is_whole(&self.git) || self.has_begun_anew() || self.has_garbage()
    }

    /// An empty repository is in the place of one with commits, as after `rm -rf .git && git init`.
    pub fn has_begun_anew(&self) -> bool {
        // Git can move the branches of a whole repository into another format, and takes their history away for it.
        !has_tables(&self.git)
            && head_of(&self.git).is_some()
            && commit_of(&self.git).is_none()
            && !has_history(&self.git)
            && has_history(&self.copy)
    }

    /// Something stands in the place of a branch, the packed branches or the index that Git can't have written. Only
    /// what isn't the same as in the copy is read.
    fn has_garbage(&self) -> bool {
        if !self.copy.join(WHOLE).exists() || has_tables(&self.git) {
            return false;
        }
        let packed = |root: &Path| root.join("packed-refs").exists();
        // Git never takes this file away, also when no branch is left in it.
        packed(&self.copy) && !packed(&self.git) || self.has_garbage_in(Path::new(""))
    }

    fn has_garbage_in(&self, inside: &Path) -> bool {
        let entries = fs::read_dir(self.git.join(inside)).into_iter().flatten().flatten();
        entries.into_iter().any(|entry| {
            let (name, Ok(kind)) = (entry.file_name(), entry.file_type()) else { return false };
            let path = inside.join(&name);
            let own = own_part(&path);
            if kind.is_dir() {
                let holds_others = ["worktrees", "modules"].iter().any(|others| path.starts_with(others));
                return (own.starts_with("refs") || holds_others && !is_known(own))
                    && self.has_garbage_in(&path);
            }
            let is_asked = own.starts_with("refs")
                || ["HEAD", "packed-refs", "index"].iter().any(|one| own == Path::new(one));
            kind.is_file()
                && is_asked
                && !is_no_name_of_git(&name)
                && !self.is_the_same(&path)
                && !can_be_of_git(own, &entry.path(), &self.copy.join(&path))
        })
    }

    fn is_the_same(&self, inside: &Path) -> bool {
        let about = |root: &Path| {
            let meta = fs::symlink_metadata(root.join(inside)).ok()?;
            Some((meta.len(), meta.modified().ok()?))
        };
        about(&self.git).is_some_and(|now| about(&self.copy) == Some(now))
    }

    /// Puts back what is missing, and what a command wrote over. What Git itself did in the same command, such as a
    /// commit, stays.
    pub fn bring_back(&mut self) -> io::Result<()> {
        let keeps = if self.has_begun_anew() { Keeps::Nothing } else { Keeps::WhatIsGits };
        let git = open_or_make(&self.git)?;
        self.same.clear();
        put_back(&self.copy, &git, &self.git, (Path::new(""), keeps))
    }
}

/// Which files stay that are there when the repository comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keeps {
    WhatIsGits,
    Nothing,
}

/// Beside the files of the copy, once all of them are there.
const WHOLE: &str = "blinkcode-whole";

fn make_folder(folder: &Folder, name: &OsStr) -> io::Result<()> {
    match folder.make_folder(name, 0o755) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        other => other,
    }
}

/// A command can have deleted the project with everything in it.
fn open_or_make(path: &Path) -> io::Result<Folder> {
    match (Folder::open(path), path.parent(), path.file_name()) {
        (Err(error), Some(parent), Some(name)) if error.kind() == io::ErrorKind::NotFound => {
            make_folder(&open_or_make(parent)?, name)?;
            Folder::open(path)
        }
        (opened, ..) => opened,
    }
}

/// `at` is the real path of `to`, and `inside` the same from Git's folder on. A folder of it that was swapped for a link
/// is refused when it is opened, and then nothing more is put back.
fn put_back(from: &Path, to: &Folder, at: &Path, (inside, keeps): (&Path, Keeps)) -> io::Result<()> {
    let are_objects = own_part(inside).starts_with("objects");
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (name, path) = (entry.file_name(), entry.path());
        let there = to.stat(&name)?.map(|(kind, _)| kind);
        if entry.file_type()?.is_dir() {
            if there == Some(Kind::File) {
                to.remove(&name)?;
            }
            make_folder(to, &name)?;
            let below = at.join(&name);
            put_back(&path, &Folder::open(&below)?, &below, (&inside.join(&name), keeps))?;
            continue;
        }
        let stays = match there {
            None => false,
            Some(Kind::Folder) => true,
            Some(Kind::File) => {
                let inside = inside.join(&name);
                let own = own_part(&inside);
                // An object is never another one under the same name, so it is right in every repository.
                (keeps == Keeps::WhatIsGits || own.starts_with("objects"))
                    && can_be_of_git(own, &at.join(&name), &path)
            }
            Some(_) => false,
        };
        if name == WHOLE || stays {
            continue;
        }
        if there.is_some() {
            to.remove(&name)?;
        }
        let mut mode = place::stat_of(&fs::symlink_metadata(&path)?).mode & 0o777;
        // Git makes its objects read-only, and copies of earlier versions have lost that.
        if are_objects && !own_part(inside).starts_with("objects/info") {
            mode &= !0o222;
        }
        match put_file(to, &name, &path, mode, are_objects) {
            // Somebody was faster, and what is there stays.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            other => other?,
        }
    }
    if own_part(inside).starts_with("refs") {
        // A branch that is packed has no file of its own, and a broken one beside it would hide it.
        for entry in fs::read_dir(at)?.flatten() {
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            let is_known = from.join(entry.file_name()).exists() || is_no_name_of_git(&entry.file_name());
            if is_file && !is_known && reference_in(&entry.path()).is_none() {
                to.remove(&entry.file_name())?;
            }
        }
    }
    Ok(())
}

fn put_file(to: &Folder, name: &OsStr, from: &Path, mode: u32, is_object: bool) -> io::Result<()> {
    if is_object {
        match to.share(name, from, mode) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {}
            done => return done,
        }
    }
    let source = Source::Clone(from);
    #[cfg(unix)]
    return to.put_new(name, &source, mode, &Extra::default());
    #[cfg(not(unix))]
    to.put(name, &source, mode, &Extra::default(), false, &|| Ok(())).map(|_| ())
}

/// Two files with one content on the disk. `file` is what is open at `from`.
fn share(file: &fs::File, meta: &fs::Metadata, from: &Path, to: &Path) -> io::Result<()> {
    if place::clone_file(file, to).is_ok() {
        return Ok(());
    }
    fs::hard_link(from, to)?;
    // The name can lead to another file by now, and that one is none of ours.
    let is_same = place::stat_of(&fs::symlink_metadata(to)?).number == place::stat_of(meta).number;
    if is_same {
        return Ok(());
    }
    fs::remove_file(to)?;
    Err(io::Error::other("it was replaced at this very moment"))
}

/// Files of a program that runs right now.
pub(super) fn is_passing(name: &str) -> bool {
    name.ends_with(".lock") || name.starts_with("tmp_") || name.starts_with("fsmonitor--daemon")
}

fn text_of(path: &Path) -> Option<String> {
    String::from_utf8(place::read_some(path, 64 << 20).ok()?).ok()
}

fn head_of(git: &Path) -> Option<String> {
    reference_in(&git.join("HEAD"))
}

/// The commit in a file of Git, or the name of the branch that has it.
fn reference_in(file: &Path) -> Option<String> {
    let text = text_of(file)?;
    let text = text.trim();
    (is_commit(text) || text.starts_with("ref: ")).then(|| text.to_owned())
}

fn is_commit(text: &str) -> bool {
    text.len() >= 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What Git keeps in its folder, by the first part of the path.
const KNOWN: [&str; 11] = [
    "HEAD",
    "index",
    "refs",
    "packed-refs",
    "logs",
    "objects",
    "config",
    "hooks",
    "reftable",
    "worktrees",
    "modules",
];

fn is_known(path: &Path) -> bool {
    path.iter().next().and_then(OsStr::to_str).is_some_and(|first| KNOWN.contains(&first))
}

/// The same path as it is in a repository of its own: other worktrees and submodules have their own `HEAD`, index and
/// branches in this folder. `modules/libs/one/refs/heads/main` is `refs/heads/main`.
fn own_part(inside: &Path) -> &Path {
    let mut parts = inside.components();
    match inside.iter().next().and_then(OsStr::to_str) {
        Some("worktrees") => {
            parts.nth(1);
            parts.as_path()
        }
        Some("modules") => {
            parts.next();
            // The name of a submodule can have several parts.
            while !is_known(parts.as_path()) {
                if parts.next().is_none() {
                    return Path::new("");
                }
            }
            own_part(parts.as_path())
        }
        _ => inside,
    }
}

/// What other programs leave everywhere, and Git while it works.
fn is_no_name_of_git(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    is_passing(&name) || name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini")
}

/// Branches in tables, and not in files of their own.
fn has_tables(git: &Path) -> bool {
    git.join("reftable").is_dir()
}

/// Whether Git can have written what is in this file, also later than the copy: a branch can have gone on. `own` is its
/// path in the repository that it belongs to. What nobody can tell isn't Git's.
fn can_be_of_git(own: &Path, at: &Path, copy: &Path) -> bool {
    let size = |path: &Path| fs::symlink_metadata(path).map(|meta| meta.len()).ok();
    let begins_with = |start: &[u8]| place::read_some(at, start.len() as u64).is_ok_and(|text| text == start);
    let begins_with_commit = || {
        place::read_some(at, 40).is_ok_and(|text| text.len() == 40 && text.iter().all(u8::is_ascii_hexdigit))
    };
    let first = own.iter().next().and_then(OsStr::to_str).unwrap_or_default();
    let name = own.file_name().and_then(OsStr::to_str).unwrap_or_default();
    match (first, name) {
        ("objects", "commit-graph") => begins_with(b"CGPH"),
        ("objects", "multi-pack-index") => begins_with(b"MIDX"),
        ("objects", "commit-graph-chain") => begins_with_commit(),
        ("objects", "packs") => begins_with(b"P "),
        // Its name says what is in it, so only its size can be wrong.
        ("objects", _) => size(at) == size(copy),
        ("HEAD" | "refs", _) => reference_in(at).is_some(),
        ("packed-refs", _) => text_of(at).is_some_and(|text| {
            let is_row =
                |row: &str| row.starts_with(['#', '^']) || is_commit(row.split(' ').next().unwrap_or(""));
            !text.is_empty() && text.lines().all(is_row)
        }),
        ("reftable", "tables.list") => {
            text_of(at).is_some_and(|text| !text.is_empty() && text.lines().all(|row| row.ends_with(".ref")))
        }
        ("reftable", _) => begins_with(b"REFT"),
        ("logs", _) => begins_with_commit(),
        ("index", _) => begins_with(b"DIRC"),
        ("config", _) => text_of(at).is_some_and(|text| text.trim_start().starts_with(['[', '#', ';'])),
        // A script of the person can begin with anything, and usually says what runs it.
        ("hooks", _) => begins_with(b"#!") || !place::read_some(copy, 2).is_ok_and(|text| text == b"#!"),
        _ => false,
    }
}

/// The commit on which it stands. A new repository has none.
fn commit_of(git: &Path) -> Option<String> {
    let in_packed = |name: &str| {
        let packed = text_of(&git.join("packed-refs"))?;
        let line = packed.lines().find(|line| line.ends_with(&format!(" {name}")))?;
        line.split(' ').next().map(str::to_owned)
    };
    let mut at = head_of(git)?;
    // A branch can stand for another one. Git follows five of them.
    for _ in 0..5 {
        let Some(name) = at.strip_prefix("ref: ") else { break };
        at = text_of(&git.join(name)).map(|text| text.trim().to_owned()).or_else(|| in_packed(name))?;
    }
    Some(at)
}

/// What Git itself needs to call it a repository, and the commit it stands on.
fn is_whole(git: &Path) -> bool {
    if head_of(git).is_none() || !git.join("objects").is_dir() || !git.join("refs").is_dir() {
        return false;
    }
    let commit = commit_of(git);
    // Without a commit it is a new repository, unless it had some: then its branches are gone.
    let Some(commit) = commit else { return !has_history(git) };
    // Anything can stand in the file of a branch.
    if !is_commit(&commit) {
        return false;
    }
    let (start, rest) = commit.split_at(2);
    let in_packs = || {
        let packs = fs::read_dir(git.join("objects/pack")).into_iter().flatten().flatten();
        let packs = packs.filter(|entry| entry.path().extension().is_some_and(|e| e == "pack"));
        let sizes: Vec<u64> = packs.map(|entry| entry.metadata().map_or(0, |meta| meta.len())).collect();
        // The least that Git calls a pack.
        !sizes.is_empty() && sizes.iter().all(|size| *size >= 32)
    };
    // Objects can also be borrowed from another repository.
    fs::metadata(git.join("objects").join(start).join(rest)).is_ok_and(|meta| meta.len() > 0)
        || in_packs()
        || git.join("objects/info/alternates").is_file()
}

/// Git writes down where each branch was. That is left when the branches are deleted.
fn has_history(git: &Path) -> bool {
    fs::metadata(git.join("logs/HEAD")).is_ok_and(|meta| meta.len() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository(root: &Path) -> Repository {
        let git = root.join(".git");
        fs::create_dir_all(git.join("objects/aa")).unwrap();
        fs::create_dir_all(git.join("refs/heads")).unwrap();
        let commit = "aa".to_owned() + &"b".repeat(38);
        fs::write(git.join("objects/aa").join(&commit[2..]), "commit").unwrap();
        fs::write(git.join("refs/heads/main"), &commit).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        Repository::new(root, root.join("copy"))
    }

    /// A branch that was deleted on purpose is not in the copy any more, and an object that Git
    /// packed away takes no space.
    #[test]
    fn the_copy_follows_the_repository_and_goes_when_it_is_old() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::project::real(dir.path()).unwrap();
        let mut repository = repository(&root);
        let branch = |place: &str| root.join(place).join("refs/heads/old");
        fs::write(branch(".git"), "x").unwrap();
        repository.save().unwrap();
        assert!(branch("copy").exists());
        fs::remove_file(branch(".git")).unwrap();
        repository.save().unwrap();
        assert!(!branch("copy").exists() && !repository.can_come_back());
        repository.forget(Duration::from_secs(60));
        fs::remove_dir_all(root.join(".git")).unwrap();
        assert!(repository.can_come_back());
        // A broken repository never replaces the copy.
        repository.save().unwrap();
        repository.bring_back().unwrap();
        assert!(is_whole(&root.join(".git")) && !root.join(".git").join(WHOLE).exists());
        std::thread::sleep(Duration::from_millis(5));
        repository.forget(Duration::ZERO);
        assert!(!root.join("copy").exists());
    }

    /// Other worktrees and submodules have a repository of their own in Git's folder, and the same files in it.
    #[test]
    fn what_belongs_to_another_worktree_is_judged_the_same() {
        for (inside, own) in [
            ("HEAD", "HEAD"),
            ("refs/heads/modules/one", "refs/heads/modules/one"),
            ("worktrees/tree/index", "index"),
            ("worktrees/tree/logs/HEAD", "logs/HEAD"),
            ("worktrees/tree", ""),
            ("modules/one/refs/heads/main", "refs/heads/main"),
            ("modules/libs/one/objects/ab/cd", "objects/ab/cd"),
            ("modules/one/modules/two/index", "index"),
            ("modules/one/worktrees/tree/HEAD", "HEAD"),
            ("modules/libs", ""),
        ] {
            assert_eq!(own_part(Path::new(inside)), Path::new(own), "{inside}");
        }
    }

    /// What is in the file of the branch decides, also when that stands for another branch, and when a pack is there.
    #[test]
    fn a_branch_without_a_commit_is_broken() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::project::real(dir.path()).unwrap();
        repository(&root);
        let git = root.join(".git");
        fs::create_dir(git.join("objects/pack")).unwrap();
        fs::write(git.join("objects/pack/pack-1.pack"), "x".repeat(32)).unwrap();
        let commit = fs::read_to_string(git.join("refs/heads/main")).unwrap();
        let other = "c".repeat(40);
        for (main, is_whole_now) in [
            (commit.as_str(), true),
            (other.as_str(), true),
            ("ref: refs/heads/new\n", true),
            ("ref: refs/heads/main\n", false),
            ("gone\n", false),
            ("", false),
        ] {
            fs::write(git.join("refs/heads/new"), &commit).unwrap();
            fs::write(git.join("refs/heads/main"), main).unwrap();
            assert_eq!(is_whole(&git), is_whole_now, "{main:?}");
        }
    }

    /// Where nothing can be shared, a large repository is not copied, and is lost as before.
    #[test]
    fn a_repository_with_too_many_files_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::project::real(dir.path()).unwrap();
        let mut repository = repository(&root);
        fs::File::create(root.join(".git/large")).unwrap().set_len(MOST_COPIED + 1).unwrap();
        repository.save().unwrap();
        assert!(repository.too_large && !root.join("copy").exists());
    }
}
