//! One program writes a session at a time.
//!
//! The lock is one of the operating system on an open file. It ends with the program that
//! holds it, however that ends, so there is no stale lock to judge by a process number. Only a
//! child that the program was starting at its end can hold it a moment longer.

use std::{
    fs::{File, TryLockError},
    io::{self, Read, Seek, Write},
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

use crate::{Result, StoreError, fsio};

/// A child has every open file of ours until it runs its own program. So a script that starts the next
/// `blinkcode` right after the last one would be refused now and then.
const FOR_A_CHILD: Duration = Duration::from_millis(500);
/// Somebody who only looks whether it is taken holds it for much less than this.
const FOR_A_LOOK: Duration = Duration::from_millis(50);

/// How the file names its holder.
const NAMED: &str = "process ";

#[derive(Debug)]
pub(crate) struct Lock {
    _file: File,
}

impl Lock {
    /// Like [`take`](Self::take), for whoever comes right after the program that had it. As long as that
    /// program runs nobody waits for it: it has the lock for good. Its number says no more than that.
    pub fn take_after_a_moment(path: &Path) -> Result<Self> {
        let since = Instant::now();
        loop {
            let holder = match Self::take(path) {
                Err(StoreError::InUse { holder }) => holder,
                tried => return tried,
            };
            let patience = if can_end_soon(holder.as_deref()) { FOR_A_CHILD } else { FOR_A_LOOK };
            if since.elapsed() >= patience {
                return Err(StoreError::InUse { holder });
            }
            sleep(Duration::from_millis(5));
        }
    }

    /// Take the lock, or say who has it.
    pub fn take(path: &Path) -> Result<Self> {
        let mut file = fsio::open_ours(path, fsio::private_file().read(true).write(true).create(true))
            .map_err(StoreError::io(path))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                let mut holder = String::new();
                // Windows hides a locked file's content. The name of the holder is a courtesy.
                let known = file.read_to_string(&mut holder).is_ok() && !holder.trim().is_empty();
                return Err(StoreError::InUse {
                    holder: known.then(|| holder.trim().chars().take(80).collect()),
                });
            }
            Err(TryLockError::Error(e)) if e.kind() == io::ErrorKind::Unsupported => {
                return Err(StoreError::LockUnsupported);
            }
            Err(TryLockError::Error(e)) => return Err(StoreError::io(path)(e)),
        }
        // Only for the message above, so a full disk doesn't matter.
        let _ = file
            .set_len(0)
            .and_then(|()| file.rewind())
            .and_then(|()| write!(file, "{NAMED}{}", std::process::id()));
        Ok(Self { _file: file })
    }

    /// Whether some program has it. A disk that can't lock says no.
    pub fn is_held(path: &Path) -> bool {
        fsio::open_ours(path, fsio::private_file().read(true))
            .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }

    /// Wait for a lock that is only ever held for a moment.
    pub fn wait(path: &Path) -> Result<Self> {
        let file = fsio::open_ours(path, fsio::private_file().read(true).write(true).create(true))
            .map_err(StoreError::io(path))?;
        match file.lock() {
            // Without locks two renames at the same moment could undo one of them. No more.
            Err(e) if e.kind() != io::ErrorKind::Unsupported => Err(StoreError::io(path)(e)),
            _ => Ok(Self { _file: file }),
        }
    }
}

/// Whether only a child can still have it: the program that took it is gone, or it is this one.
fn can_end_soon(holder: Option<&str>) -> bool {
    let number = holder.and_then(|name| name.strip_prefix(NAMED)?.parse::<u32>().ok());
    number
        .is_some_and(|number| number == std::process::id() || fsio::is_running(number.into()) == Some(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// STATE-013, STATE-014, STATE-015, STATE-159, AGENT-479: held by an open file, never by a number.
    #[test]
    fn a_lock_ends_with_its_holder_and_ignores_what_a_dead_one_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.lock");
        std::fs::write(&path, "process 1").unwrap();
        let held = Lock::take(&path).unwrap();
        let refused = Lock::take(&path).unwrap_err();
        assert!(matches!(refused, StoreError::InUse { .. }), "{refused}");
        #[cfg(unix)]
        assert!(refused.to_string().contains(&format!("process {}", std::process::id())), "{refused}");
        drop(held);
        Lock::take(&path).unwrap();
    }

    /// The last program has ended, and a child it was just starting still has its files open.
    #[test]
    #[cfg(unix)]
    fn a_lock_that_ends_in_a_moment_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.lock");
        let held = Lock::take(&path).unwrap();
        std::thread::scope(|scope| {
            let next = scope.spawn(|| Lock::take_after_a_moment(&path).map(drop));
            sleep(Duration::from_millis(50));
            drop(held);
            next.join().unwrap().unwrap();
        });
    }

    /// A second window hears at once that the first one has the session.
    #[test]
    #[cfg(unix)]
    fn nobody_waits_for_a_program_that_runs() {
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        gone.wait().unwrap();
        let named = |number: u32| can_end_soon(Some(&format!("{NAMED}{number}")));
        assert!(named(gone.id()) && named(std::process::id()));
        assert!(!named(std::os::unix::process::parent_id()));
        assert!(!can_end_soon(None) && !can_end_soon(Some("somebody")));
    }
}
