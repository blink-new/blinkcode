//! A path of a call, and the one place where it may lead.
//!
//! A command in the background can change what a path leads to at any moment, and we run outside its walls. So
//! where it led when the call was allowed is worked out once, and that place is opened with no link on the way.

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io,
    ops::Deref,
    path::{Path, PathBuf},
};

use crate::paths::real;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    path: PathBuf,
    real: PathBuf,
}

/// The path as it was given, for showing it and for what its name says.
impl Deref for Place {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl Place {
    /// Where it leads now.
    pub fn of(path: PathBuf) -> Self {
        let real = real(&path);
        Self { path, real }
    }

    /// One whose real path is known already.
    pub fn found(real: PathBuf) -> Self {
        Self { path: real.clone(), real }
    }

    pub fn real(&self) -> &Path {
        &self.real
    }

    /// Something that was found below it, on a way without links.
    pub fn below(&self, path: PathBuf) -> Self {
        let real = match path.strip_prefix(&self.path) {
            Ok(rest) if rest.as_os_str().is_empty() => self.real.clone(),
            Ok(rest) => self.real.join(rest),
            Err(_) => path.clone(),
        };
        Self { path, real }
    }

    pub fn open(&self) -> io::Result<File> {
        Opener::default().open(self)
    }
}

/// Opens many files, most of them beside the last one.
#[derive(Default)]
pub struct Opener(Option<(PathBuf, Folder)>);

impl Opener {
    pub fn open(&mut self, place: &Place) -> io::Result<File> {
        let (Some(folder), Some(name)) = (place.real.parent(), place.real.file_name()) else {
            return Err(io::Error::from(io::ErrorKind::IsADirectory));
        };
        if self.0.as_ref().is_none_or(|(last, _)| last != folder) {
            self.0 = Some((folder.to_owned(), Folder::open(folder)?));
        }
        let (_, open) = self.0.as_ref().ok_or(io::ErrorKind::NotFound)?;
        open.file(name)
    }
}

/// An open folder. What is asked of it holds for this one, whatever its name leads to by now.
pub struct Folder {
    #[cfg(unix)]
    open: std::os::fd::OwnedFd,
    #[cfg(not(unix))]
    path: PathBuf,
}

#[cfg(unix)]
mod system {
    use rustix::fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, openat, statat};

    use super::*;

    const FOLDER: OFlags = OFlags::DIRECTORY.union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);

    impl Folder {
        /// By its real path. Fails when there is a link on the way.
        #[cfg(target_vendor = "apple")]
        pub fn open(real: &Path) -> io::Result<Self> {
            // `O_SEARCH`: going through a folder needs no right to list it. `O_NOFOLLOW_ANY`: no part of the
            // path may be a link. The system refuses the latter together with `O_NOFOLLOW`.
            let flags = OFlags::from_bits_retain(0x4000_0000 | 0x2000_0000) | OFlags::DIRECTORY;
            Ok(Self { open: openat(CWD, real, flags | OFlags::CLOEXEC, Mode::empty())? })
        }

        /// By its real path. Fails when there is a link on the way.
        #[cfg(not(target_vendor = "apple"))]
        pub fn open(real: &Path) -> io::Result<Self> {
            // `openat2` could do it at once, and is refused in many containers. Going through a folder needs
            // no right to list it.
            #[cfg(target_os = "linux")]
            let flags = OFlags::PATH | FOLDER;
            #[cfg(not(target_os = "linux"))]
            let flags = OFlags::RDONLY | FOLDER;
            let mut open = openat(CWD, "/", flags, Mode::empty())?;
            for part in real.components() {
                if let std::path::Component::Normal(name) = part {
                    open = openat(&open, name, flags, Mode::empty())?;
                }
            }
            Ok(Self { open })
        }

        pub fn file(&self, name: &OsStr) -> io::Result<File> {
            // Opening a pipe would wait for somebody who writes.
            let flags =
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY;
            Ok(openat(&self.open, name, flags, Mode::empty())?.into())
        }

        pub fn has(&self, name: &OsStr) -> bool {
            statat(&self.open, name, AtFlags::SYMLINK_NOFOLLOW).is_ok()
        }

        /// The names in it, and which of them are folders.
        pub fn names(&self) -> io::Result<Vec<(OsString, bool)>> {
            use std::os::unix::ffi::OsStrExt;
            let mut names = Vec::new();
            // A folder that is only open to go through can't be listed itself.
            let listed = openat(&self.open, ".", OFlags::RDONLY | FOLDER, Mode::empty())?;
            for entry in Dir::new(listed)? {
                let entry = entry?;
                let name = OsStr::from_bytes(entry.file_name().to_bytes());
                if name == "." || name == ".." {
                    continue;
                }
                let kind = match entry.file_type() {
                    FileType::Unknown => statat(&self.open, name, AtFlags::SYMLINK_NOFOLLOW)
                        .map_or(FileType::Unknown, |about| FileType::from_raw_mode(about.st_mode)),
                    known => known,
                };
                names.push((name.to_owned(), kind == FileType::Directory));
            }
            Ok(names)
        }
    }
}

