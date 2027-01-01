//! The way to a place in a folder where commands can write.
//!
//! A path is looked up anew each time it is used, and can lead elsewhere by then. So we walk there once,
//! follow no link, and do everything from the folder that we hold open.

use std::{
    ffi::{CString, OsString},
    fs::File,
    io::{self, ErrorKind},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
};

use crate::spawn::check;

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
///
/// Not by `File::options`. In a static program `O_PATH` counts as a part of the access mode there, and is left out
/// without a word.
fn open(path: &Path) -> io::Result<File> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: the path outlives the call, and the new number is ours alone.
    unsafe {
        let opened = libc::open(path.as_ptr(), libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC);
        check(opened)?;
        Ok(File::from_raw_fd(opened))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a computer that many share, `/home` can often be crossed and not read.
    #[test]
    fn a_folder_that_can_only_be_crossed_is_on_the_way() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let outer = folder.path().canonicalize().unwrap().join("outer");
        std::fs::create_dir_all(outer.join("inner")).unwrap();
        let rights = |mode| std::fs::set_permissions(&outer, PermissionsExt::from_mode(mode)).unwrap();
        rights(0o311);
        let is_closed = std::fs::read_dir(&outer).is_err();
        let made = Reached::new(&outer.join("inner/new")).and_then(|place| std::fs::create_dir(place.path()));
        rights(0o755);
        made.unwrap();
        assert!(outer.join("inner/new").is_dir());
        assert!(is_closed || unsafe { libc::getuid() } == 0, "or this shows nothing");
    }
}
