//! Reading and changing single files, folders and links of the project.
//!
//! A command can swap a folder for a link at any moment, also between two calls of ours. So
//! every change is made relative to an open folder whose real path was checked after it was
//! opened, and what is read comes from an open file that was checked the same way. A name that
//! was checked is never opened again by its name.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};

use super::FileState;
use crate::fsio;

/// What tells whether a file may have changed, without reading it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Stat {
    pub size: u64,
    /// Nanoseconds since 1970. 0 when it is too fresh to rely on.
    pub modified: i64,
    /// When its name, mode or content last changed; a program can't set it. Unix only.
    pub changed: i64,
    pub number: u64,
    pub mode: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Link,
    Folder,
    /// A pipe, socket or device. Never opened.
    Other,
}

/// What a file has besides its content.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Extra {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<(String, Vec<u8>)>,
}

/// A state with everything needed to bring it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Kept {
    #[serde(flatten)]
    pub state: FileState,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Kept {
    pub const ABSENT: Self =
        Self { state: FileState::Absent, extra: Extra { owner: None, attributes: Vec::new() } };
}

pub(crate) fn kind_of(meta: &fs::Metadata) -> Kind {
    let kind = meta.file_type();
    if kind.is_file() {
        Kind::File
    } else if kind.is_symlink() {
        Kind::Link
    } else if kind.is_dir() {
        Kind::Folder
    } else {
        Kind::Other
    }
}

/// Whether the content is only on a server (iCloud, OneDrive). Reading it would fetch it.
pub(crate) fn is_only_online(meta: &fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        const DATALESS: u32 = 0x4000_0000;
        std::os::macos::fs::MetadataExt::st_flags(meta) & DATALESS != 0
    }
    #[cfg(windows)]
    {
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_OPEN: u32 = 0x4_0000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        let attributes = std::os::windows::fs::MetadataExt::file_attributes(meta);
        attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = meta;
        false
    }
}

pub(crate) fn stat_of(meta: &fs::Metadata) -> Stat {
    let nanos = |time: io::Result<SystemTime>| {
        let since = time.ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
        since.and_then(|d| i64::try_from(d.as_nanos()).ok()).unwrap_or(0)
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Stat {
            size: meta.len(),
            modified: nanos(meta.modified()),
            changed: meta.ctime().wrapping_mul(1_000_000_000).wrapping_add(meta.ctime_nsec()),
            number: meta.ino(),
            mode: meta.mode() & 0o7777,
        }
    }
    #[cfg(not(unix))]
    Stat {
        size: meta.len(),
        modified: nanos(meta.modified()),
        changed: nanos(meta.created()),
        number: 0,
        mode: if meta.permissions().readonly() { 0o444 } else { 0o644 },
    }
}

/// When something happened, seen from a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Age {
    Older,
    Younger,
    /// Too close to it, or the system doesn't say.
    Unknown,
}

/// When a file was made, in nanoseconds since 1970, or 0. Nobody can set this time, as an archive or a copy does with
/// the one that lists show. One that is yet to come is from another clock and says nothing, so that is 0 as well.
pub(crate) fn made(path: &Path, now: i64) -> i64 {
    let made = fs::symlink_metadata(path).and_then(|meta| meta.created()).ok();
    let since = made.and_then(|made| made.duration_since(SystemTime::UNIX_EPOCH).ok());
    let made = since.and_then(|since| i64::try_from(since.as_nanos()).ok()).unwrap_or(0);
    if made > now { 0 } else { made }
}

/// The times of a file, in nanoseconds since 1970.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Stamp {
    /// The one that lists show.
    pub modified: i64,
    /// When anything about it was changed, which nobody can set. Windows has no such time that is easy to ask for, so
    /// there it is the other one.
    pub changed: i64,
}

impl Stamp {
    pub fn of(meta: &fs::Metadata) -> Self {
        let Stat { modified, changed, .. } = stat_of(meta);
        Self { modified, changed: if cfg!(unix) { changed } else { modified } }
    }
}

/// One of these as a time of the system.
pub(crate) fn time_of(nanos: i64) -> Option<SystemTime> {
    let since = u64::try_from(nanos).ok().filter(|since| *since > 0)?;
    Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos(since))
}

