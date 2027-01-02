//! Files that belong to us: private to the person, replaced in one move, never a link.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Milliseconds since 1970. A clock before that counts as 1970.
pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Names this run of the machine, from its start to its end. `None` where it can't be told.
pub(crate) fn this_run() -> Option<String> {
    #[cfg(target_os = "linux")]
    return fs::read_to_string("/proc/sys/kernel/random/boot_id").ok().map(|id| id.trim().to_owned());
    #[cfg(target_vendor = "apple")]
    {
        let mut id = [0u8; 64];
        let mut len = id.len();
        // SAFETY: the name is a C string, `id` has room for `len` bytes, and nothing is set.
        let failed = unsafe {
            libc::sysctlbyname(
                c"kern.bootsessionuuid".as_ptr(),
                id.as_mut_ptr().cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        let text = std::ffi::CStr::from_bytes_until_nul(&id).ok()?.to_str().ok()?;
        (failed == 0 && !text.is_empty()).then(|| text.to_owned())
    }
    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    None
}

/// Unguessable bytes. The system refusing them would be fatal for every program on it.
pub(crate) fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes)
}

/// Whether a program with this number runs. `None` where nobody can say.
#[cfg(unix)]
pub(crate) fn is_running(process: i64) -> Option<bool> {
    let process = rustix::process::Pid::from_raw(i32::try_from(process).ok()?)?;
    match rustix::process::test_kill_process(process) {
        Ok(()) => Some(true),
        // It runs, and belongs to somebody else.
        Err(rustix::io::Errno::PERM) => Some(true),
        Err(_) => Some(false),
    }
}

#[cfg(not(unix))]
pub(crate) fn is_running(_: i64) -> Option<bool> {
    None
}

/// Make a folder only this person can enter, whatever the umask says.
pub(crate) fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path)?.permissions().mode();
        if mode & 0o077 != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

/// What is true of a file now. On Windows the list of a folder has the length and the time from when the file
/// was last closed, and a session is open for hours.
pub(crate) fn metadata_now(entry: &fs::DirEntry) -> io::Result<fs::Metadata> {
    if cfg!(windows) { fs::symlink_metadata(entry.path()) } else { entry.metadata() }
}

/// Windows refuses a file while another program has it open in its own way, such as one that looks for viruses, and
/// while it is replaced. That is over in a moment. It says the same of a file that is closed to us for good, and there
/// may be a folder full of them, so all of them together wait no longer than one.
pub(crate) fn patiently<T>(run: impl Fn() -> io::Result<T>) -> io::Result<T> {
    /// Access denied, sharing violation, lock violation.
    const BUSY: [i32; 3] = [5, 32, 33];
    static WAITS: Waits = Waits(Mutex::new(None));
    loop {
        match run() {
            Err(error)
                if cfg!(windows)
                    && error.raw_os_error().is_some_and(|code| BUSY.contains(&code))
                    && WAITS.may_wait(Instant::now()) =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            other => return other,
        }
    }
}

/// What is in a folder. One that isn't there is empty, and one that can't be read now is an error: nobody may say of it
/// that there is nothing in it.
pub(crate) fn entries(folder: &Path) -> io::Result<Vec<fs::DirEntry>> {
    match patiently(|| fs::read_dir(folder).and_then(Iterator::collect)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        found => found,
    }
}

/// So many short waits in each second, for the whole program.
struct Waits(Mutex<Option<(Instant, u32)>>);

impl Waits {
    const MOST: u32 = 20;

    fn may_wait(&self, now: Instant) -> bool {
        let mut since = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (began, count) = since
            .filter(|(began, _)| now.saturating_duration_since(*began) < Duration::from_secs(1))
            .unwrap_or((now, 0));
        *since = Some((began, count + 1));
        count < Self::MOST
    }
}

/// Options for a file of ours: private, and never through a link.
pub(crate) fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options
}

/// Open a file of ours and take away what others may do with it. A pipe, a device, a folder
/// or a link in its place is refused, and opening one never blocks.
pub(crate) fn open_ours(path: &Path, options: &OpenOptions) -> io::Result<File> {
    // Windows follows links here; a link in our own private folder can only be ours.
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            // A file we may only read, on a disk we may only read, is still worth reading.
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
    }
    Ok(file)
}

