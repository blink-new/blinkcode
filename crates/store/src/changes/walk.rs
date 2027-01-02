//! Looking at every file of the project, fast, by one rule for what undo covers.
//!
//! The rule: everything, except
//! * version control's own folders (`.git`),
//! * folders that can be made again and are large: named by an ignore file, marked as a
//!   cache, or called like a dependency folder, and above a size,
//! * what the person excludes.
//!
//! Ignored files and small ignored folders are covered: `.env` is what hurts most.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread::available_parallelism,
    time::SystemTime,
};

use blinkcode_protocol::away;
use ignore::{
    Match,
    gitignore::{Gitignore, GitignoreBuilder},
};

use super::{
    ChangeLimits, UncoveredReason,
    place::{Kind, Stamp, Stat, is_only_online, is_temporary, kind_of, read_some, stat_of},
};

#[derive(Debug, Clone)]
pub(crate) struct Found {
    pub path: PathBuf,
    pub kind: Kind,
    pub stat: Stat,
    pub stamp: Stamp,
}

#[derive(Debug, Default)]
pub(crate) struct Walked {
    pub found: Vec<Found>,
    pub left_out: Vec<(PathBuf, UncoveredReason)>,
    /// When each folder was looked at, in nanoseconds since 1970. What is in it was looked at later.
    pub seen: Vec<(PathBuf, i64)>,
    /// Folders among them that aren't there: gone since, or only standing in for something.
    not_there: HashSet<PathBuf>,
}

const VERSION_CONTROL: [&str; 4] = [".git", ".hg", ".svn", ".jj"];
/// Folders that are made again from a list, also where no ignore file names them.
const DEPENDENCIES: [&str; 6] = ["node_modules", ".venv", "__pycache__", ".gradle", ".tox", ".terraform"];
const CACHE_MARK: &str = "CACHEDIR.TAG";
/// No file that only stands in for something is larger.
const SMALL: u64 = 64;

/// The ignore files that apply to a folder, the nearest first.
struct Ignored {
    here: Gitignore,
    above: Option<Arc<Self>>,
}

impl Ignored {
    fn folder(&self, path: &Path) -> bool {
        self.matches(path, true)
    }

    fn matches(&self, path: &Path, is_folder: bool) -> bool {
        let mut at = Some(self);
        while let Some(level) = at {
            match level.here.matched(path, is_folder) {
                Match::Ignore(_) => return true,
                Match::Whitelist(_) => return false,
                Match::None => at = level.above.as_deref(),
            }
        }
        false
    }
}

struct Walk<'a> {
    limits: &'a ChangeLimits,
    include: Gitignore,
    exclude: Gitignore,
    /// Folders that were too large before. Finding that out again takes as long as the size.
    known_large: &'a HashSet<PathBuf>,
    now: SystemTime,
    count: AtomicUsize,
}

struct Job {
    path: PathBuf,
    ignored: Arc<Ignored>,
}

pub(crate) fn walk(roots: &[PathBuf], limits: &ChangeLimits, known_large: &HashSet<PathBuf>) -> Walked {
    let patterns = |patterns: &[String]| {
        let mut builder = GitignoreBuilder::new(roots.first().map_or(Path::new("/"), PathBuf::as_path));
        for pattern in patterns {
            // A wrong pattern is reported where settings are read.
            let _ = builder.add_line(None, pattern);
        }
        builder.build().unwrap_or_else(|_| Gitignore::empty())
    };
    let walk = Walk {
        limits,
        include: patterns(&limits.include),
        exclude: patterns(&limits.exclude),
        known_large,
        now: SystemTime::now(),
        count: AtomicUsize::new(0),
    };
    let jobs: Vec<Job> = roots
        .iter()
        .enumerate()
        .filter(|(i, root)| {
            !roots.iter().enumerate().any(|(j, other)| {
                // From the other one nobody gets there when a folder of our own lies between them.
                let is_shut = limits.own.iter().any(|own| root.starts_with(own) && own.starts_with(other));
                j != *i
                    && root.starts_with(other)
                    && (*root != other || j < *i)
                    && (*root == other || !is_shut)
            })
        })
        .map(|(_, root)| Job { path: root.clone(), ignored: ignore_files(root, above(root)) })
        .collect();
    // The top folders themselves, whose mode and existence count as well.
    let top = jobs.iter().filter_map(|job| {
        let meta = fs::symlink_metadata(&job.path).ok()?;
        Some(walk.found(job.path.clone(), kind_of(&meta), &meta))
    });
    let top: Vec<Found> = top.collect();
    let mut walked = walk.run(jobs);
    walked.found.extend(top);
    walked
}

