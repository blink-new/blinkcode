//! Copies files and folders so that the copy shares nothing with the original. Where the disk can
//! let two files share their space until one changes (APFS, Btrfs, XFS), the system does so by
//! itself, and a large folder costs almost nothing.

use std::{fs, io, path::Path, sync::Mutex, thread};

/// More threads than this don't make a disk faster.
const THREADS: usize = 8;

/// Copies a file, a link or a whole folder. What is there already stays as it is. A link is
/// copied as a link and never followed.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let about = fs::symlink_metadata(from)?;
    if !about.is_dir() {
        return copy_one(from, to, about.file_type());
    }
    // Folders are made here, one after the other, and their files by several threads.
    let files = Mutex::new(Vec::new());
    let mut folders = vec![(from.to_owned(), to.to_owned())];
    while let Some((from, to)) = folders.pop() {
        fs::create_dir_all(&to)?;
        for entry in fs::read_dir(&from)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let target = to.join(entry.file_name());
            if kind.is_dir() {
                folders.push((entry.path(), target));
            } else {
                files.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((
                    entry.path(),
                    target,
                    kind,
                ));
            }
        }
    }
    let next = || files.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop();
    let work = || {
        while let Some((from, to, kind)) = next() {
            copy_one(&from, &to, kind)?;
        }
        Ok(())
    };
    thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS).map(|_| scope.spawn(work)).collect();
        let ended = |thread: thread::ScopedJoinHandle<'_, _>| {
            thread.join().unwrap_or_else(|_| Err(io::Error::other("copying stopped")))
        };
        threads.into_iter().try_for_each(ended)
    })
}

fn copy_one(from: &Path, to: &Path, kind: fs::FileType) -> io::Result<()> {
    if fs::symlink_metadata(to).is_ok() {
        return Ok(());
    }
    if kind.is_symlink() {
        return link(from, to);
    }
    if !kind.is_file() {
        // A socket or a pipe belongs to a running program and means nothing in a copy.
        return Ok(());
    }
    match fs::copy(from, to) {
        // It went away in the meantime, as files of running programs do.
        Err(error) if error.kind() == io::ErrorKind::NotFound && !from.exists() => Ok(()),
        done => done.map(drop),
    }
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

/// Making links needs a right on Windows that most people don't have. A copy without the link is
/// better than none.
#[cfg(windows)]
fn link(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let target = fs::read_link(from)?;
    let made = if from.is_dir() { symlink_dir(target, to) } else { symlink_file(target, to) };
    made.or_else(|error| if error.raw_os_error() == Some(1314) { Ok(()) } else { Err(error) })
}
