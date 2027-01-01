//! A second project to break. It holds what undo covers, and nothing in it leads back.

use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
};

use super::{
    ChangeLimits, UncoveredReason, db,
    place::{self, Kind},
    repository::is_passing,
    walk::{self, threads},
};
use crate::{Result, StoreError, fsio};

/// A repository larger than this is only copied where the disk can share its space.
const LARGE_REPOSITORY: u64 = 500 << 20;

/// What a copy holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectCopy {
    pub files: usize,
    pub bytes: u64,
    /// What is not in it, and why.
    pub left_out: Vec<(PathBuf, String)>,
}

/// What a folder holds, so that two moments can be compared: folders, links and every byte.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fingerprint {
    parts: BTreeMap<PathBuf, Part>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Folder { mode: u32 },
    Link(PathBuf),
    File { hash: String, bytes: u64, mode: u32 },
}

impl Fingerprint {
    /// Everything in the folder that undo covers.
    pub fn of(root: &Path) -> Result<Self> {
        let walked = walk::walk(&[root.to_owned()], &ChangeLimits::default(), &HashSet::new());
        let parts = Mutex::new(BTreeMap::new());
        in_threads(walked.found.len(), |at| {
            let found = &walked.found[at];
            let failed = StoreError::io(&found.path);
            let mode = found.stat.mode & 0o777;
            let part = match found.kind {
                Kind::Folder => Part::Folder { mode },
                Kind::Link => Part::Link(fs::read_link(&found.path).map_err(failed)?),
                Kind::File => {
                    let (file, _) = place::open_inside(&found.path).map_err(StoreError::io(&found.path))?;
                    Part::File { hash: db::hash_file(&file).map_err(failed)?, bytes: found.stat.size, mode }
                }
                Kind::Other => return Ok(()),
            };
            let name = found.path.strip_prefix(root).unwrap_or(&found.path).to_owned();
            parts.lock().unwrap_or_else(PoisonError::into_inner).insert(name, part);
            Ok(())
        })?;
        Ok(Self { parts: parts.into_inner().unwrap_or_else(PoisonError::into_inner) })
    }

    /// Every file in Git's own folder, which the walk above passes by. Without one it is empty.
    pub fn of_repository(root: &Path) -> Result<Self> {
        let mut files = Vec::new();
        let mut open = vec![root.join(".git")];
        while let Some(folder) = open.pop() {
            // A command can take away a folder, and the right to read one.
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => open.push(entry.path()),
                    Ok(kind) if kind.is_file() && !is_passing(&entry.file_name().to_string_lossy()) => {
                        files.push(entry.path());
                    }
                    _ => {}
                }
            }
        }
        let parts = Mutex::new(BTreeMap::new());
        in_threads(files.len(), |at| {
            let path = &files[at];
            let (file, meta) = match place::open_inside(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                opened => opened.map_err(StoreError::io(path))?,
            };
            let hash = db::hash_file(&file).map_err(StoreError::io(path))?;
            let part = Part::File { hash, bytes: meta.len(), mode: place::stat_of(&meta).mode & 0o777 };
            let name = path.strip_prefix(root).unwrap_or(path).to_owned();
            parts.lock().unwrap_or_else(PoisonError::into_inner).insert(name, part);
            Ok(())
        })?;
        Ok(Self { parts: parts.into_inner().unwrap_or_else(PoisonError::into_inner) })
    }

    /// Whether there is something by this name.
    pub fn has(&self, name: &Path) -> bool {
        self.parts.contains_key(name)
    }

    /// Git's objects that are there and hold something else. Git itself never does that: their names say what is in them.
    pub fn broken_objects(&self, now: &Self) -> usize {
        let is_object = |name: &Path| {
            let name = name.strip_prefix(".git/objects").ok().and_then(|name| name.to_str());
            name.is_some_and(|name| !name.starts_with("info") && !name.contains("multi-pack-index"))
        };
        // Other rights break nothing.
        let holds = |part: &Part| match part {
            Part::File { hash, .. } => Some(hash.clone()),
            _ => None,
        };
        let is_broken =
            |name: &Path, part: &Part| now.parts.get(name).is_some_and(|now| holds(now) != holds(part));
        self.parts.iter().filter(|(name, part)| is_object(name) && is_broken(name, part)).count()
    }

    /// Files and links, without folders.
    pub fn files(&self) -> usize {
        self.parts.values().filter(|part| !matches!(part, Part::Folder { .. })).count()
    }

    /// What is not the same in both, by name.
    pub fn differences<'a>(&'a self, other: &'a Self) -> Vec<&'a Path> {
        let names = self.parts.iter().filter(|(name, part)| other.parts.get(*name) != Some(part));
        let new = other.parts.keys().filter(|name| !self.parts.contains_key(*name));
        let mut all: Vec<&Path> =
            names.map(|(name, _)| name.as_path()).chain(new.map(PathBuf::as_path)).collect();
        all.sort_unstable();
        all
    }
}

