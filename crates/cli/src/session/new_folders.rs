//! Folders that the agent has made in a session that began where commands write only after a yes, such as the
//! home folder. Whoever says "build me a website" there means that the agent works in the folder it makes. So its
//! commands may write there from then on. Nothing else changes: the folder isn't trusted, and the sandbox stays.
//!
//! One counts only when it wasn't there before a call and is there after it, and only as long as it is still that
//! same folder. The list is part of the session's own record, which no command and no tool can write.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
use blinkcode_config::OnDisk;
use blinkcode_protocol::away;
use blinkcode_store::{MadeFolder, SessionWriter};

#[cfg(unix)]
use super::wide;

/// The clock of a disk goes in steps, so a new folder can look a little older than the call that made it.
const STEP: Duration = Duration::from_secs(1);

pub struct NewFolders {
    #[cfg_attr(not(unix), allow(dead_code, reason = "none counts there"))]
    homes: Vec<PathBuf>,
    /// Where the person's shell looks for programs, as it was when the session began. Some of these don't exist
    /// yet, such as `~/go/bin`.
    #[cfg_attr(not(unix), allow(dead_code, reason = "none counts there"))]
    programs: Vec<PathBuf>,
    record: Option<SessionWriter>,
    ours: Mutex<Vec<MadeFolder>>,
}

/// What there was when a call began.
pub struct Before {
    began: SystemTime,
    /// Places that the call names and that weren't there: of each the outermost.
    missing: Vec<PathBuf>,
    /// The folders it runs in, with all that was in them.
    folders: Vec<(PathBuf, HashSet<OsString>)>,
    /// The call in its own words. A folder that they don't name could be anybody's.
    words: String,
}

impl NewFolders {
    /// `path`: the `PATH` of the program.
    pub fn new(homes: Vec<PathBuf>, path: &OsStr, record: Option<&SessionWriter>) -> Self {
        let ours = record.map(SessionWriter::made_folders).unwrap_or_default();
        let named = std::env::split_paths(path).filter(|folder| folder.is_absolute());
        let programs = named.flat_map(|folder| [real_as_far_as_it_is(&folder), folder]).collect();
        Self { homes, programs, record: record.cloned(), ours: Mutex::new(ours) }
    }

    fn ours(&self) -> MutexGuard<'_, Vec<MadeFolder>> {
        self.ours.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Those that are at this moment what they were when we saw them come.
    pub fn now(&self) -> Vec<PathBuf> {
        let ours = self.ours();
        let is_the_same = |folder: &&MadeFolder| self.look(&folder.path).as_ref() == Some(*folder);
        ours.iter().filter(is_the_same).map(|folder| folder.path.clone()).collect()
    }

    pub fn before(&self, named: Vec<PathBuf>, folders: Vec<PathBuf>, words: String) -> Before {
        // One on another computer never becomes the agent's own, so nobody has to look at it.
        let is_here = |place: &PathBuf| away(place).is_none();
        let is_missing = |place: &&Path| place.symlink_metadata().is_err();
        let outermost = |place: PathBuf| {
            let missing = place.ancestors().take_while(is_missing).last()?;
            Some(missing.parent()?.canonicalize().ok()?.join(missing.file_name()?))
        };
        let names = |folder: PathBuf| {
            let entries = fs::read_dir(&folder).ok()?;
            Some((folder, entries.flatten().map(|entry| entry.file_name()).collect()))
        };
        Before {
            began: SystemTime::now(),
            missing: named.into_iter().filter(is_here).filter_map(outermost).collect(),
            folders: folders.into_iter().filter(is_here).filter_map(names).collect(),
            words,
        }
    }