const SECOND: i64 = 1_000_000_000;

/// The disk doesn't count in whole seconds.
pub(crate) fn is_exact(time: i64) -> bool {
    time % SECOND != 0
}

pub(crate) fn age(time: i64, moment: i64) -> Age {
    // The clock of a file is a little behind, and some disks count whole or even seconds.
    let (tick, after) = if time % SECOND == 0 { (2 * SECOND, 2 * SECOND) } else { (SECOND / 20, 0) };
    match time {
        0 => Age::Unknown,
        time if time < moment.saturating_sub(tick) => Age::Older,
        time if time >= moment.saturating_add(after) => Age::Younger,
        _ => Age::Unknown,
    }
}

impl Stat {
    /// A file that changed this very moment can change again within the same tick of the
    /// clock. It is read again next time instead of being believed.
    pub fn unless_fresh(mut self, now: SystemTime) -> Self {
        let now = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
        // Some disks count whole or even seconds.
        let tick = if self.modified % 1_000_000_000 == 0 { 2_000_000_000 } else { 50_000_000 };
        if self.modified.max(self.changed) > now.saturating_sub(tick) {
            self.modified = 0;
        }
        self
    }

    pub fn same(&self, other: &Self) -> bool {
        self.modified != 0 && self == other
    }
}

/// The state of something that is no file: what a file holds has to be saved first.
pub(crate) fn state_without_content(path: &Path, kind: Kind, stat: &Stat) -> io::Result<Option<Kept>> {
    let state = match kind {
        Kind::Link => FileState::Link { target: fs::read_link(path)? },
        Kind::Folder => FileState::Folder { mode: stat.mode & 0o777 },
        Kind::File | Kind::Other => return Ok(None),
    };
    Ok(Some(Kept { state, extra: Extra::default() }))
}

/// Open a file for reading, if it is one. Never waits for a pipe and never follows a link.
pub(crate) fn open_file(path: &Path) -> io::Result<(File, fs::Metadata)> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, not_a_file(&meta)));
    }
    Ok((file, meta))
}

/// The same for a file of the project, by its real path. When a folder on the way was swapped for a
/// link, it is refused, whatever lies behind it.
pub(crate) fn open_inside(path: &Path) -> io::Result<(File, fs::Metadata)> {
    let (file, meta) = open_file(path)?;
    if system::is_at(&file, path) {
        return Ok((file, meta));
    }
    // It has another name as well, or was replaced just now. Its folder decides.
    let (parent, name) = (path.parent().unwrap_or(path), path.file_name().unwrap_or_default());
    Folder::open(parent)?.open_file(name)
}

/// The beginning of a file that anybody can have made, such as one of Git's: never more than `most`
/// bytes, and never waiting for a pipe.
pub(crate) fn read_some(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, not_a_file(&meta)));
    }
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn not_a_file(meta: &fs::Metadata) -> &'static str {
    match kind_of(meta) {
        Kind::Folder => "it is a folder",
        Kind::Link => "it is a link",
        _ => "it is a pipe, socket or device, not a file",
    }
}

/// Read a file that nobody changes meanwhile. `None` when somebody keeps doing so.
pub(crate) fn read_steady(path: &Path, most: u64) -> io::Result<Option<(Vec<u8>, Stat, Extra)>> {
    steady(|| open_inside(path), most, || ())
}

/// The same for a file that somebody has opened.
pub(crate) fn read_open(mut file: &File, most: u64) -> io::Result<Option<(Vec<u8>, Stat, Extra)>> {
    let again = || {
        file.rewind()?;
        let meta = file.metadata()?;
        if meta.is_file() {
            Ok((file.try_clone()?, meta))
        } else {
            Err(io::Error::new(io::ErrorKind::InvalidInput, not_a_file(&meta)))
        }
    };
    steady(again, most, || ())
}