/// Opens what a tool saved of its output. Commands may write beside it, so nothing but a regular file counts.
pub fn open_output(path: &Path) -> io::Result<File> {
    open_ours(path, private_file().read(true))
}

/// Replace a whole file: the old one or the new one is there, never a part.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = temporary_beside(path)?;
    let written = (|| {
        let mut file = private_file().write(true).create_new(true).open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
        return written;
    }
    sync_dir(path);
    Ok(())
}

/// A new name in the same folder, which no list of sessions shows.
pub(crate) fn temporary_beside(path: &Path) -> io::Result<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name: String = name.chars().take(60).collect();
    Ok(path.with_file_name(format!(".{name}.{}.tmp", hex(&random::<6>()?))))
}

/// Make a new or renamed name in the folder of `path` survive a power cut. Best effort: some
/// systems can't, and the content is safe either way.
pub(crate) fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(dir) = path.parent().and_then(|dir| File::open(dir).ok()) {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Read exactly `buffer.len()` bytes at `offset`, without moving a shared cursor.
pub(crate) fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_exact_at(file, buffer, offset);
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buffer.len() {
            match file.seek_read(&mut buffer[done..], offset + done as u64)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => done += n,
            }
        }
        Ok(())
    }
}

/// Write all of `bytes` at `offset`.
pub(crate) fn write_at(file: &File, bytes: &[u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::write_all_at(file, bytes, offset);
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < bytes.len() {
            match file.seek_write(&bytes[done..], offset + done as u64)? {
                0 => return Err(io::ErrorKind::WriteZero.into()),
                n => done += n,
            }
        }
        Ok(())
    }
}

/// What went wrong with the disk, for a person.
pub(crate) fn disk_problem(error: &io::Error) -> String {
    use io::ErrorKind::*;
    match error.kind() {
        StorageFull => "the disk is full".into(),
        QuotaExceeded => "disk quota exceeded".into(),
        ReadOnlyFilesystem | PermissionDenied => "can't write to the data folder".into(),
        StaleNetworkFileHandle => "the network drive is unavailable".into(),
        _ => format!("disk error ({error})"),
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder full of files that are closed for good costs no more waiting than one of them.
    #[test]
    fn all_waiting_together_has_an_end() {
        let waits = Waits(Mutex::new(None));
        let now = Instant::now();
        let after =
            |millis| (0..1_000).filter(|_| waits.may_wait(now + Duration::from_millis(millis))).count();
        assert_eq!(after(0), Waits::MOST as usize);
        assert_eq!(after(999), 0);
        assert_eq!(after(1_000), Waits::MOST as usize);
    }

    /// STATE-148, STATE-149, AGENT-478: private whatever the umask or an earlier program left.
    #[cfg(unix)]
    #[test]
    fn our_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ours = dir.path().join("a/b");
        private_dir(&ours).unwrap();
        fs::set_permissions(&ours, fs::Permissions::from_mode(0o777)).unwrap();
        private_dir(&ours).unwrap();
        assert_eq!(fs::metadata(&ours).unwrap().permissions().mode() & 0o777, 0o700);

        let path = ours.join("f");
        fs::write(&path, "x").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        open_ours(&path, private_file().read(true)).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        replace(&path, b"y").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    /// STATE-024, STATE-025, STATE-026, STATE-194: only a regular file is ever opened.
    #[cfg(unix)]
    #[test]
    fn a_pipe_a_device_a_folder_and_a_link_are_refused_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("pipe");
        let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
        // SAFETY: `name` is a valid C string for the length of the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let link = dir.path().join("link");
        let target = dir.path().join("known_hosts");
        fs::write(&target, "keep").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        for path in [&pipe, Path::new("/dev/null"), dir.path(), &link] {
            assert!(open_ours(path, private_file().read(true)).is_err(), "{}", path.display());
        }
        replace(&link, b"new").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    }

    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    #[test]
    fn a_run_of_the_machine_has_a_name() {
        assert!(this_run().is_some_and(|id| id.len() > 20));
        assert_eq!(this_run(), this_run());
    }

    /// STATE-011, STATE-012: an unfinished replacement is never taken for the file.
    #[test]
    fn a_failed_replacement_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("folder");
        fs::create_dir_all(folder.join("inside")).unwrap();
        assert!(replace(&folder, b"x").is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
