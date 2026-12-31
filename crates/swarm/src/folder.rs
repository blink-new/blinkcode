//! A folder in a copy, reached without following a link.
//!
//! A command of the worker can turn a folder into a link at any moment, and we run outside its walls. So
//! nothing is read or written by its name: only through the folder that is open.

use std::{ffi::OsStr, io, path::Path};

/// The content of a file, and what may be done with it.
pub(crate) type Found = (Vec<u8>, std::fs::Permissions);

#[cfg(unix)]
pub(crate) use ours::Folder;

#[cfg(unix)]
mod ours {
    use std::{
        fs::File,
        io::{Read, Write},
        os::unix::fs::PermissionsExt,
        path::Component,
        sync::atomic::{AtomicU64, Ordering::Relaxed},
    };

    use rustix::{
        fs::{AtFlags, CWD, Mode, OFlags, fchmod, mkdirat, openat, renameat, unlinkat},
        io::Errno,
    };

    use super::*;

    const FOLDER: OFlags =
        OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);

    pub(crate) struct Folder(File);

    impl Folder {
        /// The one at `inside`, seen from the root of the copy. What is missing on the way is made when
        /// `make` says so. The root itself is out of the worker's reach.
        pub fn open(root: &Path, inside: &Path, make: bool) -> io::Result<Self> {
            let mut open = openat(CWD, root, FOLDER, Mode::empty())?;
            for part in inside.components() {
                let Component::Normal(name) = part else { return Err(io::ErrorKind::InvalidInput.into()) };
                let next = openat(&open, name, FOLDER, Mode::empty());
                open = match next {
                    Err(Errno::NOENT) if make => match mkdirat(&open, name, Mode::from_raw_mode(0o777)) {
                        Ok(()) | Err(Errno::EXIST) => openat(&open, name, FOLDER, Mode::empty())?,
                        Err(error) => return Err(error.into()),
                    },
                    next => next?,
                };
            }
            Ok(Self(open.into()))
        }

        pub fn read(&self, name: &OsStr) -> io::Result<Found> {
            // Opening a pipe would wait for somebody who writes.
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let mut file = File::from(openat(&self.0, name, flags, Mode::empty())?);
            let about = file.metadata()?;
            if !about.is_file() {
                return Err(io::Error::other("it is no file"));
            }
            let mut content = Vec::new();
            file.read_to_end(&mut content)?;
            Ok((content, about.permissions()))
        }

        /// In one move. Without `like` it is what the system makes of a new file.
        pub fn put(
            &self,
            name: &OsStr,
            content: &[u8],
            like: Option<std::fs::Permissions>,
        ) -> io::Result<()> {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let beside = format!(".{}-{}.blinkcode-tmp", std::process::id(), NEXT.fetch_add(1, Relaxed));
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let mut file = File::from(openat(&self.0, &beside, flags, Mode::from_raw_mode(0o666))?);
            let written = file.write_all(content).and_then(|()| match like {
                // Never the bits that let a file run as somebody else.
                Some(like) => Ok(fchmod(&file, Mode::from_raw_mode((like.mode() & 0o777) as _))?),
                None => Ok(()),
            });
            let put = written.and_then(|()| Ok(renameat(&self.0, &beside, &self.0, name)?));
            put.inspect_err(|_| {
                unlinkat(&self.0, &beside, AtFlags::empty()).ok();
            })
        }

        pub fn remove(&self, name: &OsStr) -> io::Result<()> {
            Ok(unlinkat(&self.0, name, AtFlags::empty())?)
        }
    }
}

/// No command of a worker runs there.
#[cfg(not(unix))]
pub(crate) struct Folder(std::path::PathBuf);

#[cfg(not(unix))]
impl Folder {
    pub fn open(root: &Path, inside: &Path, make: bool) -> io::Result<Self> {
        let folder = root.join(inside);
        if make {
            std::fs::create_dir_all(&folder)?;
        }
        Ok(Self(folder))
    }

    pub fn read(&self, name: &OsStr) -> io::Result<Found> {
        let path = self.0.join(name);
        let about = std::fs::metadata(&path)?;
        if !about.is_file() {
            return Err(io::Error::other("it is no file"));
        }
        Ok((std::fs::read(path)?, about.permissions()))
    }

    pub fn put(&self, name: &OsStr, content: &[u8], like: Option<std::fs::Permissions>) -> io::Result<()> {
        let mut new = tempfile::NamedTempFile::new_in(&self.0)?;
        io::Write::write_all(&mut new, content)?;
        if let Some(like) = like {
            new.as_file().set_permissions(like)?;
        }
        new.persist(self.0.join(name)).map(drop).map_err(|error| error.error)
    }

    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        std::fs::remove_file(self.0.join(name))
    }
}
