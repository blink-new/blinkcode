//! What tells a file or folder from a later one of the same name.

use std::{io, path::Path, time::SystemTime};

/// One file or folder, all of it from a single question to the system. From two, it could be two different ones when
/// somebody swaps the name in between. A link is described itself, and not what it leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnDisk {
    pub device: u64,
    /// Used again once the file is gone.
    pub number: u64,
    /// The number of a user.
    pub owner: u32,
    pub is_folder: bool,
    pub is_link: bool,
    /// `None` when the disk doesn't keep it. Then nobody can tell it from a later one.
    pub born: Option<SystemTime>,
}

impl OnDisk {
    /// Not by `Metadata::created`. In a static program, which is what we publish for Linux, that is always an error.
    #[cfg(target_os = "linux")]
    pub fn at(path: &Path) -> io::Result<Self> {
        use rustix::{
            fs::{AtFlags, CWD, FileType, StatxFlags, makedev, statx},
            io::Errno,
        };

        let wanted = StatxFlags::BASIC_STATS | StatxFlags::BTIME;
        let found = match statx(CWD, path, AtFlags::SYMLINK_NOFOLLOW, wanted) {
            // An old system, or a container that doesn't know the question.
            Err(Errno::NOSYS) => return Self::by_metadata(path),
            found => found?,
        };
        let kind = FileType::from_raw_mode(found.stx_mode.into());
        Ok(Self {
            device: makedev(found.stx_dev_major, found.stx_dev_minor),
            number: found.stx_ino,
            owner: found.stx_uid,
            is_folder: kind == FileType::Directory,
            is_link: kind == FileType::Symlink,
            born: if StatxFlags::from_bits_retain(found.stx_mask).contains(StatxFlags::BTIME) {
                time(found.stx_btime.tv_sec, found.stx_btime.tv_nsec)
            } else {
                None
            },
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn at(path: &Path) -> io::Result<Self> {
        Self::by_metadata(path)
    }

    fn by_metadata(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt as _;

        let about = path.symlink_metadata()?;
        Ok(Self {
            device: about.dev(),
            number: about.ino(),
            owner: about.uid(),
            is_folder: about.is_dir(),
            is_link: about.is_symlink(),
            born: about.created().ok(),
        })
    }
}

/// With its nanoseconds: in whole seconds a file would look older than the command that made it.
#[cfg(target_os = "linux")]
fn time(seconds: i64, nanoseconds: u32) -> Option<SystemTime> {
    let since = std::time::Duration::new(seconds.try_into().ok()?, nanoseconds);
    SystemTime::UNIX_EPOCH.checked_add(since)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_system_says_when_it_was_made() {
        let folder = tempfile::tempdir().unwrap();
        let (place, link) = (folder.path().join("place"), folder.path().join("link"));
        fs::create_dir(&place).unwrap();
        let first = OnDisk::at(&place).unwrap();
        let by_library = OnDisk::by_metadata(&place).unwrap();
        assert_eq!(OnDisk { born: None, ..first }, OnDisk { born: None, ..by_library });
        assert!(first.is_folder && !first.is_link);
        // Nobody has changed it since, so both times are the same, down to the nanosecond.
        #[cfg(target_os = "linux")]
        assert_eq!(first.born, Some(place.metadata().unwrap().modified().unwrap()));
        assert!(first.born.is_some());

        std::os::unix::fs::symlink(&place, &link).unwrap();
        let of_link = OnDisk::at(&link).unwrap();
        assert!(of_link.is_link && !of_link.is_folder && of_link.number != first.number);

        fs::write(place.join("x"), "").unwrap();
        assert_eq!(OnDisk::at(&place).unwrap(), first, "what happens in it changes nothing");
        fs::remove_dir_all(&place).unwrap();
        assert_eq!(OnDisk::at(&place).unwrap_err().kind(), io::ErrorKind::NotFound);
        // The clock for new files moves in steps. Within one, a later folder can have the same number and time.
        let clock = folder.path().join("clock");
        while OnDisk::at(&clock).ok().and_then(|clock| clock.born) <= first.born {
            let _ = fs::remove_file(&clock);
            fs::write(&clock, "").unwrap();
        }
        fs::create_dir(&place).unwrap();
        assert_ne!(OnDisk::at(&place).unwrap(), first, "a later one");
    }
}