/// No command runs in the background there behind walls that we are not behind.
#[cfg(not(unix))]
mod system {
    use super::*;

    impl Folder {
        pub fn open(real: &Path) -> io::Result<Self> {
            if crate::paths::real(real) != crate::paths::plain(real.to_owned()) {
                return Err(io::Error::other("the path now points to a different location"));
            }
            Ok(Self { path: real.to_owned() })
        }

        pub fn file(&self, name: &OsStr) -> io::Result<File> {
            File::open(self.path.join(name))
        }

        pub fn has(&self, name: &OsStr) -> bool {
            self.path.join(name).symlink_metadata().is_ok()
        }

        pub fn names(&self) -> io::Result<Vec<(OsString, bool)>> {
            let entries = std::fs::read_dir(&self.path)?.flatten();
            Ok(entries
                .map(|entry| (entry.file_name(), entry.file_type().is_ok_and(|kind| kind.is_dir())))
                .collect())
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        io::Read,
        os::unix::fs::{PermissionsExt, symlink},
    };

    use super::*;

    #[test]
    fn no_link_on_the_way_is_followed() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/b/file"), "text").unwrap();
        symlink("file", root.join("a/b/link")).unwrap();
        symlink("a", root.join("way")).unwrap();
        let read = |place: &Place| {
            let mut text = String::new();
            place.open().and_then(|mut file| file.read_to_string(&mut text)).map(|_| text).ok()
        };
        let given = Place::of(root.join("way/b/link"));
        assert_eq!(given.real(), root.join("a/b/file"));
        assert_eq!(read(&given).as_deref(), Some("text"), "a link that was there when it was allowed counts");
        let found = Place::of(root.join("way")).below(root.join("way/b/file"));
        assert_eq!((found.real(), read(&found).as_deref()), (&*root.join("a/b/file"), Some("text")));
        for later in ["way/b/file", "a/b/link"] {
            let real = root.join(later);
            assert_eq!(read(&Place { path: real.clone(), real }), None, "{later}");
        }
        assert!(Folder::open(&root.join("way")).is_err());
        let b = Folder::open(&root.join("a/b")).unwrap();
        let mut names = b.names().unwrap();
        names.sort();
        assert_eq!(names, [("file".into(), false), ("link".into(), false)]);
        assert_eq!(Folder::open(&root.join("a")).unwrap().names().unwrap(), [("b".into(), true)]);
        // A folder that nobody may list still lets one through to a file with a known name.
        let set = |mode| {
            std::fs::set_permissions(root.join("a/b"), std::fs::Permissions::from_mode(mode)).unwrap();
        };
        set(0o111);
        assert_eq!(read(&given).as_deref(), Some("text"));
        set(0o755);
        std::fs::rename(root.join("a/b"), root.join("a/c")).unwrap();
        assert!(b.has("file".as_ref()) && !b.has("other".as_ref()), "it is still the same folder");
    }
}