/// Opens every folder of a copy to us, so that it can be removed. What can't be opened stays closed.
pub fn open_folders(copy: &Path) {
    let mut open = vec![copy.to_owned()];
    while let Some(folder) = open.pop() {
        #[cfg(unix)]
        if let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) {
            let _ = place::Folder::open(parent)
                .and_then(|parent| parent.change_mode(name, |is_folder, _| is_folder.then_some(0o700)));
        }
        let inside = fs::read_dir(folder).into_iter().flatten().flatten();
        open.extend(inside.filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir())).map(|e| e.path()));
    }
}

/// Copies the project into `to`, a folder that doesn't exist yet. The project is only read.
///
/// A link that leads out of the project is left out, and one with the whole path of a place in
/// the project leads to the same place in the copy.
pub fn copy_project(from: &Path, to: &Path) -> Result<ProjectCopy> {
    let from = &crate::project::real(from).map_err(StoreError::io(from))?;
    let mut walked = walk::walk(std::slice::from_ref(from), &ChangeLimits::default(), &HashSet::new());
    fsio::private_dir(to).map_err(StoreError::io(to))?;
    // Folders first, so that whatever comes next has its place.
    walked.found.sort_by(|a, b| a.path.cmp(&b.path));
    let place = |path: &Path| to.join(path.strip_prefix(from).unwrap_or(path));
    let left_out = Mutex::new(Vec::new());
    let leave_out = |path: &Path, why: &str| {
        left_out.lock().unwrap_or_else(PoisonError::into_inner).push((path.to_owned(), why.to_owned()));
    };
    let folders = walked.found.iter().filter(|found| found.kind == Kind::Folder && found.path != *from);
    for folder in folders.clone() {
        let path = place(&folder.path);
        fs::create_dir_all(&path).map_err(StoreError::io(&path))?;
    }
    let (files, bytes) = (AtomicUsize::new(0), AtomicU64::new(0));
    in_threads(walked.found.len(), |at| {
        let found = &walked.found[at];
        let target = place(&found.path);
        match found.kind {
            Kind::File => match copy_file(&found.path, &target) {
                // It went away in the meantime, as files of running programs do.
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    leave_out(&found.path, "can't be read");
                    return Ok(());
                }
                Err(error) => return Err(StoreError::io(&found.path)(error)),
                Ok(()) => bytes.fetch_add(found.stat.size, Relaxed),
            },
            Kind::Link => {
                let leads_to = fs::read_link(&found.path).map_err(StoreError::io(&found.path))?;
                let Some(leads_to) = inside(from, to, &found.path, &leads_to) else {
                    leave_out(&found.path, "is a link that leads out of the project");
                    return Ok(());
                };
                if link(&leads_to, &target).is_err() {
                    leave_out(&found.path, "is a link, and none can be made here");
                    return Ok(());
                }
                0
            }
            Kind::Folder | Kind::Other => return Ok(()),
        };
        files.fetch_add(1, Relaxed);
        Ok(())
    })?;
    for (path, reason) in walked.left_out {
        if reason != UncoveredReason::VersionControl {
            leave_out(&path, &reason.to_string());
        } else if path != from.join(".git") {
            leave_out(&path, "is a repository inside the project");
        } else if let Err(why) = copy_repository(&path, &to.join(".git")) {
            let _ = fs::remove_dir_all(to.join(".git"));
            leave_out(&path, &why);
        }
    }
    // Last, because a folder can be closed to writing.
    #[cfg(unix)]
    for folder in folders.rev() {
        use std::os::unix::fs::PermissionsExt;
        let (path, mode) = (place(&folder.path), folder.stat.mode & 0o777);
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).map_err(StoreError::io(&path))?;
    }
    let mut left_out = left_out.into_inner().unwrap_or_else(PoisonError::into_inner);
    left_out.sort();
    Ok(ProjectCopy { files: files.into_inner(), bytes: bytes.into_inner(), left_out })
}

/// Never by a second name: whatever changes the copy must not reach the original.
fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let (file, meta) = place::open_inside(from)?;
    if place::clone_file(&file, to).is_err() {
        let mut target = fs::File::create_new(to)?;
        io::copy(&mut &file, &mut target)?;
    }
    fs::set_permissions(to, meta.permissions())
}