/// Whether an ignore file of the project names this file or a folder it is in.
pub(super) fn is_ignored(root: &Path, path: &Path) -> bool {
    Ignores::new(root).name(path)
}

/// The same for many files, reading each ignore file once.
pub(super) struct Ignores {
    root: PathBuf,
    /// The rules in each folder, and whether the folder itself is ignored.
    folders: HashMap<PathBuf, (Arc<Ignored>, bool)>,
}

impl Ignores {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_owned(), folders: HashMap::new() }
    }

    pub fn name(&mut self, path: &Path) -> bool {
        if path == self.root || !path.starts_with(&self.root) {
            return false;
        }
        let Some((rules, is_inside)) = path.parent().map(|folder| self.rules_in(folder)) else {
            return false;
        };
        is_inside || rules.matches(path, false)
    }

    fn rules_in(&mut self, folder: &Path) -> (Arc<Ignored>, bool) {
        if let Some(known) = self.folders.get(folder) {
            return known.clone();
        }
        let found = match folder.parent().filter(|_| folder != self.root) {
            None => (ignore_files(folder, above(folder)), false),
            Some(parent) => {
                let (rules, is_inside) = self.rules_in(parent);
                if is_inside || rules.folder(folder) {
                    (rules, true)
                } else {
                    (ignore_files(folder, Some(rules)), false)
                }
            }
        };
        self.folders.insert(folder.to_owned(), found.clone());
        found
    }
}

/// Whether it lies in a folder that is made again from a list.
pub(super) fn can_be_made_again(root: &Path, path: &Path) -> bool {
    let inside = path.strip_prefix(root).unwrap_or(path);
    inside.iter().any(|part| DEPENDENCIES.iter().any(|name| part == *name))
}

/// The ignore files of the repository around a folder that is only a part of it.
fn above(root: &Path) -> Option<Arc<Ignored>> {
    let outside: Vec<&Path> = root.ancestors().skip(1).collect();
    let top = outside.iter().position(|folder| folder.join(".git").exists())?;
    if root.join(".git").exists() {
        return None;
    }
    outside[..=top].iter().rev().fold(None, |above, folder| Some(ignore_files(folder, above)))
}

/// Longer lists of what to ignore are nobody's.
const LONGEST_LIST: u64 = 1 << 20;

fn ignore_files(folder: &Path, above: Option<Arc<Ignored>>) -> Arc<Ignored> {
    let mut builder = GitignoreBuilder::new(folder);
    let mut any = false;
    for name in [".gitignore", ".git/info/exclude"] {
        let path = folder.join(name);
        // Nobody goes to another computer for a list.
        if path.is_symlink() && away(&path).is_some() {
            continue;
        }
        // Never wait for a pipe that somebody put there.
        let Some(text) =
            read_some(&path, LONGEST_LIST).ok().filter(|text| (text.len() as u64) < LONGEST_LIST)
        else {
            continue;
        };
        for line in String::from_utf8_lossy(&text).trim_start_matches('\u{feff}').lines() {
            // A line that makes no sense is passed over, as Git does.
            any |= builder.add_line(Some(path.clone()), line).is_ok();
        }
    }
    match (any, above) {
        (false, Some(above)) => above,
        (_, above) => {
            Arc::new(Ignored { here: builder.build().unwrap_or_else(|_| Gitignore::empty()), above })
        }
    }
}

