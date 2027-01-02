//! Reading files that anybody may have put there, and writing files that other programs
//! read and write at the same moment.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime},
};

use sha2::{Digest, Sha256};

/// Nothing of anybody's. While a command runs, the sandbox lays such folders where a file or folder is
/// missing that nobody may make then.
fn is_empty_folder(path: &Path) -> bool {
    fs::read_dir(path).is_ok_and(|mut inside| inside.next().is_none())
}

/// Whether something of somebody's is there, also a link that leads nowhere, or where nobody may look yet.
pub(crate) fn is_there(path: &Path) -> bool {
    let is_shut = |meta: &fs::Metadata| meta.is_symlink() && away(path).is_some();
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() || is_shut(&meta) || !is_empty_folder(path))
}

/// What tells that a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    id: (u64, u64, i64),
}

impl Stamp {
    /// `None` when there is no such file. An empty folder is none.
    pub fn of(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        (!meta.is_dir() || !is_empty_folder(path)).then(|| Self::new(&meta))
    }

    fn new(meta: &fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            length: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            id: (meta.dev(), meta.ino(), meta.ctime_nsec()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unread {
    Missing,
    /// It is there and can't be used. The text says why.
    Unusable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Content {
    /// At most the limit that was asked for.
    pub bytes: Vec<u8>,
    /// The size of the whole file.
    pub length: u64,
}

impl Content {
    pub fn is_cut(&self) -> bool {
        self.length > self.bytes.len() as u64
    }
}

/// Reads the start of a file. An empty folder in its place counts as missing. Never waits for a pipe or a device, and reads again when the
/// file changed meanwhile or the system was short of something for a moment.
pub(crate) fn read(path: &Path, limit: u64) -> Result<Content, Unread> {
    let mut last = String::new();
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(attempt * 2));
        }
        match read_once(path, limit) {
            Ok(Some(content)) => return Ok(content),
            Ok(None) => last = "it is being changed all the time".into(),
            Err(error) => match error.kind() {
                io::ErrorKind::NotFound if fs::symlink_metadata(path).is_ok() => {
                    return Err(Unread::Unusable("the link points to a file that isn't there".into()));
                }
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => return Err(Unread::Missing),
                io::ErrorKind::PermissionDenied => {
                    return Err(Unread::Unusable("permission denied when reading this file".into()));
                }
                // It can be gone again by now, too.
                io::ErrorKind::InvalidInput if !is_there(path) => return Err(Unread::Missing),
                io::ErrorKind::InvalidInput => return Err(Unread::Unusable(error.to_string())),
                _ => last = error.to_string(),
            },
        }
    }
    Err(Unread::Unusable(last))
}

fn read_once(path: &Path, limit: u64) -> io::Result<Option<Content>> {
    let meta = fs::metadata(path)?;
    if meta.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "it is a folder, not a file"));
    }
    if !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "it is not a normal file"));
    }
    let file = File::open(path)?;
    let mut bytes = Vec::with_capacity(meta.len().min(limit) as usize);
    (&file).take(limit).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    let whole = bytes.len() as u64 == after.len().min(limit);
    Ok((Stamp::new(&meta) == Stamp::new(&after) && whole).then_some(Content { bytes, length: after.len() }))
}

/// Replaces a file in one move, so that a reader sees the old or the new text and never half.
/// A link stays a link: the file it leads to is replaced.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, true)
}

/// The same without waiting until the disk has it, for what changes with every call of a model.
pub(crate) fn write_quickly(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, false)
}

fn replace(path: &Path, bytes: &[u8], is_lasting: bool) -> io::Result<()> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let target = follow(path)?;
    let folder = target.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let name = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let draft = folder.join(format!(".{name}.{}.{count}.tmp", std::process::id()));
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&draft)?;
        file.write_all(bytes)?;
        if let Ok(meta) = fs::metadata(&target) {
            file.set_permissions(meta.permissions())?;
        }
        if is_lasting {
            file.sync_all()?;
        }
        drop(file);
        rename(&draft, &target)
    })();
    if result.is_err() {
        // The first error is the one to report; a draft left behind does no harm.
        let _ = fs::remove_file(&draft);
    }
    result.map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", target.display())))
}

/// On Windows another program that reads the file can hold up the move for a moment.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match fs::rename(from, to) {
            Err(error)
                if cfg!(windows)
                    && error.kind() == io::ErrorKind::PermissionDenied
                    && start.elapsed() < Duration::from_secs(1) =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

/// The file a chain of links leads to, also when it isn't there yet.
fn follow(path: &Path) -> io::Result<PathBuf> {
    let mut target = path.to_owned();
    for _ in 0..40 {
        match fs::read_link(&target) {
            Ok(next) => target = target.parent().unwrap_or(Path::new("")).join(next),
            Err(_) => return Ok(target),
        }
    }
    Err(io::Error::other(format!("{}: the links lead in a circle", path.display())))
}