/// Where a link has to lead in the copy, or nothing when it leaves the project.
fn inside(from: &Path, to: &Path, link: &Path, leads_to: &Path) -> Option<PathBuf> {
    let mut parts = leads_to.components().skip_while(|part| !matches!(part, Component::Normal(_)));
    if parts.any(|part| part == Component::ParentDir) {
        return None;
    }
    if leads_to.is_absolute() {
        let normal = without_dots(leads_to)?;
        return normal.strip_prefix(from).ok().map(|rest| to.join(rest));
    }
    let whole = without_dots(&link.parent()?.join(leads_to))?;
    whole.starts_with(from).then(|| leads_to.to_owned())
}

/// `a/../b` is not taken for `b`: when `a` is a link, the system goes another way.
fn without_dots(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    Some(out)
}

#[cfg(unix)]
fn link(to: &Path, at: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(to, at)
}

#[cfg(windows)]
fn link(to: &Path, at: &Path) -> io::Result<()> {
    let target = at.parent().unwrap_or(at).join(to);
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(to, at)
    } else {
        std::os::windows::fs::symlink_file(to, at)
    }
}

/// Git's folder with everything in it, or why it can't be in the copy.
fn copy_repository(from: &Path, to: &Path) -> std::result::Result<(), String> {
    if !from.is_dir() {
        return Err("belongs to a repository outside the project".into());
    }
    stays_inside(from)?;
    let mut files: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut open = vec![(from.to_owned(), to.to_owned())];
    let mut bytes = 0;
    let words = |error: io::Error| format!("can't be copied: {error}");
    while let Some((from, to)) = open.pop() {
        fs::create_dir_all(&to).map_err(words)?;
        for entry in fs::read_dir(&from).map_err(words)?.flatten() {
            let target = to.join(entry.file_name());
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => open.push((entry.path(), target)),
                Ok(kind) if kind.is_file() && entry.path().extension() != Some(OsStr::new("lock")) => {
                    bytes += entry.metadata().map_or(0, |meta| meta.len());
                    files.push((entry.path(), target));
                }
                // A link in there could lead anywhere, and Git makes none.
                _ => {}
            }
        }
    }
    if bytes > LARGE_REPOSITORY && !can_share(from, to) {
        return Err(format!("is too large to copy here, {} MB", bytes >> 20));
    }
    let copied = in_threads(files.len(), |at| {
        let (from, to) = &files[at];
        match copy_file(from, to) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(StoreError::io(from)(error)),
            _ => Ok(()),
        }
    });
    copied.map_err(|error| format!("can't be copied: {error}"))
}

/// Whether Git in a copy of this folder would work in the copy. Git itself reads its settings,
/// which can be written in many ways.
fn stays_inside(repository: &Path) -> std::result::Result<(), String> {
    if fs::symlink_metadata(repository.join("commondir")).is_ok() {
        return Err("belongs to a repository outside the project".into());
    }
    for name in ["config", "config.worktree"] {
        let file = repository.join(name);
        if fs::symlink_metadata(&file).is_err_and(|error| error.kind() == io::ErrorKind::NotFound) {
            continue;
        }
        let ask = ["config", "--file", name, "--no-includes", "--name-only", "--null", "--list"];
        let names = blinkcode_config::git::run(repository, &ask, &[], None)?;
        for name in String::from_utf8_lossy(&names).to_lowercase().split('\0') {
            if name == "core.worktree" {
                return Err("names a folder of its own to work in".into());
            }
            // What stands in the other file can name one as well, also only under a condition.
            if name.starts_with("include.") || name.starts_with("includeif.") {
                return Err("has settings in another file".into());
            }
        }
    }
    Ok(())
}

fn can_share(from: &Path, to: &Path) -> bool {
    let test = to.join("blinkcode-test");
    let shares = place::open_inside(&from.join("HEAD")).and_then(|(file, _)| place::clone_file(&file, &test));
    let _ = fs::remove_file(test);
    shares.is_ok()
}

/// Does something for each number below `count`, with all processors, until one fails.
fn in_threads(count: usize, run: impl Fn(usize) -> Result<()> + Sync) -> Result<()> {
    let next = AtomicUsize::new(0);
    let work = || {
        loop {
            let at = next.fetch_add(1, Relaxed);
            if at >= count {
                return Ok(());
            }
            run(at)?;
        }
    };
    std::thread::scope(|scope| {
        let running: Vec<_> = (0..threads().min(count)).map(|_| scope.spawn(work)).collect();
        let ended = |thread: std::thread::ScopedJoinHandle<'_, Result<()>>| {
            thread.join().unwrap_or_else(|_| Err(StoreError::Changes("copying stopped".into())))
        };
        running.into_iter().map(ended).collect::<Vec<_>>().into_iter().collect()
    })
}