/// `seen` runs each time the size is known and nothing has been read yet.
fn steady(
    mut open: impl FnMut() -> io::Result<(File, fs::Metadata)>,
    most: u64,
    mut seen: impl FnMut(),
) -> io::Result<Option<(Vec<u8>, Stat, Extra)>> {
    for _ in 0..3 {
        let (file, meta) = open()?;
        let before = stat_of(&meta);
        if before.size > most {
            return Err(io::Error::new(io::ErrorKind::FileTooLarge, "it is too large"));
        }
        seen();
        let mut bytes = Vec::with_capacity(before.size as usize);
        // One byte more shows that it grew, and a file that never ends does not hold us.
        (&file).take(before.size + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 == before.size && stat_of(&file.metadata()?) == before {
            return Ok(Some((bytes, before, extra_of(&file, &meta))));
        }
    }
    Ok(None)
}

/// Attributes larger than this in total are left behind.
#[cfg(unix)]
const MOST_ATTRIBUTES: usize = 64 * 1024;

#[cfg(unix)]
pub(crate) fn extra_of(file: &File, meta: &fs::Metadata) -> Extra {
    use std::os::unix::fs::MetadataExt;
    let mut names = Vec::with_capacity(4096);
    let mut attributes = Vec::new();
    let mut total = 0;
    if rustix::fs::flistxattr(file, rustix::buffer::spare_capacity(&mut names)).is_ok() {
        for name in names.split(|&b| b == 0).filter_map(|n| std::str::from_utf8(n).ok()) {
            // The system's own marks can't be set by us.
            if name.is_empty() || name == "com.apple.provenance" || name.starts_with("security.") {
                continue;
            }
            let mut value = Vec::with_capacity(MOST_ATTRIBUTES);
            if rustix::fs::fgetxattr(file, name, rustix::buffer::spare_capacity(&mut value)).is_ok() {
                total += value.len();
                if total <= MOST_ATTRIBUTES {
                    attributes.push((name.to_owned(), value));
                }
            }
        }
    }
    Extra { owner: Some((meta.uid(), meta.gid())), attributes }
}

#[cfg(not(unix))]
pub(crate) fn extra_of(_: &File, _: &fs::Metadata) -> Extra {
    Extra::default()
}

/// Where the content of a restored file comes from.
pub(crate) enum Source<'a> {
    Bytes(&'a [u8]),
    /// A clone of ours, which shares its space.
    Clone(&'a Path),
}

/// Copy a file in no time, by sharing its space. Fails where the disk can't do that.
pub(crate) fn clone_file(from: &File, to: &Path) -> io::Result<()> {
    #[cfg(target_vendor = "apple")]
    {
        let (dir, name) = (to.parent().unwrap_or(to), to.file_name().unwrap_or_default());
        rustix::fs::fclonefileat(from, File::open(dir)?, name, rustix::fs::CloneFlags::NOFOLLOW)?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let file = fsio::private_file().write(true).create_new(true).open(to)?;
        rustix::fs::ioctl_ficlone(&file, from).map_err(|e| {
            let _ = fs::remove_file(to);
            e.into()
        })
    }
    #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
    {
        let _ = (from, to);
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// An open folder, and the only way anything in the project is changed.
#[derive(Debug)]
pub(crate) struct Folder {
    path: PathBuf,
    #[cfg(unix)]
    open: File,
    /// New files take the group of the folder and not ours.
    #[cfg(unix)]
    gives_group: bool,
    #[cfg(unix)]
    us: (u32, u32),
}

/// Whether the file was replaced in one move or had to be written over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    Moved,
    WrittenOver,
}

/// The end of the names of our temporary files.
const TEMPORARY: &str = ".blinkcode-tmp";

pub(crate) fn is_temporary(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(TEMPORARY)
}

fn temporary_name(name: &std::ffi::OsStr) -> io::Result<String> {
    let short: String = name.to_string_lossy().chars().take(40).collect();
    Ok(format!(".{short}.{}{TEMPORARY}", fsio::hex(&fsio::random::<6>()?)))
}

#[cfg(unix)]
mod system {
    use std::ffi::OsStr;

    use rustix::fs::{AtFlags, CWD, Gid, Mode, OFlags, Uid, XattrFlags};

    use super::*;

    impl Folder {
        /// Open a folder by its real path.
        pub fn open(path: &Path) -> io::Result<Self> {
            let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let open = File::from(rustix::fs::openat(CWD, path, flags, Mode::empty())?);
            if real_path(&open, path)? != path {
                return Err(io::Error::other("a folder on the way to it was replaced; nothing was changed"));
            }
            let gives_group = std::os::unix::fs::MetadataExt::mode(&open.metadata()?) & 0o2000 != 0
                || cfg!(not(target_os = "linux"));
            let us = (rustix::process::geteuid().as_raw(), rustix::process::getegid().as_raw());
            Ok(Self { path: path.into(), open, gives_group, us })
        }

        /// A file in it for reading, if it is one.
        pub fn open_file(&self, name: &OsStr) -> io::Result<(File, fs::Metadata)> {
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let file = File::from(rustix::fs::openat(&self.open, name, flags, Mode::empty())?);
            let meta = file.metadata()?;
            if !meta.is_file() {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, not_a_file(&meta)));
            }
            Ok((file, meta))
        }

        /// Give a file or a folder in it another mode, also when it is closed to us, and return the
        /// one it had. `None` when `choose` wants no other. A link is never followed.
        pub fn change_mode(
            &self,
            name: &OsStr,
            choose: impl FnOnce(bool, u32) -> Option<u32>,
        ) -> io::Result<Option<u32>> {
            #[cfg(target_os = "linux")]
            let (handle, about) = {
                let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
                let handle = File::from(rustix::fs::openat(&self.open, name, flags, Mode::empty())?);
                let about = rustix::fs::fstat(&handle)?;
                (handle, about)
            };
            #[cfg(not(target_os = "linux"))]
            let about = rustix::fs::statat(&self.open, name, AtFlags::SYMLINK_NOFOLLOW)?;
            let kind = rustix::fs::FileType::from_raw_mode(about.st_mode);
            if !kind.is_file() && !kind.is_dir() {
                return Ok(None);
            }
            #[allow(clippy::useless_conversion, reason = "a Mac has 16 bits for it")]
            let had = u32::from(about.st_mode) & 0o7777;
            let Some(mode) = choose(kind.is_dir(), had) else { return Ok(None) };
            #[cfg(target_os = "linux")]
            {
                use std::os::{fd::AsRawFd, unix::fs::PermissionsExt};
                // The way to the very thing that is open, whatever has its name by now.
                let open = format!("/proc/self/fd/{}", handle.as_raw_fd());
                fs::set_permissions(open, fs::Permissions::from_mode(mode))?;
            }
            #[cfg(not(target_os = "linux"))]
            rustix::fs::chmodat(&self.open, name, Mode::from_raw_mode(mode as _), AtFlags::SYMLINK_NOFOLLOW)?;
            Ok(Some(had))
        }

        /// Put a file of ours here as well, without using space: as a clone, or else as a second
        /// name. Fails when the name is taken.
        pub fn share(&self, name: &OsStr, from: &Path, mode: u32) -> io::Result<()> {
            let file = File::open(from)?;
            #[cfg(target_vendor = "apple")]
            let cloned = rustix::fs::fclonefileat(&file, &self.open, name, rustix::fs::CloneFlags::NOFOLLOW);
            #[cfg(target_os = "linux")]
            let cloned = {
                let create = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
                rustix::fs::openat(&self.open, name, create, Mode::from_raw_mode(0o600)).and_then(|new| {
                    rustix::fs::ioctl_ficlone(&new, &file)
                        .and_then(|()| rustix::fs::fchmod(&new, Mode::from_raw_mode(mode as _)))
                        .inspect_err(|_| {
                            let _ = rustix::fs::unlinkat(&self.open, name, AtFlags::empty());
                        })
                })
            };
            #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
            let cloned: rustix::io::Result<()> = Err(rustix::io::Errno::NOTSUP);
            #[cfg(not(target_os = "linux"))]
            let _ = mode;
            match cloned {
                Ok(()) => Ok(()),
                Err(rustix::io::Errno::EXIST) => Err(io::ErrorKind::AlreadyExists.into()),
                Err(_) => Ok(rustix::fs::linkat(CWD, from, &self.open, name, AtFlags::empty())?),
            }
        }

        pub fn put(
            &self,
            name: &OsStr,
            source: &Source,
            mode: u32,
            extra: &Extra,
            sync: bool,
            before_writing_over: &dyn Fn() -> io::Result<()>,
        ) -> io::Result<Way> {
            let temporary = temporary_name(name)?;
            match self.put_beside(&temporary, source, mode, extra, sync) {
                Ok(()) => {
                    rustix::fs::renameat(&self.open, &temporary, &self.open, name).map_err(|e| {
                        let _ = rustix::fs::unlinkat(&self.open, &temporary, AtFlags::empty());
                        io::Error::from(e)
                    })?;
                    Ok(Way::Moved)
                }
                Err(e) => {
                    let _ = rustix::fs::unlinkat(&self.open, &temporary, AtFlags::empty());
                    // The folder takes no new files, or the owner can't be kept. The file
                    // itself may still be ours to write.
                    if e.kind() != io::ErrorKind::PermissionDenied || self.stat(name)?.is_none() {
                        return Err(e);
                    }
                    before_writing_over()?;
                    self.write_over(name, source, sync)?;
                    Ok(Way::WrittenOver)
                }
            }
        }

        /// Put a whole file where nothing is: never a part of one, and never over another.
        pub fn put_whole(&self, name: &OsStr, source: &Source, mode: u32) -> io::Result<()> {
            let temporary = temporary_name(name)?;
            let put = self.put_beside(&temporary, source, mode, &Extra::default(), true).and_then(|()| {
                match rustix::fs::linkat(&self.open, &temporary, &self.open, name, AtFlags::empty()) {
                    // Some disks know no second names.
                    Err(rustix::io::Errno::PERM | rustix::io::Errno::NOTSUP)
                        if self.stat(name)?.is_none() =>
                    {
                        Ok(rustix::fs::renameat(&self.open, &temporary, &self.open, name)?)
                    }
                    other => Ok(other?),
                }
            });
            let _ = rustix::fs::unlinkat(&self.open, &temporary, AtFlags::empty());
            put
        }

        /// Put a file where nothing is, under its own name from the start. Faster for many,
        /// but a crash can leave the beginning of one.
        pub fn put_new(&self, name: &OsStr, source: &Source, mode: u32, extra: &Extra) -> io::Result<()> {
            let name = name.to_str().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
            self.put_beside(name, source, mode, extra, false).inspect_err(|e| {
                if e.kind() != io::ErrorKind::AlreadyExists {
                    let _ = rustix::fs::unlinkat(&self.open, name, AtFlags::empty());
                }
            })
        }

        fn put_beside(
            &self,
            name: &str,
            source: &Source,
            mode: u32,
            extra: &Extra,
            sync: bool,
        ) -> io::Result<()> {
            let create = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let private = Mode::from_raw_mode(0o600);
            let file = match source {
                Source::Bytes(bytes) => {
                    let mut file = File::from(rustix::fs::openat(&self.open, name, create, private)?);
                    file.write_all(bytes)?;
                    file
                }
                Source::Clone(from) => {
                    let mut from = File::open(from)?;
                    #[cfg(target_vendor = "apple")]
                    let cloned =
                        rustix::fs::fclonefileat(&from, &self.open, name, rustix::fs::CloneFlags::NOFOLLOW)
                            .and_then(|()| {
                                let flags = OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
                                rustix::fs::openat(&self.open, name, flags, Mode::empty())
                            })
                            .map(File::from);
                    #[cfg(target_os = "linux")]
                    let cloned = rustix::fs::openat(&self.open, name, create, private).and_then(|file| {
                        rustix::fs::ioctl_ficlone(&file, &from)?;
                        Ok(File::from(file))
                    });
                    #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
                    let cloned: io::Result<File> = Err(io::ErrorKind::Unsupported.into());
                    match cloned {
                        Ok(file) => file,
                        Err(_) => {
                            let _ = rustix::fs::unlinkat(&self.open, name, AtFlags::empty());
                            let mut file = File::from(rustix::fs::openat(&self.open, name, create, private)?);
                            io::copy(&mut from, &mut file)?;
                            file
                        }
                    }
                }
            };
            if let Some((user, group)) = extra.owner {
                // Only one of our own, in a folder that hands on no group, is known to be right.
                let known = !self.gives_group && (user, group) == self.us;
                let now = if known { None } else { Some(rustix::fs::fstat(&file)?) };
                if now.is_some_and(|now| (now.st_uid, now.st_gid) != (user, group)) {
                    rustix::fs::fchown(&file, Some(Uid::from_raw(user)), Some(Gid::from_raw(group)))?;
                }
            }
            for (name, value) in &extra.attributes {
                // Some belong to a system or a disk that is not this one.
                let _ = rustix::fs::fsetxattr(&file, name.as_str(), value, XattrFlags::empty());
            }
            // Never the bits that let a file run as somebody else.
            rustix::fs::fchmod(&file, Mode::from_raw_mode((mode & 0o777) as _))?;
            if sync {
                rustix::fs::fsync(&file)?;
            }
            Ok(())
        }

        fn write_over(&self, name: &OsStr, source: &Source, sync: bool) -> io::Result<()> {
            let flags = OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let mut file = File::from(rustix::fs::openat(&self.open, name, flags, Mode::empty())?);
            file.set_len(0)?;
            match source {
                Source::Bytes(bytes) => file.write_all(bytes)?,
                Source::Clone(from) => {
                    io::copy(&mut File::open(from)?, &mut file)?;
                }
            }
            if sync {
                rustix::fs::fsync(&file)?;
            }
            Ok(())
        }

        pub fn stat(&self, name: &OsStr) -> io::Result<Option<(Kind, Stat)>> {
            // The same numbers as `stat_of`, by the same way, so that they can be compared.
            match fs::symlink_metadata(self.path.join(name)) {
                Ok(meta) => Ok(Some((kind_of(&meta), stat_of(&meta)))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            }
        }

        /// Whether we could write to the file as it is.
        pub fn may_write(&self, name: &OsStr) -> bool {
            rustix::fs::accessat(&self.open, name, rustix::fs::Access::WRITE_OK, AtFlags::empty()).is_ok()
        }

        pub fn link(&self, name: &OsStr, target: &Path) -> io::Result<()> {
            let temporary = temporary_name(name)?;
            rustix::fs::symlinkat(target, &self.open, &temporary)?;
            rustix::fs::renameat(&self.open, &temporary, &self.open, name).map_err(|e| {
                let _ = rustix::fs::unlinkat(&self.open, &temporary, AtFlags::empty());
                e.into()
            })
        }

        pub fn remove(&self, name: &OsStr) -> io::Result<()> {
            Ok(rustix::fs::unlinkat(&self.open, name, AtFlags::empty())?)
        }

        pub fn make_folder(&self, name: &OsStr, mode: u32) -> io::Result<()> {
            // Ours to fill until the end; the mode it had comes last.
            rustix::fs::mkdirat(&self.open, name, Mode::from_raw_mode((mode & 0o777 | 0o700) as _))?;
            Ok(())
        }

        /// Only an empty one.
        pub fn remove_folder(&self, name: &OsStr) -> io::Result<()> {
            Ok(rustix::fs::unlinkat(&self.open, name, AtFlags::REMOVEDIR)?)
        }

        pub fn set_mode(&self, name: &OsStr, mode: u32) -> io::Result<()> {
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let wanted = mode & 0o777;
            let mode = Mode::from_raw_mode(wanted as _);
            match rustix::fs::openat(&self.open, name, flags, Mode::empty()) {
                Ok(file) => Ok(rustix::fs::fchmod(file, mode)?),
                // Not even readable by us, which is what may have to change.
                Err(e) => match self.change_mode(name, |_, _| Some(wanted)) {
                    Ok(Some(_)) => Ok(()),
                    _ => Err(e.into()),
                },
            }
        }

        pub fn sync(&self) {
            // The names in it. The contents were forced to the disk already.
            let _ = rustix::fs::fsync(&self.open);
        }
    }

    /// Whether an open file or folder is what this real path names.
    pub(super) fn is_at(open: &File, path: &Path) -> bool {
        real_path(open, path).is_ok_and(|real| real == path)
    }

    /// Where an open folder really is.
    fn real_path(open: &File, asked: &Path) -> io::Result<PathBuf> {
        #[cfg(target_vendor = "apple")]
        {
            use std::os::unix::ffi::OsStringExt;
            let _ = asked;
            Ok(std::ffi::OsString::from_vec(rustix::fs::getpath(open)?.into_bytes()).into())
        }
        #[cfg(not(target_vendor = "apple"))]
        {
            use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
            if let Ok(path) = fs::read_link(format!("/proc/self/fd/{}", open.as_raw_fd())) {
                return Ok(path);
            }
            // Without /proc: the path still leads to the folder that is open.
            let real = asked.canonicalize()?;
            let (now, ours) = (fs::metadata(&real)?, open.metadata()?);
            if (now.dev(), now.ino()) == (ours.dev(), ours.ino()) { Ok(real) } else { Ok(PathBuf::new()) }
        }
    }
}

#[cfg(not(unix))]
mod system {
    use std::ffi::OsStr;

    use super::*;

    /// Commands have no sandbox here that they could leave through a folder.
    pub(super) fn is_at(_: &File, path: &Path) -> bool {
        let Some(parent) = path.parent() else { return false };
        crate::project::real(parent).is_ok_and(|real| real == crate::project::plain(parent.into()))
    }

    impl Folder {
        pub fn open(path: &Path) -> io::Result<Self> {
            if crate::project::real(path)? != crate::project::plain(path.into()) {
                return Err(io::Error::other("a folder on the way to it was replaced; nothing was changed"));
            }
            Ok(Self { path: path.into() })
        }

        pub fn open_file(&self, name: &OsStr) -> io::Result<(File, fs::Metadata)> {
            open_file(&self.path.join(name))
        }

        pub fn share(&self, name: &OsStr, from: &Path, _: u32) -> io::Result<()> {
            fs::hard_link(from, self.path.join(name))
        }

        pub fn put(
            &self,
            name: &OsStr,
            source: &Source,
            mode: u32,
            _: &Extra,
            sync: bool,
            _: &dyn Fn() -> io::Result<()>,
        ) -> io::Result<Way> {
            let (path, temporary) = (self.path.join(name), self.path.join(temporary_name(name)?));
            let put = || {
                let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
                match source {
                    Source::Bytes(bytes) => file.write_all(bytes)?,
                    Source::Clone(from) => {
                        io::copy(&mut File::open(from)?, &mut file)?;
                    }
                }
                if sync {
                    file.sync_all()?;
                }
                drop(file);
                // A file that can't be written to can't be replaced either.
                if path.exists() {
                    self.set_mode(name, 0o644)?;
                }
                patiently(|| fs::rename(&temporary, &path))?;
                self.set_mode(name, mode)
            };
            put().map_err(|e| {
                let _ = fs::remove_file(&temporary);
                e
            })?;
            Ok(Way::Moved)
        }

        pub fn stat(&self, name: &OsStr) -> io::Result<Option<(Kind, Stat)>> {
            match fs::symlink_metadata(self.path.join(name)) {
                Ok(meta) => Ok(Some((kind_of(&meta), stat_of(&meta)))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            }
        }

        pub fn put_whole(&self, name: &OsStr, source: &Source, mode: u32) -> io::Result<()> {
            // Taking the name first keeps it from everybody else.
            drop(fs::File::create_new(self.path.join(name))?);
            self.put(name, source, mode, &Extra::default(), true, &|| Ok(())).map(|_| ()).inspect_err(|_| {
                let _ = fs::remove_file(self.path.join(name));
            })
        }

        pub fn may_write(&self, name: &OsStr) -> bool {
            fs::metadata(self.path.join(name)).is_ok_and(|meta| !meta.permissions().readonly())
        }

        pub fn link(&self, name: &OsStr, target: &Path) -> io::Result<()> {
            #[cfg(windows)]
            {
                let to = self.path.join(name);
                if self.path.join(target).is_dir() {
                    std::os::windows::fs::symlink_dir(target, to)
                } else {
                    std::os::windows::fs::symlink_file(target, to)
                }
            }
            #[cfg(not(windows))]
            {
                let _ = (name, target);
                Err(io::ErrorKind::Unsupported.into())
            }
        }

        pub fn remove(&self, name: &OsStr) -> io::Result<()> {
            let path = self.path.join(name);
            // A link to a folder is removed like a folder here.
            fs::remove_file(&path).or_else(|e| {
                let link = fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_symlink());
                if link { fs::remove_dir(&path) } else { Err(e) }
            })
        }

        pub fn make_folder(&self, name: &OsStr, _: u32) -> io::Result<()> {
            fs::create_dir(self.path.join(name))
        }

        pub fn remove_folder(&self, name: &OsStr) -> io::Result<()> {
            fs::remove_dir(self.path.join(name))
        }

        pub fn set_mode(&self, name: &OsStr, mode: u32) -> io::Result<()> {
            let path = self.path.join(name);
            let meta = fs::metadata(&path)?;
            if !meta.is_file() {
                return Ok(());
            }
            let mut permissions = meta.permissions();
            permissions.set_readonly(mode & 0o200 == 0);
            fs::set_permissions(path, permissions)
        }

        pub fn sync(&self) {}
    }
}

/// Try again for a moment. Windows keeps a deleted name taken for as long as some other
/// program, often a virus scanner, looks at it.
pub(crate) fn patiently<T>(run: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let waits = if cfg!(windows) { 100 } else { 0 };
    for _ in 0..waits {
        match run() {
            Err(e) if matches!(e.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            other => return other,
        }
    }
    run()
}

/// Put a file of ours into a folder of the person as a new one.
pub(crate) fn put_new_file(path: &Path, from: &Path) -> io::Result<()> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty());
    let folder = Folder::open(&crate::project::real(parent.unwrap_or(Path::new(".")))?)?;
    folder.put_whole(name, &Source::Clone(from), 0o600)
}

/// Force everything that was written to the disk of `path`, at once instead of file by file.
pub(crate) fn sync_all(path: &Path) {
    #[cfg(target_os = "linux")]
    if let Ok(folder) = File::open(path)
        && rustix::fs::syncfs(folder).is_ok()
    {
        return;
    }
    let _ = path;
    #[cfg(unix)]
    rustix::fs::sync();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Some network disks and FAT count whole or even seconds, and round up or down. Then nobody can tell for all of them.
    #[test]
    fn a_time_close_to_a_moment_says_nothing() {
        const S: i64 = 1_000_000_000;
        let moment = 1_000 * S + S / 2;
        for (time, wanted) in [
            (moment - S, Age::Older),
            (moment - 60_000_000, Age::Older),
            (moment - 5_000_000, Age::Unknown),
            (moment, Age::Younger),
            (moment + 1, Age::Younger),
            (0, Age::Unknown),
            (998 * S, Age::Older),
            (999 * S, Age::Unknown),
            (1_000 * S, Age::Unknown),
            (1_001 * S, Age::Unknown),
            (1_002 * S, Age::Unknown),
            (1_003 * S, Age::Younger),
        ] {
            assert_eq!(age(time, moment), wanted, "{}", time - moment);
        }
    }

    /// STATE-095: a file that never stops growing doesn't hold us, and is not taken for whole.
    #[test]
    fn a_growing_file_is_not_read_for_ever() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        fs::write(&path, "start").unwrap();
        let size = || fs::metadata(&path).unwrap().len();
        let grow = || {
            let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
            file.write_all(&[b'x'; 100]).unwrap();
        };
        // It grows under every look: after three we give up, and take no half of it.
        assert!(steady(|| open_file(&path), 1 << 30, grow).unwrap().is_none());
        assert_eq!(size(), 305);
        // It grows once more and then stands still.
        let mut once = Some(grow);
        let read = steady(|| open_file(&path), 1 << 30, || once.take().into_iter().for_each(|grow| grow()));
        let (bytes, stat, _) = read.unwrap().unwrap();
        assert_eq!((bytes.len() as u64, stat.size, size()), (405, 405, 405));
        let path = crate::project::real(&path).unwrap();
        assert!(read_steady(&path, 3).is_err());
        assert!(read_steady(&path, 1 << 30).unwrap().is_some());
    }
}