/// How long one program may hold a lock before the others give up on it.
const PATIENCE: Duration = Duration::from_secs(20);
/// No pause counts for more.
const LONGEST_PAUSE: Duration = Duration::from_millis(50);

/// Does something while no other program of ours does the same to `target`.
pub(crate) fn locked<T>(data: &Path, target: &Path, work: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    locked_with(PATIENCE, short_pause, data, target, work)
}

/// Gives how long it was, which can be more than was asked for.
fn short_pause() -> Duration {
    let start = Instant::now();
    std::thread::sleep(Duration::from_millis(2));
    start.elapsed()
}

/// The true name of a file, and where its lock is.
fn lock_of(data: &Path, target: &Path) -> io::Result<(PathBuf, PathBuf)> {
    let name = settled(&follow(target)?);
    let lock = format!("{}.lock", &hash(name.to_string_lossy().as_bytes())[..16]);
    Ok((name, data.join("locks").join(lock)))
}

fn locked_with<T>(
    patience: Duration,
    mut pause: impl FnMut() -> Duration,
    data: &Path,
    target: &Path,
    work: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    fs::create_dir_all(data.join("locks"))?;
    let (name, path) = lock_of(data, target)?;
    let lock = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&path)?;
    // Whoever gets the lock marks the file with the time. As long as that changes the others get
    // on, however many there are, and it is worth to wait.
    let mark = || fs::metadata(&path).and_then(|file| file.modified()).ok();
    let (mut seen, mut waited) = (mark(), Duration::ZERO);
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) if waited < patience => {
                // A computer that sleeps or stands still is nobody's fault, so a pause counts little.
                waited += pause().min(LONGEST_PAUSE);
                let now = mark();
                if now != seen {
                    (seen, waited) = (now, Duration::ZERO);
                }
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(io::Error::other(format!("{}: another program is changing it", name.display())));
            }
            Err(fs::TryLockError::Error(error)) => return Err(error),
        }
    }
    // Without the mark the others are only less patient.
    let _ = lock.set_modified(SystemTime::now());
    let result = work();
    drop(lock);
    result
}

/// The name of a file for its lock: the true path of its folder, and the name as it is written.
///
/// The file itself is never asked. It may not be there yet, and on Windows a file that is being
/// replaced has another true path for a moment. Two names would be two locks for one file.
fn settled(path: &Path) -> PathBuf {
    let mut missing: Vec<_> = path.file_name().into_iter().collect();
    for folder in path.ancestors().skip(1) {
        if let Ok(real) = canonical(folder) {
            return missing.iter().rev().fold(real, |at, name| at.join(name));
        }
        missing.extend(folder.file_name());
    }
    path.to_owned()
}

