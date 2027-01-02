use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read as _},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

use flate2::read::GzDecoder;
use semver::Version;

use crate::{UpdateError, file_error};

const PROGRAM: &str = if cfg!(windows) { "blinkcode.exe" } else { "blinkcode" };
const LARGEST_PROGRAM: u64 = 500 * 1024 * 1024;

pub(crate) fn lock(folder: &Path) -> Result<File, UpdateError> {
    fs::create_dir_all(folder).map_err(|error| file_error(folder, error))?;
    let path = folder.join("lock");
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path);
    let file = file.map_err(|error| file_error(&path, error))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(UpdateError::Busy),
        Err(TryLockError::Error(error)) => Err(file_error(&path, error)),
    }
}

/// How long a scanner for viruses may hold a program that it has just seen. Windows refuses to move
/// or delete it meanwhile.
const LONGEST_SCAN: Duration = Duration::from_secs(10);

/// Tries again as long as another program has the file open.
pub(crate) fn once_free<T>(mut step: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let since = Instant::now();
    loop {
        match step() {
            Err(error) if is_held(&error) && since.elapsed() < LONGEST_SCAN => {
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

/// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`. A program that runs answers with another
/// error, which waiting doesn't change. No other system refuses for this reason.
fn is_held(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

/// The new program as a complete file beside the old one, so that one rename puts it in place.
pub(crate) struct NewProgram {
    path: PathBuf,
}

impl NewProgram {
    fn beside(program: &Path) -> Result<(Self, File), UpdateError> {
        // The ending stays, because Windows runs only what ends in `.exe`.
        let path = program.with_file_name(format!(
            ".blinkcode-new-{}{}",
            std::process::id(),
            std::env::consts::EXE_SUFFIX
        ));
        // Left behind by an update that was killed.
        let _ = fs::remove_file(&path);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o755);
        match options.open(&path) {
            Ok(file) => Ok((Self { path }, file)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                Err(UpdateError::ReadOnly { path: program.into() })
            }
            Err(error) => Err(file_error(&path, error)),
        }
    }

    /// Starts it once: a file for another system, or one that misses a library, shows it here.
    pub(crate) async fn must_run(&self, version: &Version) -> Result<(), UpdateError> {
        let mut tries = 0;
        let output = loop {
            let mut command = tokio::process::Command::new(&self.path);
            command.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
            command.kill_on_drop(true);
            match tokio::time::timeout(Duration::from_secs(30), async {
                blinkcode_api::Start::start(&mut command)?.wait_with_output().await
            })
            .await
            {
                Ok(Ok(output)) => break output,
                // Another thread started a program while we wrote this one, and holds it for a moment.
                Ok(Err(error)) if error.kind() == io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Ok(Err(error)) => return Err(UpdateError::DoesNotRun(error.to_string())),
                Err(_) => return Err(UpdateError::DoesNotRun("no response after 30 s".into())),
            }
        };
        let said = String::from_utf8_lossy(&output.stdout);
        if output.status.success() && said.split_whitespace().any(|word| word == version.to_string()) {
            return Ok(());
        }
        let said: String = said.trim().chars().filter(|c| !c.is_control()).take(80).collect();
        Err(UpdateError::DoesNotRun(format!("expected version {version}, got \"{said}\"")))
    }

    /// From here on the next start uses the new program. The one that runs keeps its own file.
    pub(crate) fn put_in_place(self, program: &Path) -> Result<(), UpdateError> {
        crate::at("ready");
        let placed = once_free(|| fs::rename(&self.path, program));
        #[cfg(windows)]
        let placed = placed.or_else(|_| crate::swap::in_two_steps(&self.path, program));
        placed.map_err(|error| file_error(program, error))
    }
}

impl Drop for NewProgram {
    fn drop(&mut self) {
        // Gone already when it was put in place.
        let _ = fs::remove_file(&self.path);
    }
}

/// What updates that were killed left beside the program. Call it under the lock: then nobody
/// else is at work. A program that still runs can't be deleted, and is deleted the next time.
pub(crate) fn clear_leftovers(program: &Path) {
    let Some(entries) = program.parent().and_then(|folder| fs::read_dir(folder).ok()) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if [".blinkcode-new-", ".blinkcode-old-"].iter().any(|ours| name.to_string_lossy().starts_with(ours))
        {
            let _ = fs::remove_file(entry.path());
        }
    }
    #[cfg(windows)]
    if program.exists() {
        crate::swap::remove_way_back(program);
    }
}

pub(crate) fn check_writable(program: &Path) -> Result<(), UpdateError> {
    NewProgram::beside(program).map(drop)
}

/// Takes only the program out of the package, by its name, whatever else is in there.
pub(crate) async fn unpack_beside(program: &Path, packed: Vec<u8>) -> Result<NewProgram, UpdateError> {
    let program = program.to_owned();
    let work = move || {
        let mut archive = tar::Archive::new(GzDecoder::new(&packed[..]));
        let damaged = |error: io::Error| UpdateError::Unreadable(format!("the package is damaged ({error})"));
        for entry in archive.entries().map_err(damaged)? {
            let entry = entry.map_err(damaged)?;
            let wanted = entry.header().entry_type().is_file()
                && entry.path().map_err(damaged)?.file_name().is_some_and(|name| name == PROGRAM);
            if wanted {
                let (new, mut file) = NewProgram::beside(&program)?;
                let copied = io::copy(&mut entry.take(LARGEST_PROGRAM), &mut file).map_err(damaged)?;
                if copied == LARGEST_PROGRAM {
                    return Err(UpdateError::Unreadable("the executable exceeds the size limit".into()));
                }
                file.sync_all().map_err(|error| file_error(&new.path, error))?;
                return Ok(new);
            }
        }
        Err(UpdateError::Unreadable("the package doesn't contain the executable".into()))
    };
    tokio::task::spawn_blocking(work).await.map_err(|error| UpdateError::Unreadable(error.to_string()))?
}

pub(crate) fn copy_beside(program: &Path, from: &Path) -> Result<NewProgram, UpdateError> {
    let (new, mut file) = NewProgram::beside(program)?;
    let mut source = File::open(from).map_err(|error| file_error(from, error))?;
    io::copy(&mut source, &mut file)
        .and_then(|_| file.sync_all())
        .map_err(|error| file_error(&new.path, error))?;
    Ok(new)
}

/// Keeps a copy of the program that is about to be replaced, with its version in the name. Older
/// copies stay until the new program is in place: see [`forget_older`].
pub(crate) fn keep(folder: &Path, program: &Path, version: &Version) -> Result<(), UpdateError> {
    let waiting = folder.join(format!("waiting-{}", std::process::id()));
    let kept = kept_path(folder, version);
    once_free(|| fs::copy(program, &waiting)).and_then(|_| once_free(|| fs::rename(&waiting, &kept))).map_err(
        |error| {
            let _ = fs::remove_file(&waiting);
            file_error(&kept, error)
        },
    )
}

pub(crate) fn forget_older(folder: &Path, version: &Version) {
    let kept = kept_path(folder, version);
    for (_, path) in all_kept(folder).into_iter().filter(|(_, path)| *path != kept) {
        // One too many does no harm.
        let _ = fs::remove_file(path);
    }
}

const KEPT: &str = "before-";

fn kept_path(folder: &Path, version: &Version) -> PathBuf {
    folder.join(format!("{KEPT}{version}{}", std::env::consts::EXE_SUFFIX))
}

/// The version to go back to. After an update that was killed the current one can be there too,
/// and an older one; the current one is no way back, and of the others the younger counts.
pub(crate) fn kept(folder: &Path, current: &Version) -> Option<(Version, PathBuf)> {
    let others = all_kept(folder).into_iter().filter(|(version, _)| version != current);
    others.max_by_key(|(_, path)| fs::metadata(path).and_then(|data| data.modified()).ok())
}

fn all_kept(folder: &Path) -> Vec<(Version, PathBuf)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version = name.strip_prefix(KEPT)?.strip_suffix(std::env::consts::EXE_SUFFIX)?;
            Some((Version::parse(version).ok()?, entry.path()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test may panic")]

    use super::*;

    /// A scanner for viruses holds the program for a moment. It lets go right after the first
    /// refusal here, so the test needs no clock.
    #[cfg(windows)]
    #[test]
    fn a_file_that_somebody_holds_is_moved_once_it_is_free() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir().unwrap();
        let (program, moved) = (folder.path().join("a.exe"), folder.path().join("b.exe"));
        fs::write(&program, "program").unwrap();
        let mut holder = Some(fs::OpenOptions::new().read(true).share_mode(0).open(&program).unwrap());
        let mut refusals = Vec::new();
        once_free(|| {
            fs::rename(&program, &moved).inspect_err(|error| {
                refusals.push(error.raw_os_error());
                holder = None;
            })
        })
        .unwrap();
        assert_eq!(refusals, [Some(32)]);
        assert_eq!(fs::read_to_string(&moved).unwrap(), "program");
    }

    /// Everything else is said at once: waiting changes nothing about it.
    #[test]
    fn another_failure_is_not_waited_for() {
        let mut tries = 0;
        let refused = once_free(|| -> io::Result<()> {
            tries += 1;
            Err(io::ErrorKind::PermissionDenied.into())
        });
        assert_eq!((refused.unwrap_err().kind(), tries), (io::ErrorKind::PermissionDenied, 1));
    }
}
