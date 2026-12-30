use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read as _},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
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
            command.arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
            match tokio::time::timeout(Duration::from_secs(30), command.output()).await {
                Ok(Ok(output)) => break output,
                // Another thread started a program while we wrote this one, and holds it for a moment.
                Ok(Err(error)) if error.kind() == io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Ok(Err(error)) => return Err(UpdateError::DoesNotRun(error.to_string())),
                Err(_) => return Err(UpdateError::DoesNotRun("it did not answer".into())),
            }
        };
        let said = String::from_utf8_lossy(&output.stdout);
        if output.status.success() && said.split_whitespace().any(|word| word == version.to_string()) {
            return Ok(());
        }
        let said: String = said.trim().chars().filter(|c| !c.is_control()).take(80).collect();
        Err(UpdateError::DoesNotRun(format!("it should be {version} and says \"{said}\"")))
    }

    /// From here on the next start uses the new program. The one that runs keeps its own file.
    pub(crate) fn put_in_place(self, program: &Path) -> Result<(), UpdateError> {
        #[cfg(windows)]
        {
            // A running program can't be replaced, but it can be moved out of the way.
            let old = program.with_file_name(format!(".blinkcode-old-{}.exe", std::process::id()));
            remove_old_ones(program);
            fs::rename(program, &old).map_err(|error| file_error(program, error))?;
            if let Err(error) = fs::rename(&self.path, program) {
                fs::rename(&old, program).map_err(|error| file_error(&old, error))?;
                return Err(file_error(program, error));
            }
            Ok(())
        }
        #[cfg(unix)]
        fs::rename(&self.path, program).map_err(|error| file_error(program, error))
    }
}

impl Drop for NewProgram {
    fn drop(&mut self) {
        // Gone already when it was put in place.
        let _ = fs::remove_file(&self.path);
    }
}

/// Those that still run can't be deleted, and are deleted the next time.
#[cfg(windows)]
fn remove_old_ones(program: &Path) {
    let Some(entries) = program.parent().and_then(|folder| fs::read_dir(folder).ok()) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(".blinkcode-old-") {
            let _ = fs::remove_file(entry.path());
        }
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
                    return Err(UpdateError::Unreadable("the program is far larger than it can be".into()));
                }
                file.sync_all().map_err(|error| file_error(&new.path, error))?;
                return Ok(new);
            }
        }
        Err(UpdateError::Unreadable("there is no program in the package".into()))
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

/// Keeps a copy of the program that is about to be replaced. There is one at a time, and its name
/// holds its version, so the two can't disagree.
pub(crate) fn keep(folder: &Path, program: &Path, version: &Version) -> Result<(), UpdateError> {
    let waiting = folder.join(format!("waiting-{}", std::process::id()));
    let kept = folder.join(format!("{KEPT}{version}{}", std::env::consts::EXE_SUFFIX));
    let result = fs::copy(program, &waiting).and_then(|_| fs::rename(&waiting, &kept));
    result.map_err(|error| {
        let _ = fs::remove_file(&waiting);
        file_error(&kept, error)
    })?;
    for (_, path) in all_kept(folder).into_iter().filter(|(_, path)| *path != kept) {
        // One too many does no harm.
        let _ = fs::remove_file(path);
    }
    Ok(())
}

const KEPT: &str = "before-";

pub(crate) fn kept(folder: &Path) -> Option<(Version, PathBuf)> {
    // Two are there only when an update was killed at the last moment. The younger one counts.
    all_kept(folder)
        .into_iter()
        .max_by_key(|(_, path)| fs::metadata(path).and_then(|data| data.modified()).ok())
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