/// The one true path: links followed, and without the `\\?\` that Windows puts in front.
pub(crate) fn canonical(path: &Path) -> io::Result<PathBuf> {
    let path = fs::canonicalize(path)?;
    if cfg!(windows)
        && let Some(short) = path.to_str().and_then(|text| text.strip_prefix(r"\\?\"))
        && short.as_bytes().get(1) == Some(&b':')
    {
        return Ok(PathBuf::from(short));
    }
    Ok(path)
}

/// Said of what [`away`] finds.
pub(crate) const AWAY: &str = "It counts once you trust this folder.";

/// Where a path leads on another computer. To look there is to go there, so nothing of a project is followed to such a
/// place before the person trusts the folder.
pub(crate) use blinkcode_protocol::away;

/// Whether a file is there, or may be there because nobody may look.
pub(crate) fn may_be_file(path: &Path) -> bool {
    away(path).is_some() || path.is_file()
}

/// SHA-256 as text.
pub(crate) fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Many programs that each take a moment add up to more than one waits. As long as they get on,
    /// nobody gives up; a program that sits on the lock is named. The pauses are the test's own, so it
    /// makes no difference how busy the computer is.
    #[test]
    fn a_lock_is_waited_for_as_long_as_others_get_on() {
        const TURNS: u64 = 12;
        const PAUSES_IN_A_TURN: u64 = 5;
        let folder = tempfile::tempdir().unwrap();
        let (data, target) = (folder.path().join("data"), folder.path().join("file"));
        let path = lock_of(&data, &target).unwrap().1;
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let hold = || {
            let lock = File::create(&path).unwrap();
            lock.try_lock().unwrap();
            lock
        };
        // Longer than one turn and much shorter than all of them.
        let patience = LONGEST_PAUSE * 8;

        // Eleven others have it one after the other, and each marks the file when its turn begins.
        let (mut held, mut pauses) = (Some(hold()), 0);
        let others_get_on = || {
            pauses += 1;
            if pauses % PAUSES_IN_A_TURN == 0 {
                let turn = pauses / PAUSES_IN_A_TURN;
                match held.take().filter(|_| turn < TURNS) {
                    Some(lock) => {
                        lock.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(turn)).unwrap();
                        held = Some(lock);
                    }
                    None => held = None,
                }
            }
            // However long it really was, it counts no more than this.
            LONGEST_PAUSE * 100
        };
        locked_with(patience, others_get_on, &data, &target, || Ok(())).unwrap();
        assert_eq!(pauses, TURNS * PAUSES_IN_A_TURN);

        let (held, mut pauses) = (hold(), 0);
        let nothing_happens = || {
            pauses += 1;
            LONGEST_PAUSE
        };
        let refused = locked_with(patience, nothing_happens, &data, &target, || Ok(())).unwrap_err();
        assert!(refused.to_string().contains("another program is changing it"), "{refused}");
        assert_eq!(pauses, 8);
        drop(held);
        locked(&data, &target, || Ok(())).unwrap();
    }

    /// AGENT-287, AGENT-288: folders, pipes, devices and broken links never hold us up.
    #[cfg(unix)]
    #[test]
    fn strange_files_are_refused_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        fs::create_dir_all(at("folder/inside")).unwrap();
        fs::create_dir(at("empty")).unwrap();
        std::os::unix::fs::symlink("nowhere", at("broken")).unwrap();
        std::os::unix::fs::symlink("self", at("self")).unwrap();
        std::os::unix::fs::symlink("/dev/zero", at("zero")).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(at("pipe")).status().unwrap().success());
        for name in ["folder", "broken", "self", "zero", "pipe"] {
            assert!(matches!(read(&at(name), 100), Err(Unread::Unusable(_))), "{name}");
        }
        assert_eq!(read(&at("none"), 100), Err(Unread::Missing));
        assert_eq!(read(&at("empty"), 100), Err(Unread::Missing), "nothing of anybody's");
        assert!(Stamp::of(&at("empty")).is_none() && Stamp::of(&at("folder")).is_some());
    }

    #[test]
    fn only_the_start_of_a_large_file_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("large");
        File::create(&path).unwrap().set_len(3 << 30).unwrap();
        let content = read(&path, 10).unwrap();
        assert_eq!((content.bytes.len(), content.length), (10, 3 << 30));
        assert!(content.is_cut());
    }

    /// The lock has one name before and after the file is there, however its path is written.
    #[test]
    fn a_new_file_keeps_its_lock() {
        let folder = tempfile::tempdir().unwrap();
        let mut paths = vec![folder.path().join("a/b.json"), folder.path().join("./a").join("b.json")];
        fs::create_dir(folder.path().join("a")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("a", folder.path().join("link")).unwrap();
            paths.push(folder.path().join("link/b.json"));
        }
        paths.push(folder.path().join("a").join("b.json"));
        let before: Vec<_> = paths.iter().map(|path| settled(path)).collect();
        write(&paths[0], b"x").unwrap();
        let after: Vec<_> = paths.iter().map(|path| settled(path)).collect();
        assert_eq!(before, after);
        assert!(after.iter().all(|path| *path == canonical(&paths[0]).unwrap()), "{after:?}");
    }

    /// The lock keeps its name while another program replaces the file. On Windows a file that is
    /// being replaced has another true path for a moment.
    #[test]
    fn a_file_that_is_replaced_keeps_its_lock() {
        use std::sync::atomic::AtomicBool;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        write(&path, b"x").unwrap();
        let name = settled(&path);
        let done = AtomicBool::new(false);
        let others: std::collections::BTreeSet<PathBuf> = std::thread::scope(|scope| {
            let lookers: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        let mut seen = std::collections::BTreeSet::new();
                        while !done.load(Ordering::Relaxed) {
                            seen.insert(settled(&path));
                        }
                        seen
                    })
                })
                .collect();
            for _ in 0..300 {
                write(&path, b"y").unwrap();
            }
            done.store(true, Ordering::Relaxed);
            lookers.into_iter().flat_map(|looker| looker.join().unwrap()).collect()
        });
        assert_eq!(others.into_iter().collect::<Vec<_>>(), [name]);
    }

    /// AGENT-459, AGENT-282: writing through links keeps them, and the file's rights.
    #[cfg(unix)]
    #[test]
    fn links_and_rights_survive_a_write() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        fs::write(at("real"), "old").unwrap();
        fs::set_permissions(at("real"), fs::Permissions::from_mode(0o600)).unwrap();
        symlink("real", at("middle")).unwrap();
        symlink(at("middle"), at("link")).unwrap();
        write(&at("link"), b"new").unwrap();
        assert!(fs::symlink_metadata(at("link")).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(at("real")).unwrap(), "new");
        assert_eq!(fs::metadata(at("real")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3, "no draft is left");
    }
}
