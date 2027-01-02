//! What the commands of a session made in the folders for temporary files, so that it can go again
//! without a question. Those folders are shared with every other program.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

use blinkcode_protocol::{Access, PermissionMode};

/// So long after its start a command may still make what it names.
const LONGEST: Duration = Duration::from_secs(60);

/// Shared by all engines of one session.
#[derive(Debug, Default)]
pub struct Made(Mutex<Known>);

#[derive(Debug, Default)]
struct Known {
    /// What a command that has started says it makes, and since when that command runs.
    begun: Vec<(PathBuf, SystemTime)>,
    /// What was there afterwards and is younger than its command.
    ours: HashMap<PathBuf, Thing>,
    /// The calls that are a question right now because a link of the project leads to another computer, and whether one
    /// of them got its yes. That holds for the session.
    asked: Vec<(PermissionMode, Access)>,
    may_go_there: bool,
}

/// One file or folder. Another one of the same name differs in this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Thing {
    device: u64,
    number: u64,
    born: SystemTime,
}

/// The clock that a file system reads for a new file. On Linux it moves in steps, so another one
/// could be ahead of a folder that is made right after.
pub(crate) fn clock() -> SystemTime {
    #[cfg(target_os = "linux")]
    {
        let now = rustix::time::clock_gettime(rustix::time::ClockId::RealtimeCoarse);
        let (seconds, rest) = (u64::try_from(now.tv_sec), u32::try_from(now.tv_nsec));
        if let (Ok(seconds), Ok(rest)) = (seconds, rest) {
            return SystemTime::UNIX_EPOCH + Duration::new(seconds, rest);
        }
    }
    SystemTime::now()
}

impl Made {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn may_go_there(&self) -> bool {
        self.known().may_go_there
    }

    /// Whether this call is such a question now. The same one can be none the next time, as in the sandbox.
    pub(crate) fn asks_to_go_there(&self, call: (PermissionMode, &Access), is_asked: bool) {
        let mut known = self.known();
        known.asked.retain(|(mode, access)| (*mode, access) != call);
        if is_asked {
            known.asked.push((call.0, call.1.clone()));
        }
    }

    /// This call runs, so a question about it got a yes.
    pub(crate) fn runs(&self, call: (PermissionMode, &Access)) {
        let mut known = self.known();
        known.may_go_there |= known.asked.iter().any(|(mode, access)| (*mode, access) == call);
    }

    /// A command starts now that names these places to make something there.
    pub(crate) fn begins(&self, places: Vec<PathBuf>, now: SystemTime) {
        let mut known = self.known();
        known.look(now);
        // What is there already was made by somebody else, whatever `mkdir -p` says about it.
        let new = places.into_iter().filter(|place| fs::symlink_metadata(place).is_err());
        known.begun.extend(new.map(|place| (place, now)));
    }

    /// Whether this, or the folder it lies in, was made by a command of this session and is still the
    /// same. `place` is where it really is, below one of the folders in `temp`.
    pub(crate) fn has(&self, place: &Path, temp: &[PathBuf]) -> bool {
        let mut known = self.known();
        known.look(clock());
        let is_below = |place: &&Path| temp.iter().any(|temp| place.starts_with(temp) && *place != temp);
        place
            .ancestors()
            .take_while(is_below)
            .any(|place| known.ours.get(place).is_some_and(|ours| thing(place) == Some(*ours)))
    }
}

impl Known {
    fn look(&mut self, now: SystemTime) {
        self.begun.retain(|(place, since)| {
            let found = thing(place).filter(|thing| thing.born >= *since);
            if let Some(found) = found {
                self.ours.insert(place.clone(), found);
            }
            found.is_none() && now.duration_since(*since).is_ok_and(|age| age < LONGEST)
        });
    }
}

/// `None` also for what belongs to somebody else, and where the system doesn't say when it was made.
#[cfg(unix)]
fn thing(place: &Path) -> Option<Thing> {
    let about = blinkcode_config::OnDisk::at(place).ok()?;
    let is_mine = !about.is_link && about.owner == rustix::process::geteuid().as_raw();
    let born = about.born.filter(|_| is_mine)?;
    Some(Thing { device: about.device, number: about.number, born })
}

/// Nothing confines a command there, so deleting is a question anyway.
#[cfg(not(unix))]
fn thing(_place: &Path) -> Option<Thing> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_younger_than_its_command_is_ours() {
        let folder = tempfile::tempdir().unwrap();
        let temp = [folder.path().canonicalize().unwrap()];
        let at = |name: &str| temp[0].join(name);
        let (made, now) = (Made::default(), clock());
        let later = now + Duration::from_secs(3600);

        fs::create_dir(at("before")).unwrap();
        made.begins(["before", "a", "never", "late", "link"].map(at).to_vec(), now);
        for name in ["a", "a/deeper", "unnamed"] {
            fs::create_dir(at(name)).unwrap();
        }
        std::os::unix::fs::symlink(at("unnamed"), at("link")).unwrap();
        assert!(made.has(&at("a"), &temp) && made.has(&at("a/deeper"), &temp));
        for name in ["before", "unnamed", "never", "link", ""] {
            assert!(!made.has(&at(name), &temp), "{name}");
        }
        assert!(!made.has(&temp[0], &temp), "the folder itself");

        // Another one of the same name, made by nobody knows whom.
        fs::create_dir(at("other")).unwrap();
        fs::remove_dir_all(at("a")).unwrap();
        fs::rename(at("other"), at("a")).unwrap();
        assert!(!made.has(&at("a"), &temp));

        // Long after the command has started, a new folder proves nothing about it.
        made.begins(Vec::new(), later);
        fs::create_dir(at("late")).unwrap();
        assert!(!made.has(&at("late"), &temp));
        // One that is older than the command, as a renamed one is.
        made.begins(vec![at("moved")], later);
        fs::rename(at("unnamed"), at("moved")).unwrap();
        assert!(!made.has(&at("moved"), &temp));
    }
}
