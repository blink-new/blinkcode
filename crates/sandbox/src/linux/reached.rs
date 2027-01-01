//! The way to a place in a folder where commands can write.
//!
//! A path is looked up anew each time it is used, and can lead elsewhere by then. So we walk there once,
//! follow no link, and do everything from the folder that we hold open.

use std::{
    ffi::OsString,
    fs::File,
    io::{self, ErrorKind},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
};

pub struct Reached {
    folder: File,
    name: OsString,
}

impl Reached {
    /// The place itself doesn't have to exist. Its path is a real one, so a link on the way is new.
    pub fn new(place: &Path) -> io::Result<Self> {
        let (Some(around), Some(name)) = (place.parent(), place.file_name()) else {
            return Err(ErrorKind::InvalidInput.into());
        };
        let mut reached = Self { folder: open(Path::new("/"))?, name: OsString::new() };
        for part in around.iter().skip(1) {
            part.clone_into(&mut reached.name);
            let next = open(&reached.path())?;
            if next.metadata()?.is_symlink() {
                return Err(io::Error::other("a folder around it became a symbolic link"));
            }
            reached.folder = next;
        }
        name.clone_into(&mut reached.name);
        Ok(reached)
    }

    /// Leads there from the open folder, wherever that is by now. Good for as long as this lives.
    pub fn path(&self) -> PathBuf {
        Path::new("/proc/self/fd").join(self.folder.as_raw_fd().to_string()).join(&self.name)
    }
}

/// Only to start from. That needs no right to read, and a link is opened as what it is.
fn open(path: &Path) -> io::Result<File> {
    File::options().read(true).custom_flags(libc::O_PATH | libc::O_NOFOLLOW).open(path)
}
