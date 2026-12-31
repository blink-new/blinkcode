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

use super::place::{self, Extra, Folder, Source};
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
        if self.too_large || !is_whole(&self.git) {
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
            return Ok(());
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
        !is_whole(&self.git) && self.copy.join(WHOLE).exists() && is_whole(&self.copy)
    }

    /// Puts back what is missing. What is there stays, except a `HEAD` that says nothing.
    pub fn bring_back(&mut self) -> io::Result<()> {
        let git = open_or_make(&self.git)?;
        if head_of(&self.git).is_none() && git.stat(OsStr::new("HEAD"))?.is_some() {
            let _ = git.remove(OsStr::new("HEAD"));
        }
        self.same.clear();
        put_back(&self.copy, &git, &self.git, false)
    }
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

/// `at` is the real path of `to`. A folder of it that was swapped for a link is refused when it is
/// opened, and then nothing more is put back.
fn put_back(from: &Path, to: &Folder, at: &Path, are_objects: bool) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (name, path) = (entry.file_name(), entry.path());
        if entry.file_type()?.is_dir() {
            make_folder(to, &name)?;
            let inside = at.join(&name);
            put_back(&path, &Folder::open(&inside)?, &inside, are_objects || name == "objects")?;
            continue;
        }
        if name == WHOLE || to.stat(&name)?.is_some() {
            continue;
        }
        let mode = place::stat_of(&fs::symlink_metadata(&path)?).mode & 0o777;
        match put_file(to, &name, &path, mode, are_objects) {
            // Somebody was faster, and what is there stays.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            other => other?,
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
fn is_passing(name: &str) -> bool {
    name.ends_with(".lock") || name.starts_with("tmp_") || name.starts_with("fsmonitor--daemon")
}

fn text_of(path: &Path) -> Option<String> {
    String::from_utf8(place::read_some(path, 64 << 20).ok()?).ok()
}

fn head_of(git: &Path) -> Option<String> {
    let head = text_of(&git.join("HEAD"))?;
    let head = head.trim();
    let is_commit = head.len() >= 40 && head.bytes().all(|b| b.is_ascii_hexdigit());
    (is_commit || head.starts_with("ref: ")).then(|| head.to_owned())
}

/// What Git itself needs to call it a repository, and the commit it stands on.
fn is_whole(git: &Path) -> bool {
    let Some(head) = head_of(git) else { return false };
    if !git.join("objects").is_dir() || !git.join("refs").is_dir() {
        return false;
    }
    let commit = match head.strip_prefix("ref: ") {
        None => Some(head),
        Some(name) => text_of(&git.join(name)).map(|text| text.trim().to_owned()).or_else(|| {
            let packed = text_of(&git.join("packed-refs"))?;
            let line = packed.lines().find(|line| line.ends_with(&format!(" {name}")))?;
            line.split(' ').next().map(str::to_owned)
        }),
    };
    // Without a commit it is a new repository, unless it had some: then its branches are gone.
    let Some(commit) = commit else { return !has_history(git) };
    let (Some(start), Some(rest)) = (commit.get(..2), commit.get(2..)) else { return false };
    let in_packs = || {
        let packs = fs::read_dir(git.join("objects/pack")).into_iter().flatten().flatten();
        let mut packs = packs.filter(|entry| entry.path().extension().is_some_and(|e| e == "pack"));
        packs.next().is_some()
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
