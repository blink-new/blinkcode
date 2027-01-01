//! Keeps protected places that don't exist from being made.
//!
//! A mount needs something to lie on. So for the time a command runs, an empty folder stands in
//! the project where `.claude` or `.git` could be made, or a file that says nothing where Git
//! would look for one, and a mount covers it. It goes with the last command that needs it, also
//! when that one belongs to another run of the program. What a killed run left behind goes when
//! the program next starts, or when a command next runs there.
//!
//! How that is known: `locks/made/<number>` holds the path of each one that is ours, and who
//! uses it holds a shared lock on the byte with that number in `locks/used`. The sandbox itself
//! holds on to that lock, so it lasts as long as anything runs in there.
//!
//! The mark is written before the place is made, and removed after the place is gone. Whoever looks
//! for changes in the project relies on this order.
//!
//! A lock ends when the last copy of its file is closed, and every program that we start has a copy
//! of all our files until it runs. So we unlock, which counts for all copies, and don't rely on
//! closing.

use std::{
    collections::HashSet,
    fs::File,
    io::{self, ErrorKind, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{
            ffi::OsStrExt,
            fs::{DirBuilderExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use super::reached::Reached;
use crate::{folders::number, plan::Filler};

/// Nobody has the turn for longer than it takes to make and remove a few folders.
const LONGEST_TURN: Duration = Duration::from_secs(10);

/// The right to look at and change what exists. One command at a time has it.
pub struct Turn {
    folder: PathBuf,
    turn: File,
}

#[derive(Debug, Default)]
pub struct Placeholders {
    folder: PathBuf,
    pub places: Vec<(PathBuf, Filler)>,
    used: Option<File>,
    /// Another copy of what the sandbox holds.
    theirs: Option<File>,
}

impl Placeholders {
    pub fn turn(folder: &Path) -> io::Result<Turn> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder.join("made"))?;
        let turn = open_fresh(&folder.join("turn"))?;
        let start = Instant::now();
        while !lock(&turn, libc::F_WRLCK, 0)? {
            if start.elapsed() > LONGEST_TURN {
                return Err(io::Error::new(ErrorKind::TimedOut, "another program holds the lock"));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(Turn { folder: folder.to_owned(), turn })
    }

    /// For the sandbox to hold, if there is anything to hold. These are locks of its own: a copy
    /// of ours would let a command that takes over the sandbox unlock ours.
    pub fn lock(&mut self) -> io::Result<Option<OwnedFd>> {
        if self.used.is_none() {
            return Ok(None);
        }
        let used = open(&self.folder.join("used"))?;
        for (place, _) in &self.places {
            share(&used, byte(place))?;
        }
        self.theirs = Some(used.try_clone()?);
        Ok(Some(used.into()))
    }

    /// Nothing runs in the sandbox any more.
    pub fn sandbox_has_ended(&self) {
        self.theirs.iter().for_each(|theirs| self.unlock(theirs));
    }

    fn unlock(&self, used: &File) {
        for (place, _) in &self.places {
            // Closing it does the same a little later.
            let _ = lock(used, libc::F_UNLCK, byte(place));
        }
    }
}

impl Drop for Placeholders {
    fn drop(&mut self) {
        let Some(used) = self.used.take() else { return };
        self.unlock(&used);
        // Only closed: what we let go of may still run in there.
        drop((used, self.theirs.take()));
        if let Ok(turn) = Self::turn(&self.folder) {
            turn.sweep();
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let _ = lock(&self.turn, libc::F_UNLCK, 0);
    }
}

impl Turn {
    pub fn is_placeholder(&self, place: &Path) -> bool {
        // The marks go with everything else in `/tmp`, for example when the computer starts again.
        self.mark(place).exists() || is_ours(place)
    }

    fn mark(&self, place: &Path) -> PathBuf {
        mark(&self.folder, place)
    }

    /// Puts something in each place, and keeps it there until this and the sandbox are gone.
    pub fn hold(self, missing: &[(PathBuf, Filler)]) -> Result<Placeholders, String> {
        let mut held = Placeholders::default();
        held.folder.clone_from(&self.folder);
        if missing.is_empty() {
            return Ok(held);
        }
        let used = open_fresh(&self.folder.join("used")).map_err(|error| error.to_string())?;
        for (place, filler) in missing {
            share(&used, byte(place)).map_err(|error| error.to_string())?;
            let mark = self.mark(place);
            let made = std::fs::write(&mark, place.as_os_str().as_bytes())
                .and_then(|()| Reached::new(place))
                .and_then(|place| make(&place, *filler));
            match made {
                Ok(()) => held.places.push((place.clone(), *filler)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    held.places.push((place.clone(), *filler));
                }
                Err(error) => {
                    // Only marked by us, so nobody misses the mark.
                    let _ = std::fs::remove_file(&mark);
                    // Where we can't make anything, the command can't either.
                    let refused = [
                        ErrorKind::PermissionDenied,
                        ErrorKind::ReadOnlyFilesystem,
                        ErrorKind::NotFound,
                        ErrorKind::NotADirectory,
                    ];
                    if !refused.contains(&error.kind()) {
                        return Err(format!("{} can't be protected: {error}", place.display()));
                    }
                }
            }
        }
        held.used = Some(used);
        Ok(held)
    }

    /// Removes everything of ours that nobody uses.
    pub fn sweep(&self) {
        let Ok(used) = open(&self.folder.join("used")) else { return };
        let marks = std::fs::read_dir(self.folder.join("made")).into_iter().flatten().flatten();
        let mut made: Vec<(PathBuf, PathBuf)> = marks
            .filter_map(|mark| {
                let place = std::fs::read(mark.path()).ok()?;
                Some((PathBuf::from(std::ffi::OsStr::from_bytes(&place)), mark.path()))
            })
            .collect();
        // What lies in a folder before the folder.
        made.sort_by_key(|(place, _)| std::cmp::Reverse(place.components().count()));
        // A folder waits for what is in it. Without its mark nobody would know that it is ours.
        let mut waiting = HashSet::new();
        for (place, mark) in made {
            if waiting.contains(&place) || !lock(&used, libc::F_WRLCK, byte(&place)).unwrap_or(false) {
                waiting.extend(place.parent().map(Path::to_owned));
                continue;
            }
            // Behind a link that is new lies nothing of ours.
            if let Ok(place) = Reached::new(&place) {
                remove(&place);
            }
            let _ = std::fs::remove_file(mark);
            let _ = lock(&used, libc::F_UNLCK, byte(&place));
        }
    }
}

fn make(place: &Reached, filler: Filler) -> io::Result<()> {
    let place = place.path();
    match filler {
        Filler::Folder => {
            std::fs::DirBuilder::new().mode(0o755).create(&place)?;
            // Without the date only the mark says whose it is.
            let folder =
                File::options().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(place);
            let _ = folder.and_then(|folder| folder.set_modified(untouched()));
            Ok(())
        }
        Filler::File(text) => {
            let mut file = File::options().write(true).create_new(true).open(place)?;
            file.write_all(text.as_bytes())?;
            file.set_modified(untouched())
        }
    }
}

/// It stays when somebody has written to it or put something in it, and is theirs from then on. The
/// date alone proves nothing: others give it to their files too.
fn remove(place: &Reached) {
    let place = place.path();
    match place.symlink_metadata() {
        Ok(about) if about.is_dir() => drop(std::fs::remove_dir(place)),
        _ if is_ours(&place) => drop(std::fs::remove_file(place)),
        _ => {}
    }
}

/// The date of a file that nobody has written to since we made it. Every file of a Nix store has
/// it too.
fn untouched() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1)
}

fn mark(folder: &Path, place: &Path) -> PathBuf {
    folder.join("made").join(format!("{:016x}", number(place)))
}

/// For whoever has no turn, also about one that another session makes at this moment. It has its
/// mark first, and its date last.
pub fn is_placeholder(place: &Path) -> bool {
    let is_marked = || {
        let real = place.parent().and_then(|folder| folder.canonicalize().ok());
        let real = real.zip(place.file_name()).map(|(folder, name)| folder.join(name));
        let locks = crate::folders::shared().map(|shared| shared.join("locks"));
        real.zip(locks.ok()).is_some_and(|(real, locks)| mark(&locks, &real).exists())
    };
    is_ours(place) || says_nothing(place) && is_marked()
}

/// Whether we made it, and nobody has used it since.
fn is_ours(place: &Path) -> bool {
    let date = place.symlink_metadata().and_then(|about| about.modified());
    date.is_ok_and(|date| date == untouched()) && says_nothing(place)
}

/// An empty folder, or a file with nothing but what we write.
fn says_nothing(place: &Path) -> bool {
    let Ok(about) = place.symlink_metadata() else { return false };
    if about.is_dir() {
        return std::fs::read_dir(place).is_ok_and(|mut inside| inside.next().is_none());
    }
    about.is_file()
        && about.len() <= LONGEST_FILLER
        && std::fs::read(place).is_ok_and(|text| Filler::is_text(&text))
}

/// A project can have large files, and none of ours is one.
const LONGEST_FILLER: u64 = 16;

/// Also says that it is in use. What has an old date in `/tmp` is cleared away one day.
fn open_fresh(path: &Path) -> io::Result<File> {
    let file = open(path)?;
    file.set_modified(SystemTime::now())?;
    Ok(file)
}

fn open(path: &Path) -> io::Result<File> {
    File::options().read(true).write(true).create(true).truncate(false).open(path)
}

/// Its place in the file of locks. The first byte is for nobody.
fn byte(place: &Path) -> i64 {
    (number(place) >> 2) as i64 + 1
}

/// Takes part in the lock on this byte. Whoever sweeps has it alone, and takes the same turn. So it
/// is free by now, or nearly, and without it nobody would know that we need the place.
fn share(file: &File, byte: i64) -> io::Result<()> {
    let start = Instant::now();
    while !lock(file, libc::F_RDLCK, byte)? {
        if start.elapsed() > LONGEST_TURN {
            return Err(io::Error::new(ErrorKind::TimedOut, "another program holds the lock"));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// Locks one byte for this open file, whichever processes hold it. `false` when somebody else
/// has it.
fn lock(file: &File, kind: libc::c_int, byte: i64) -> io::Result<bool> {
    // SAFETY: the struct is plain numbers, and the call only reads it.
    let result = unsafe {
        let mut wanted: libc::flock = std::mem::zeroed();
        wanted.l_type = kind as libc::c_short;
        wanted.l_whence = libc::SEEK_SET as libc::c_short;
        wanted.l_start = byte;
        wanted.l_len = 1;
        libc::fcntl(file.as_raw_fd(), libc::F_OFD_SETLK, &raw const wanted)
    };
    if result == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::EAGAIN | libc::EACCES) => Ok(false),
        _ => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_stays_until_its_last_user_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let (locks, place) = (folder.path().join("locks"), folder.path().join(".claude"));
        let hold = || Placeholders::turn(&locks).unwrap().hold(&[(place.clone(), Filler::Folder)]).unwrap();
        let first = hold();
        assert!(place.is_dir() && Placeholders::turn(&locks).unwrap().is_placeholder(&place));
        let mut second = hold();
        let sandbox = second.lock().unwrap();
        drop(first);
        assert!(place.is_dir(), "the second still needs it");
        drop(second);
        assert!(place.is_dir(), "what runs in the sandbox still needs it");
        drop(sandbox);
        drop(hold());
        assert!(!place.exists() && !Placeholders::turn(&locks).unwrap().is_placeholder(&place));
    }

    /// A program that is about to start has a copy of all our files.
    #[test]
    fn a_copy_of_the_lock_keeps_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (locks, place) = (folder.path().join("locks"), folder.path().join(".claude"));
        let hold = || Placeholders::turn(&locks).unwrap().hold(&[(place.clone(), Filler::Folder)]).unwrap();
        let mut held = hold();
        let sandbox = held.lock().unwrap();
        let _copies = (held.used.as_ref().unwrap().try_clone().unwrap(), sandbox);
        held.sandbox_has_ended();
        drop(held);
        assert!(!place.exists());

        // One of whoever sweeps would leave the next one without a lock of its own.
        let mut held = hold();
        let _sandbox = held.lock().unwrap();
        let other = open(&locks.join("used")).unwrap();
        assert!(!lock(&other, libc::F_WRLCK, byte(&place)).unwrap());
    }

    /// Another session can tidy up while this one lets go of one place after the other.
    #[test]
    fn a_folder_is_ours_as_long_as_something_of_ours_is_in_it() {
        let folder = tempfile::tempdir().unwrap();
        let (locks, outer) = (folder.path().join("locks"), folder.path().join(".vscode"));
        let inner = outer.join("tasks.json");
        let missing = [&outer, &inner].map(|place| (place.clone(), Filler::Folder));
        let held = Placeholders::turn(&locks).unwrap().hold(&missing).unwrap();
        lock(held.used.as_ref().unwrap(), libc::F_UNLCK, byte(&outer)).unwrap();
        Placeholders::turn(&locks).unwrap().sweep();
        assert!(inner.is_dir(), "it is still in use");
        drop(held);
        assert!(!outer.exists());
    }

    /// `/tmp` is empty when the computer starts again, and the marks in it are gone.
    #[test]
    fn what_was_left_is_known_without_its_mark() {
        let folder = tempfile::tempdir().unwrap();
        let (locks, places) = (
            folder.path().join("locks"),
            [".claude", "commondir", ".bash_profile"].map(|name| folder.path().join(name)),
        );
        let fillers = [Filler::Folder, Filler::File(".\n"), Filler::File(". ~/.bash_login\n")];
        let missing: Vec<_> = places.iter().cloned().zip(fillers).collect();
        let hold = || Placeholders::turn(&locks).unwrap().hold(&missing).unwrap();
        std::mem::forget(hold());
        std::fs::remove_dir_all(&locks).unwrap();
        let turn = Placeholders::turn(&locks).unwrap();
        assert!(places.iter().all(|place| turn.is_placeholder(place)));
        drop(turn);
        drop(hold());
        assert!(!places.iter().any(|place| place.exists()));

        let theirs = folder.path().join("theirs");
        std::fs::create_dir(&theirs).unwrap();
        assert!(!Placeholders::turn(&locks).unwrap().is_placeholder(&theirs), "an empty folder is no proof");
    }

    /// Whoever takes over the first process of a sandbox has its files, and could unlock this one.
    #[test]
    fn the_sandbox_can_not_let_go_for_us() {
        let folder = tempfile::tempdir().unwrap();
        let (locks, place) = (folder.path().join("locks"), folder.path().join(".claude"));
        let mut held = Placeholders::turn(&locks).unwrap().hold(&[(place.clone(), Filler::Folder)]).unwrap();
        let theirs = File::from(held.lock().unwrap().unwrap());
        assert!(super::lock(&theirs, libc::F_UNLCK, byte(&place)).unwrap());
        Placeholders::turn(&locks).unwrap().sweep();
        assert!(place.is_dir());
    }

    #[test]
    fn what_the_person_puts_there_stays() {
        let folder = tempfile::tempdir().unwrap();
        let (locks, place) = (folder.path().join("locks"), folder.path().join(".vscode"));
        let held = Placeholders::turn(&locks).unwrap().hold(&[(place.clone(), Filler::Folder)]).unwrap();
        std::fs::write(place.join("settings.json"), "{}").unwrap();
        drop(held);
        assert!(place.join("settings.json").exists());
        assert!(!Placeholders::turn(&locks).unwrap().is_placeholder(&place));
    }

    /// `project/info`, and `elsewhere` with an empty folder and file that look like ours.
    fn ground() -> (tempfile::TempDir, [PathBuf; 2]) {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let (inner, elsewhere) = (root.join("project/info"), root.join("elsewhere"));
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        for (name, filler) in KINDS {
            make(&Reached::new(&elsewhere.join(name)).unwrap(), filler).unwrap();
        }
        (folder, [inner, elsewhere])
    }

    const KINDS: [(&str, Filler); 2] = [("folder", Filler::Folder), ("file", Filler::File(""))];

    /// Puts a link in the place of a folder, and says where that is now.
    fn swap(inner: &Path, elsewhere: &Path) -> PathBuf {
        let moved = inner.with_extension("moved");
        std::fs::rename(inner, &moved).unwrap();
        std::os::unix::fs::symlink(elsewhere, inner).unwrap();
        moved
    }

    #[test]
    fn a_folder_that_becomes_a_link_meanwhile_leads_us_nowhere() {
        for (name, filler) in KINDS {
            let (_folder, [inner, elsewhere]) = ground();
            let new = Reached::new(&inner.join("new")).unwrap();
            let known = Reached::new(&inner.join(name)).unwrap();
            make(&known, filler).unwrap();
            let moved = swap(&inner, &elsewhere);
            make(&new, filler).unwrap();
            assert!(moved.join("new").exists() && !elsewhere.join("new").exists(), "{name}");
            remove(&known);
            assert!(!moved.join(name).exists() && elsewhere.join(name).exists(), "{name}");
        }
    }

    #[test]
    fn a_new_link_on_the_way_is_not_followed() {
        for (name, filler) in KINDS {
            let (folder, [inner, elsewhere]) = ground();
            let hold = |place: &Path| {
                Placeholders::turn(&folder.path().join("locks")).unwrap().hold(&[(place.to_owned(), filler)])
            };
            let held = hold(&inner.join(name)).unwrap();
            swap(&inner, &elsewhere);
            drop(held);
            assert!(elsewhere.join(name).exists(), "{name} isn't ours");
            // Without what stands in for it the place would be open, so no command starts.
            for place in ["new", "folder/new"] {
                let refused = hold(&inner.join(place)).unwrap_err();
                assert!(refused.contains("became a symbolic link"), "{refused}");
                assert!(!elsewhere.join(place).exists(), "{place}");
            }
            let marks = std::fs::read_dir(folder.path().join("locks/made")).unwrap();
            assert_eq!(marks.count(), 0, "{name}");
        }
    }

    #[test]
    fn a_file_goes_unless_somebody_wrote_to_it() {
        let folder = tempfile::tempdir().unwrap();
        let places = ["a", "b", "c"].map(|name| folder.path().join(name));
        let fillers = [Filler::File(".\n"), Filler::File(""), Filler::File("")];
        let missing: Vec<_> = places.iter().cloned().zip(fillers).collect();
        let held = Placeholders::turn(&folder.path().join("locks")).unwrap().hold(&missing).unwrap();
        assert_eq!(std::fs::read(&places[0]).unwrap(), b".\n");
        std::fs::write(&places[2], "theirs").unwrap();
        drop(held);
        assert!(!places[0].exists() && !places[1].exists() && places[2].exists());
    }

    #[test]
    fn where_nothing_can_be_made_nothing_is_needed() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("file"), "").unwrap();
        let places = ["gone/.git", "file/.git"].map(|name| (folder.path().join(name), Filler::Folder));
        let held = Placeholders::turn(&folder.path().join("locks")).unwrap().hold(&places).unwrap();
        assert!(held.places.is_empty());
    }

    /// `cp -p` of a file from a Nix store brings the date that ours have.
    #[test]
    fn a_file_with_something_in_it_stays_whatever_its_date() {
        let folder = tempfile::tempdir().unwrap();
        let (locks, place) = (folder.path().join("locks"), folder.path().join("tasks.json"));
        let held = Placeholders::turn(&locks).unwrap().hold(&[(place.clone(), Filler::File(""))]).unwrap();
        std::fs::write(&place, "work").unwrap();
        File::options()
            .write(true)
            .open(&place)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1))
            .unwrap();
        drop(held);
        assert_eq!(std::fs::read_to_string(&place).ok().as_deref(), Some("work"));
    }
}