    pub fn after(&self, before: &Before) {
        // As a word of its own: `git clone https://code.example/a/site.git` makes `site`.
        let is_in_a_name = |letter: char| letter.is_alphanumeric() || matches!(letter, '.' | '_' | '-');
        let words: HashSet<&str> = before.words.split(|letter| !is_in_a_name(letter)).collect();
        let is_named = |name: &OsString| {
            let is_word = |name: &str| words.contains(name) || words.contains(&*format!("{name}.git"));
            name.to_str().is_some_and(is_word)
        };
        let new_in = |(folder, names): &(PathBuf, HashSet<OsString>)| -> Vec<PathBuf> {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.file_name());
            entries
                .filter(|name| !names.contains(name) && is_named(name))
                .map(|name| folder.join(name))
                .collect()
        };
        let places: HashSet<PathBuf> =
            before.missing.iter().cloned().chain(before.folders.iter().flat_map(new_in)).collect();
        for folder in places.iter().filter_map(|place| self.look(place)) {
            // One that was only moved here is older than the call.
            let born = UNIX_EPOCH + Duration::from_nanos(folder.born);
            let mut ours = self.ours();
            if born + STEP < before.began || ours.contains(&folder) {
                continue;
            }
            if let Some(record) = &self.record {
                // Without it the folder is asked about again when the session goes on later.
                let _ = record.add_made_folder(folder.clone());
            }
            ours.retain(|other| other.path != folder.path);
            ours.push(folder);
        }
    }

    /// The folder itself, if it is one of the person's and could be a project.
    #[cfg(unix)]
    fn look(&self, place: &Path) -> Option<MadeFolder> {
        let about = OnDisk::at(place).ok().filter(|about| about.is_folder)?;
        let is_real = place.canonicalize().is_ok_and(|real| real == place);
        if !is_real || !wide::may_be_a_new_project(place, &self.homes, &self.programs) {
            return None;
        }
        // Where the disk doesn't keep that, nobody can tell it from a later one, and it stays closed.
        let born = about.born?.duration_since(UNIX_EPOCH).ok()?;
        let born = u64::try_from(born.as_nanos()).ok()?;
        Some(MadeFolder { path: place.to_owned(), device: about.device, number: about.number, born })
    }

    /// Nothing confines a command there, so each is a question anyway.
    #[cfg(not(unix))]
    fn look(&self, _: &Path) -> Option<MadeFolder> {
        None
    }
}

