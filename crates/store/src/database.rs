//! Opening the databases of ours.
//!
//! SQLite doesn't wait when two make the same new one at once: the second hears "database is
//! locked", however long it may wait for everything else. So one opens it after the other.

use std::{
    fs,
    io::{self, ErrorKind},
    path::Path,
};

use crate::{fsio, session::Lock};

/// Hold this until the connection is set up. Without it, on a full disk or one without locks, two at
/// the same moment can refuse each other. No more.
pub(crate) fn alone(path: &Path) -> Option<Lock> {
    Lock::wait(&path.with_extension("lock")).ok()
}

/// Make the file when there is none, private before anything is in it. One that is there is only
/// looked at: on Unix, closing it would end the locks of every other connection of this program.
pub(crate) fn make(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return fsio::private_file().write(true).create_new(true).open(path).map(drop);
        }
        Err(error) => return Err(error),
    };
    if !meta.is_file() {
        return Err(io::Error::new(ErrorKind::InvalidInput, "not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use crate::{changes::Db, index::Index};

    /// Eight at a time, each with a connection of its own, as programs that start together. Without
    /// the lock, the first round failed each time it was tried.
    fn at_once(open: impl Fn(&std::path::Path) -> Result<(), String> + Sync) {
        for round in 0..10 {
            let place = tempfile::tempdir().unwrap();
            let start = Barrier::new(8);
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| {
                        start.wait();
                        assert_eq!(open(place.path()), Ok(()), "round {round}");
                    });
                }
            });
        }
    }

    #[test]
    fn sessions_that_start_together_share_one_new_history() {
        at_once(|dir| Db::open(dir).map(drop).map_err(|error| error.to_string()));
    }

    #[test]
    fn programs_that_start_together_share_one_new_list() {
        at_once(|dir| Index::new(dir.into()).make().map_err(|error| error.to_string()));
    }

    /// The system lists who holds a lock on which file.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_second_connection_leaves_the_locks_of_the_first() {
        use std::os::unix::fs::MetadataExt;
        let place = tempfile::tempdir().unwrap();
        let first = Db::open(place.path()).unwrap();
        first.fact("any").unwrap();
        let number = std::fs::metadata(place.path().join("undo-v1.sqlite")).unwrap().ino();
        let ours = format!(":{number} ");
        // While others take and let go of locks, a reading of the list can miss some that are there.
        let is_locked = || {
            (0..200).any(|_| {
                std::fs::read_to_string("/proc/locks").unwrap().lines().any(|line| line.contains(&ours))
            })
        };
        assert!(is_locked());
        let second = Db::open(place.path()).unwrap();
        drop(second);
        assert!(is_locked(), "another program could take the database for unused");
        drop(first);
    }
}
