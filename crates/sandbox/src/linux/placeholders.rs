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
    ffi::CString,
    fs::File,
    io::{self, ErrorKind, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::{DirBuilderExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use super::reached::Reached;
use crate::{folders::number, plan::Filler, spawn::check};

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
        self.hold_by(missing, Reached::new)
    }

    fn hold_by(
        self,
        missing: &[(PathBuf, Filler)],
        reach: impl Fn(&Path) -> io::Result<Reached>,
    ) -> Result<Placeholders, String> {
        let mut held = Placeholders::default();
        held.folder.clone_from(&self.folder);
        if missing.is_empty() {
            return Ok(held);
        }
        let used = open_fresh(&self.folder.join("used")).map_err(|error| error.to_string())?;
        for (place, filler) in missing {
            let in_words = |error: io::Error| format!("{} can't be protected: {error}", place.display());
            share(&used, byte(place)).map_err(|error| error.to_string())?;
            let mark = self.mark(place);
            std::fs::write(&mark, place.as_os_str().as_bytes()).map_err(in_words)?;
            let reached = reach(place);
            let is_reached = reached.is_ok();
            match reached.and_then(|place| make(&place, *filler)) {
                Ok(()) => held.places.push((place.clone(), *filler)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    held.places.push((place.clone(), *filler));
                }
                Err(error) => {
                    // Only marked by us, so nobody misses the mark.
                    let _ = std::fs::remove_file(&mark);
                    // Without anything there, the place is open to every command that can make it.
                    let nobody_can = match error.kind() {
                        // The system refused the same call that a command would make.
                        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem if is_reached => true,
                        // This can be a fault of ours, so the system is asked.
                        ErrorKind::PermissionDenied
                        | ErrorKind::ReadOnlyFilesystem
                        | ErrorKind::NotFound
                        | ErrorKind::NotADirectory => place.parent().is_some_and(is_closed),
                        _ => false,
                    };
                    if !nobody_can {
                        return Err(in_words(error));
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

/// Whether the system says clearly that we can't make this folder, nor anything in it. A command has no more rights
/// than we do. The nearest folder that is there decides.
fn is_closed(folder: &Path) -> bool {
    let nearest = folder.ancestors().map(may_change).find(|answer| {
        let why = answer.as_ref().err().map(io::Error::kind);
        !matches!(why, Some(ErrorKind::NotFound | ErrorKind::NotADirectory))
    });
    let Some(Err(why)) = nearest else { return false };
    matches!(why.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem)
}

fn may_change(folder: &Path) -> io::Result<()> {
    // With the dot a file isn't taken for a folder.
    let folder = CString::new(folder.join(".").into_os_string().into_vec())?;
    let rights = libc::W_OK | libc::X_OK;
    // SAFETY: only asks, and the name outlives the call.
    check(unsafe { libc::faccessat(libc::AT_FDCWD, folder.as_ptr(), rights, libc::AT_EACCESS) })
}

fn make(place: &Reached, filler: Filler) -> io::Result<()> {
    let place = place.path();
    match filler {
        Filler::Folder | Filler::OwnFolder => {
            let rights = if filler == Filler::Folder { 0o755 } else { 0o700 };
            std::fs::DirBuilder::new().mode(rights).create(&place)?;
            // Without the date only the mark says whose it is.
            let folder =
                File::options().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(place);
            let _ = folder.and_then(|folder| folder.set_modified(untouched()));
            Ok(())
        }
        Filler::File(_) | Filler::OwnFile => {
            let (text, rights) = if let Filler::File(text) = filler { (text, 0o666) } else { ("", 0o600) };
            let mut file = File::options().write(true).create_new(true).mode(rights).open(place)?;
            // It is there by now, so a refusal doesn't mean that nobody can make it.
            file.write_all(text.as_bytes()).map_err(io::Error::other)?;
            file.set_modified(untouched()).map_err(io::Error::other)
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
const LONGEST_FILLER: u64 = 80;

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

    /// Only a clear no of the system counts.
    #[test]
    fn where_nothing_can_be_made_nothing_is_needed() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for name in ["open", "closed"] {
            std::fs::create_dir(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("file"), "").unwrap();
        }
        let rights = |mode| std::fs::set_permissions(root.join("closed"), PermissionsExt::from_mode(mode));
        rights(0o555).unwrap();
        let hold = |name: &str| {
            let places = [(root.join(name), Filler::Folder)];
            Placeholders::turn(&root.join("locks")).unwrap().hold(&places)
        };
        for place in ["gone/.git", "gone/deeper/.git", "file/.git"] {
            assert!(hold(&format!("open/{place}")).unwrap_err().contains("can't be protected"), "{place}");
            // Nothing is closed to root.
            if unsafe { libc::getuid() } != 0 {
                assert!(hold(&format!("closed/{place}")).unwrap().places.is_empty(), "{place}");
            }
        }
        rights(0o755).unwrap();
    }

    /// A fault of ours must not look like a place where nobody can make anything.
    #[test]
    fn a_place_that_only_we_do_not_reach_stops_the_command() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for name in ["open", "closed"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        // One that could be run isn't a folder either.
        std::fs::write(root.join("closed/file"), "").unwrap();
        std::fs::set_permissions(root.join("closed/file"), PermissionsExt::from_mode(0o755)).unwrap();
        std::fs::set_permissions(root.join("closed"), PermissionsExt::from_mode(0o555)).unwrap();
        let locks = root.join("locks");
        let hold = |name: &str, kind: ErrorKind| {
            let places = [(root.join(name).join(".claude"), Filler::Folder)];
            Placeholders::turn(&locks).unwrap().hold_by(&places, |_| Err(kind.into()))
        };
        let refusals = [
            ErrorKind::PermissionDenied,
            ErrorKind::ReadOnlyFilesystem,
            ErrorKind::NotFound,
            ErrorKind::NotADirectory,
        ];
        for kind in refusals {
            let why = hold("open", kind).unwrap_err();
            assert!(why.contains("open/.claude can't be protected"), "{kind}: {why}");
            for name in ["closed", "closed/gone", "closed/file"] {
                // Nothing is closed to root.
                if unsafe { libc::getuid() } != 0 {
                    assert!(hold(name, kind).unwrap().places.is_empty(), "{name}, {kind}");
                }
            }
        }
        assert!(hold("closed", ErrorKind::Other).is_err(), "what we don't know isn't a refusal");
        assert_eq!(std::fs::read_dir(locks.join("made")).unwrap().count(), 0);
        assert!(!root.join("open/.claude").exists());
        std::fs::set_permissions(root.join("closed"), PermissionsExt::from_mode(0o755)).unwrap();
    }

    /// That our own folder refuses us says nothing about the project.
    #[test]
    fn without_a_mark_no_command_starts() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let (locks, place) = (folder.path().join("locks"), folder.path().join(".claude"));
        let turn = Placeholders::turn(&locks).unwrap();
        std::fs::set_permissions(locks.join("made"), PermissionsExt::from_mode(0o500)).unwrap();
        let held = turn.hold(&[(place.clone(), Filler::Folder)]);
        // Nothing is closed to root.
        if unsafe { libc::getuid() } != 0 {
            assert!(held.unwrap_err().contains(".claude can't be protected"));
            assert!(!place.exists());
        }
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