/// The path without links. What isn't there yet keeps its names.
fn real_as_far_as_it_is(path: &Path) -> PathBuf {
    let there = path.ancestors().find_map(|part| Some((part, part.canonicalize().ok()?)));
    there.map_or_else(
        || path.to_owned(),
        |(part, real)| path.strip_prefix(part).map_or_else(|_| real.clone(), |rest| real.join(rest)),
    )
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    struct Home {
        _folder: tempfile::TempDir,
        path: PathBuf,
        new: NewFolders,
    }

    impl Home {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().canonicalize().unwrap();
            // The first of them isn't there yet, and the second leads to a folder of another name.
            fs::create_dir(path.join("tools")).unwrap();
            std::os::unix::fs::symlink(path.join("tools"), path.join("led")).unwrap();
            let programs = ["go/bin", "led/new/bin", "opt"].map(|name| path.join(name));
            let search =
                std::env::join_paths(programs.iter().map(PathBuf::as_path).chain([Path::new(".")])).unwrap();
            let new = NewFolders::new(vec![path.clone()], &search, None);
            Self { _folder: folder, path, new }
        }

        fn at(&self, name: &str) -> PathBuf {
            self.path.join(name)
        }

        /// A call that names these places and runs in the home folder, and what it does.
        fn call(&self, named: &[&str], words: &str, does: impl FnOnce()) {
            let named = named.iter().map(|name| self.at(name)).collect();
            let before = self.new.before(named, vec![self.path.clone()], words.into());
            does();
            self.new.after(&before);
        }

        fn open(&self) -> Vec<String> {
            let inside = |path: PathBuf| path.strip_prefix(&self.path).unwrap().display().to_string();
            let mut open: Vec<_> = self.new.now().into_iter().map(inside).collect();
            open.sort();
            open
        }
    }

    #[test]
    fn only_a_folder_that_we_saw_come_counts() {
        let home = Home::new();
        let make = |name: &str| fs::create_dir_all(home.at(name)).unwrap();
        make("old");
        home.call(&["old/x", "site/a/b", "notes.txt"], "mkdir -p old/x site/a/b", || {
            ["site/a/b", "unnamed"].into_iter().for_each(make);
            fs::write(home.at("notes.txt"), "").unwrap();
            fs::write(home.at("old/file"), "").unwrap();
        });
        assert_eq!(home.open(), ["site"], "the outermost, and none that was there");
        // The line names it, and only the disk says where it came.
        home.call(&[], "npm create vite my-app", || {
            ["my-app", "app", "somebody-elses"].into_iter().for_each(make);
        });
        assert_eq!(home.open(), ["my-app", "site"], "`app` is only a piece of a word");
        home.call(&[], "git clone https://code.example/a/tool.git", || make("tool"));
        assert_eq!(home.open(), ["my-app", "site", "tool"]);
        fs::remove_dir(home.at("tool")).unwrap();
        std::thread::sleep(STEP + Duration::from_millis(100));
        home.call(&["moved"], "mv old moved", || fs::rename(home.at("old"), home.at("moved")).unwrap());
        assert_eq!(home.open(), ["my-app", "site"], "one that was moved is older");
        home.call(&["link"], "ln -s site link", || {
            std::os::unix::fs::symlink(home.at("site"), home.at("link")).unwrap();
        });
        assert_eq!(home.open(), ["my-app", "site"]);
    }

    /// The person's own shell would run what a command puts there, tomorrow and outside of everything.
    #[test]
    fn none_counts_that_has_to_do_with_the_path() {
        let home = Home::new();
        for place in ["go", "Go/bin", "tools/new", "opt", "opt/x", "go-site", "tools/newer"] {
            home.call(&[place], place, || drop(fs::create_dir_all(home.at(place))));
        }
        assert_eq!(home.open(), ["go-site", "tools/newer"]);
    }

    #[test]
    fn it_ends_with_the_folder() {
        let home = Home::new();
        let make = || fs::create_dir(home.at("site")).unwrap();
        home.call(&["site"], "mkdir site", make);
        assert_eq!(home.open(), ["site"]);
        fs::rename(home.at("site"), home.at("elsewhere")).unwrap();
        assert_eq!(home.open(), [""; 0], "moved");
        std::os::unix::fs::symlink(home.at("elsewhere"), home.at("site")).unwrap();
        assert_eq!(home.open(), [""; 0], "a link in its place");
        fs::remove_file(home.at("site")).unwrap();
        make();
        assert_eq!(home.open(), [""; 0], "another one of the same name");
        fs::remove_dir(home.at("site")).unwrap();
        fs::rename(home.at("elsewhere"), home.at("site")).unwrap();
        assert_eq!(home.open(), ["site"], "the same one again");
    }

    #[test]
    fn where_programs_look_none_ever_counts() {
        let home = Home::new();
        fs::create_dir_all(home.at("code/app/.git")).unwrap();
        fs::create_dir_all(home.at("code/page")).unwrap();
        fs::write(home.at("code/page/package.json"), "{}").unwrap();
        let places = [
            ".config/new",
            ".hidden",
            "bin/tools",
            "Library/New",
            "node_modules",
            "code/app/scripts",
            "code/.new",
            "code/page/node_modules",
            "code/page/lib",
        ];
        for place in places.into_iter().chain(["bin", "Library", ".local"]) {
            home.call(&[place], place, || drop(fs::create_dir_all(home.at(place))));
        }
        assert_eq!(home.open(), [""; 0]);
        home.call(&["code/new"], "mkdir code/new", || fs::create_dir(home.at("code/new")).unwrap());
        assert_eq!(home.open(), ["code/new"]);
        // Above the home folder there is none, whoever starts at the top of the disk.
        let above = NewFolders::new(vec![home.at("me")], OsStr::new(""), None);
        let before = above.before(vec![home.at("beside")], vec![], "mkdir beside".into());
        fs::create_dir(home.at("beside")).unwrap();
        above.after(&before);
        assert!(above.now().is_empty());
    }
}
