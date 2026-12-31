//! Goes through the folders of a project before every command, and reads only those that changed.
//!
//! A folder's time of change moves whenever a name in it comes, goes or is replaced. On Unix no
//! program can set it back. So a file that appears between two commands is always seen.

use std::{
    collections::{HashMap, VecDeque},
    fs::{self, Metadata},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// What builds make comes last: there is a lot of it, and little that a person wrote.
const MADE: [&str; 9] = ["target", "dist", "build", "out", "vendor", "venv", ".venv", ".next", "__pycache__"];
/// Clocks of file systems tick slowly, down to once in two seconds. Two changes within a tick look
/// like one, so a folder that has just changed is read again the next time.
const TICK: Duration = Duration::from_secs(3);

/// How far a walk goes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Most {
    pub folders: usize,
    pub names: usize,
}

/// Which files are looked for. The answer must not change from one walk to the next.
pub(crate) trait Wanted {
    /// By the name alone, because nearly every file fails there.
    fn may_be(&self, name: &str) -> bool;
    fn is(&self, path: &Path) -> bool;
}

#[derive(Debug, Default)]
pub(crate) struct Folders(HashMap<PathBuf, Folder>);

/// What was in a folder when it was read.
#[derive(Debug)]
struct Folder {
    /// `None`: read it again.
    mark: Option<Mark>,
    names: usize,
    found: Vec<PathBuf>,
    inside: Vec<PathBuf>,
    made: Vec<PathBuf>,
}

/// When a folder changed, and which one it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mark {
    changed: SystemTime,
    file: (u64, u64),
}

impl Mark {
    #[cfg(unix)]
    fn of(about: &Metadata) -> Option<Self> {
        use std::os::unix::fs::MetadataExt as _;
        let seconds = Duration::from_secs(u64::try_from(about.ctime()).ok()?);
        let changed = UNIX_EPOCH + seconds + Duration::from_nanos(u64::try_from(about.ctime_nsec()).ok()?);
        Some(Self { changed, file: (about.dev(), about.ino()) })
    }

    #[cfg(not(unix))]
    fn of(about: &Metadata) -> Option<Self> {
        let changed = about.modified().ok().filter(|time| *time > UNIX_EPOCH)?;
        Some(Self { changed, file: (0, 0) })
    }

    fn is_settled(&self) -> bool {
        self.changed.elapsed().is_ok_and(|age| age > TICK)
    }
}

impl Folders {
    /// What is `wanted` below these folders, the nearest first, without going into what is found.
    /// The second value is the first folder that wasn't looked through, when there are too many.
    pub(crate) fn walk(
        &mut self,
        tops: &[PathBuf],
        most: Most,
        wanted: &impl Wanted,
    ) -> (Vec<PathBuf>, Option<PathBuf>) {
        let mut next: VecDeque<PathBuf> = tops.iter().cloned().collect();
        let mut made = VecDeque::new();
        let mut found = Vec::new();
        let (mut folders, mut names) = (0, 0);
        while let Some(path) = next.pop_front().or_else(|| made.pop_front()) {
            // One that can't be opened is shut for a program too.
            let Ok(about) = fs::metadata(&path) else { continue };
            let mark = Mark::of(&about);
            let is_known =
                self.0.get(&path).is_some_and(|folder| folder.mark.is_some() && folder.mark == mark);
            if !is_known {
                let Some(folder) = Folder::read(&path, mark, most.names - names, wanted) else {
                    return (found, Some(path));
                };
                self.0.insert(path.clone(), folder);
            }
            let Some(folder) = self.0.get(&path) else { continue };
            folders += 1;
            names += folder.names;
            if folders > most.folders || names > most.names {
                return (found, Some(path));
            }
            found.extend(folder.found.iter().cloned());
            next.extend(folder.inside.iter().cloned());
            made.extend(folder.made.iter().cloned());
        }
        (found, None)
    }
}