/// Work that threads take from and add to, until all of them are idle.
struct Queue {
    jobs: Mutex<(Vec<Job>, usize)>,
    more: Condvar,
}

impl Queue {
    fn next(&self) -> Option<Job> {
        let mut state = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(job) = state.0.pop() {
                state.1 += 1;
                return Some(job);
            }
            if state.1 == 0 {
                self.more.notify_all();
                return None;
            }
            state = self.more.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn done(&self, new: Vec<Job>) {
        let mut state = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
        state.1 -= 1;
        let wake = !new.is_empty() || state.1 == 0;
        state.0.extend(new);
        if wake {
            self.more.notify_all();
        }
    }
}

pub(crate) fn now() -> i64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
}

pub(crate) fn threads() -> usize {
    available_parallelism().map_or(2, |n| n.get()).clamp(1, 8)
}

impl Walk<'_> {
    fn run(&self, jobs: Vec<Job>) -> Walked {
        let queue = Queue { jobs: Mutex::new((jobs, 0)), more: Condvar::new() };
        let all = Mutex::new(Walked::default());
        std::thread::scope(|scope| {
            for _ in 0..threads() {
                scope.spawn(|| {
                    let mut mine = Walked::default();
                    while let Some(job) = queue.next() {
                        let mut new = Vec::new();
                        self.folder(&job, &mut mine, &mut new);
                        queue.done(new);
                    }
                    let mut all = all.lock().unwrap_or_else(PoisonError::into_inner);
                    all.found.append(&mut mine.found);
                    all.left_out.append(&mut mine.left_out);
                    all.seen.append(&mut mine.seen);
                    all.not_there.extend(mine.not_there);
                });
            }
        });
        let mut all = all.into_inner().unwrap_or_else(PoisonError::into_inner);
        if !all.not_there.is_empty() {
            all.found.retain(|found| !all.not_there.contains(&found.path));
        }
        all
    }

    fn folder(&self, job: &Job, out: &mut Walked, new: &mut Vec<Job>) {
        out.seen.push((job.path.clone(), now()));
        let entries = match fs::read_dir(&job.path) {
            Ok(entries) => entries,
            // Deleted meanwhile is not the same as closed to us.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                out.not_there.insert(job.path.clone());
                return;
            }
            Err(_) => return out.left_out.push((job.path.clone(), UncoveredReason::Unreadable)),
        };
        let mut is_empty = true;
        for entry in entries.flatten() {
            is_empty = false;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Ok(meta) = entry.metadata() else { continue };
            let kind = kind_of(&meta);
            if kind == Kind::Other || (kind == Kind::File && is_temporary(&name)) {
                continue;
            }
            let path = entry.path();
            if self.limits.own.contains(&path) {
                continue;
            }
            if self.exclude.matched(&path, kind == Kind::Folder).is_ignore() {
                out.left_out.push((path, UncoveredReason::Excluded));
                continue;
            }
            if self.count.fetch_add(1, Ordering::Relaxed) >= self.limits.command_files {
                out.left_out.push((job.path.clone(), UncoveredReason::TooManyFiles));
                return;
            }
            // Saving it would fetch it, and with it perhaps the whole cloud folder.
            if is_only_online(&meta) {
                out.left_out.push((path, UncoveredReason::OnlyOnline));
                continue;
            }
            if kind != Kind::Folder {
                if !self.is_stand_in(&path, kind, &meta) {
                    out.found.push(self.found(path, kind, &meta));
                }
                continue;
            }
            if VERSION_CONTROL.contains(&name.as_ref()) {
                if self.is_stand_in(&path, kind, &meta) {
                    continue;
                }
                out.left_out.push((path, UncoveredReason::VersionControl));
                continue;
            }
            let wanted = self.include.matched(&path, true).is_ignore();
            let can_be_made_again = !wanted
                && (DEPENDENCIES.contains(&name.as_ref())
                    || job.ignored.folder(&path)
                    || path.join(CACHE_MARK).is_file());
            if !can_be_made_again {
                let ignored = ignore_files(&path, Some(Arc::clone(&job.ignored)));
                out.found.push(self.found(path.clone(), kind, &meta));
                new.push(Job { path, ignored });
                continue;
            }
            match (!self.known_large.contains(&path)).then(|| self.small(&path)).flatten() {
                Some(inside) if inside.is_empty() && self.is_stand_in(&path, kind, &meta) => {}
                Some(inside) => {
                    self.count.fetch_add(inside.len(), Ordering::Relaxed);
                    out.found.push(self.found(path, kind, &meta));
                    out.found.extend(inside);
                }
                None => out.left_out.push((path, UncoveredReason::Ignored)),
            }
        }
        // Asked here, where it is known to be empty, and not of every folder.
        if is_empty && (self.limits.stands_in)(&job.path) {
            out.not_there.insert(job.path.clone());
        }
    }

    /// Also for one that is gone already: it was there for a moment only.
    fn is_stand_in(&self, path: &Path, kind: Kind, meta: &fs::Metadata) -> bool {
        (kind == Kind::Folder || kind == Kind::File && meta.len() <= SMALL)
            && ((self.limits.stands_in)(path) || path.symlink_metadata().is_err())
    }

    fn found(&self, path: PathBuf, kind: Kind, meta: &fs::Metadata) -> Found {
        Found { path, kind, stat: stat_of(meta).unless_fresh(self.now), stamp: Stamp::of(meta) }
    }

    /// Everything in a folder, or `None` as soon as it is more than the limit.
    fn small(&self, folder: &Path) -> Option<Vec<Found>> {
        let mut out = Vec::new();
        let mut bytes = 0;
        let mut open = vec![folder.to_path_buf()];
        while let Some(folder) = open.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let Ok(meta) = entry.metadata() else { continue };
                let kind = kind_of(&meta);
                if kind == Kind::Other || self.limits.own.contains(&entry.path()) {
                    continue;
                }
                if kind == Kind::Folder {
                    open.push(entry.path());
                } else {
                    bytes += meta.len();
                }
                out.push(self.found(entry.path(), kind, &meta));
                if out.len() > self.limits.folder_files || bytes > self.limits.folder_bytes {
                    return None;
                }
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, bytes: usize) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![b'x'; bytes]).unwrap();
    }

    fn look(root: &Path, limits: &ChangeLimits) -> (Vec<String>, Vec<(String, UncoveredReason)>) {
        let walked = walk(&[root.to_path_buf()], limits, &HashSet::new());
        let name = |p: &Path| p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let mut found: Vec<_> =
            walked.found.iter().filter(|f| f.kind != Kind::Folder).map(|f| name(&f.path)).collect();
        let mut left_out: Vec<_> = walked.left_out.iter().map(|(p, r)| (name(p), *r)).collect();
        found.sort();
        left_out.sort_by(|a, b| a.0.cmp(&b.0));
        (found, left_out)
    }

    /// What only stands in for something isn't there, wherever it lies. The same name with something in it is.
    #[test]
    fn what_only_stands_in_is_not_there() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, ".gitignore", 0);
        fs::write(root.join(".gitignore"), "ignored/\n").unwrap();
        for folder in [".agents", "ignored", "sub/.agents", "sub/.git", "empty"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        write(root, "used/.agents/notes", 5);
        write(root, ".mcp.json", 0);
        write(root, "other.json", 0);
        let stands_in = |path: &Path| {
            let says_nothing = fs::read(path).map_or_else(
                |_| fs::read_dir(path).is_ok_and(|mut inside| inside.next().is_none()),
                |text| text.is_empty(),
            );
            says_nothing && !["empty", "other.json"].iter().any(|name| path.ends_with(name))
        };
        let limits = ChangeLimits { stands_in, ..ChangeLimits::default() };
        let walked = walk(&[root.to_path_buf()], &limits, &HashSet::new());
        assert!(walked.left_out.is_empty(), "{:?}", walked.left_out);
        let found = walked.found.iter().map(|found| found.path.strip_prefix(root).unwrap().to_path_buf());
        let mut found: Vec<PathBuf> = found.collect();
        found.sort();
        let wanted =
            ["", ".gitignore", "empty", "other.json", "sub", "used", "used/.agents", "used/.agents/notes"];
        assert_eq!(found, wanted.map(PathBuf::from));
    }

    /// STATE-073, STATE-074, STATE-087, STATE-093: the rule, piece by piece.
    #[test]
    fn small_ignored_things_are_covered_and_large_folders_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, ".gitignore", 0);
        fs::write(root.join(".gitignore"), "/target\n.env*\n*.log\nsecrets/\ndist\n!keep/dist\n").unwrap();
        write(root, "src/main.rs", 5);
        write(root, ".env", 5);
        write(root, "deep/er/.env.local", 5);
        write(root, "a.log", 5);
        write(root, "secrets/key", 5);
        write(root, "keep/dist/x", 5);
        for i in 0..30 {
            write(root, &format!("target/debug/{i}"), 5);
            write(root, &format!("web/node_modules/p{i}/index.js"), 5);
            write(root, &format!("cache/{i}"), 5);
        }
        write(root, "cache/CACHEDIR.TAG", 5);
        write(root, "dist/big", 5000);
        write(root, ".git/HEAD", 5);
        write(root, "sub/.git/HEAD", 5);
        write(root, "sub/lib.rs", 5);
        let limits = ChangeLimits { folder_files: 20, folder_bytes: 1000, ..ChangeLimits::default() };
        let (found, left_out) = look(root, &limits);
        assert_eq!(
            found,
            [
                ".env",
                ".gitignore",
                "a.log",
                "deep/er/.env.local",
                "keep/dist/x",
                "secrets/key",
                "src/main.rs",
                "sub/lib.rs"
            ]
        );
        use UncoveredReason::{Excluded, Ignored, VersionControl};
        let named = |list: &[(&str, UncoveredReason)]| {
            list.iter().map(|(p, r)| ((*p).to_owned(), *r)).collect::<Vec<_>>()
        };
        assert_eq!(
            left_out,
            named(&[
                (".git", VersionControl),
                ("cache", Ignored),
                ("dist", Ignored),
                ("sub/.git", VersionControl),
                ("target", Ignored),
                ("web/node_modules", Ignored),
            ])
        );
        let limits = ChangeLimits { include: vec!["dist".into()], exclude: vec!["*.log".into()], ..limits };
        let (found, left_out) = look(root, &limits);
        assert!(found.contains(&"dist/big".into()) && !found.contains(&"a.log".into()));
        assert!(left_out.contains(&("a.log".into(), Excluded)));
    }

    /// STATE-078, STATE-179: more files than the limit end the search, not the program.
    #[test]
    fn too_many_files_are_said_to_be_too_many() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..200 {
            write(dir.path(), &format!("d{}/{i}", i % 7), 1);
        }
        let limits = ChangeLimits { command_files: 50, ..ChangeLimits::default() };
        let (found, left_out) = look(dir.path(), &limits);
        assert!(found.len() <= 50);
        assert!(left_out.iter().any(|(_, reason)| *reason == UncoveredReason::TooManyFiles));
    }

    /// STATE-102, STATE-103, STATE-108: pipes are passed by, and links are not followed.
    #[cfg(unix)]
    #[test]
    fn pipes_and_link_loops_do_not_hold_it_up() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::process::Command::new("mkfifo").arg(root.join(".gitignore")).status().unwrap();
        std::os::unix::fs::symlink("b", root.join("a")).unwrap();
        std::os::unix::fs::symlink("a", root.join("b")).unwrap();
        std::os::unix::fs::symlink("..", root.join("up")).unwrap();
        assert_eq!(look(root, &ChangeLimits::default()).0, ["a", "b", "up"]);
    }
}