impl Folder {
    /// `None` when it holds more than `most` names.
    fn read(path: &Path, mark: Option<Mark>, most: usize, wanted: &impl Wanted) -> Option<Self> {
        let mark = mark.filter(Mark::is_settled);
        let mut folder = Self { mark, names: 0, found: Vec::new(), inside: Vec::new(), made: Vec::new() };
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            folder.names += 1;
            if folder.names > most {
                return None;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if wanted.may_be(&name) && wanted.is(&entry.path()) {
                folder.found.push(entry.path());
            } else if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                match &*name {
                    ".git" | "node_modules" => {}
                    name if MADE.contains(&name) => folder.made.push(entry.path()),
                    _ => folder.inside.push(entry.path()),
                }
            }
        }
        Some(folder)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// Files called `.env`, and how many names were looked at.
    #[derive(Default)]
    struct Env(Cell<usize>);

    impl Wanted for Env {
        fn may_be(&self, name: &str) -> bool {
            self.0.set(self.0.get() + 1);
            name == ".env"
        }

        fn is(&self, path: &Path) -> bool {
            path.is_file()
        }
    }

    fn write(top: &Path, files: &[&str]) {
        for file in files {
            let path = top.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
    }

    const ALL: Most = Most { folders: 100, names: 1_000 };

    #[test]
    fn the_nearest_come_first_and_the_end_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path().to_path_buf();
        write(
            &top,
            &["a/.env", "a/b/c/.env", "target/.env", "node_modules/x/.env", ".git/.env", "a/n1", "a/n2"],
        );
        let walked = |most| Folders::default().walk(std::slice::from_ref(&top), most, &Env::default());
        let all = ["a/.env", "a/b/c/.env", "target/.env"].map(|file| top.join(file));
        assert_eq!(walked(ALL), (all.to_vec(), None));
        // Four at the top, four in `a`, one in `a/b` and one in `a/b/c`: `target` comes last.
        assert_eq!(walked(Most { names: 10, ..ALL }), (all[..2].to_vec(), Some(top.join("target"))));
        assert_eq!(walked(Most { names: 4, ..ALL }), (Vec::new(), Some(top.join("a"))));
        assert_eq!(walked(Most { folders: 2, ..ALL }), (all[..1].to_vec(), Some(top.join("a/b"))));
    }

    /// Makes a folder look as if it had not changed for a while.
    fn settle(folders: &mut Folders) {
        for (path, folder) in &mut folders.0 {
            folder.mark = fs::metadata(path).ok().as_ref().and_then(Mark::of);
        }
    }

    #[test]
    fn what_did_not_change_is_not_read_again_and_what_did_is_seen_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path().to_path_buf();
        write(&top, &["a/x", "a/b/y", "c/z"]);
        let mut folders = Folders::default();
        let env = Env::default();
        let walked = |folders: &mut Folders| {
            env.0.set(0);
            let (found, unseen) = folders.walk(std::slice::from_ref(&top), ALL, &env);
            assert_eq!(unseen, None);
            (found, env.0.get())
        };
        assert_eq!(walked(&mut folders), (Vec::new(), 6));
        assert_eq!(walked(&mut folders), (Vec::new(), 6), "it has just changed, so it is read again");
        settle(&mut folders);
        assert_eq!(walked(&mut folders), (Vec::new(), 0));

        // The clock of the file system has to move on before the next change.
        std::thread::sleep(Duration::from_millis(50));
        write(&top, &["a/b/.env"]);
        assert_eq!(walked(&mut folders), (vec![top.join("a/b/.env")], 2));
        settle(&mut folders);
        assert_eq!(walked(&mut folders), (vec![top.join("a/b/.env")], 0));

        std::thread::sleep(Duration::from_millis(50));
        fs::rename(top.join("a/b"), top.join("c/b")).unwrap();
        assert_eq!(walked(&mut folders).0, [top.join("c/b/.env")]);
        settle(&mut folders);
        std::thread::sleep(Duration::from_millis(50));
        fs::remove_file(top.join("c/b/.env")).unwrap();
        assert_eq!(walked(&mut folders).0, Vec::<PathBuf>::new());
    }
}
