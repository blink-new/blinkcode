//! Which files somebody opened. What a program reads and throws away shows nowhere else.

use std::{
    ffi::OsStr,
    fs, io,
    mem::MaybeUninit,
    os::{fd::OwnedFd, unix::ffi::OsStrExt as _},
    path::{Path, PathBuf},
};

use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};

/// Watches files that are there when it begins, from then on.
pub struct Opened {
    events: OwnedFd,
    folders: Vec<(i32, PathBuf)>,
}

impl Opened {
    /// In this folder and in all below it.
    pub fn below(folder: &Path) -> io::Result<Self> {
        let events = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        let (mut folders, mut open) = (Vec::new(), vec![folder.to_owned()]);
        while let Some(folder) = open.pop() {
            // First the watch and then the look: both only list names.
            for entry in fs::read_dir(&folder)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    open.push(entry.path());
                }
            }
            folders.push((inotify::add_watch(&events, &folder, WatchFlags::OPEN)?, folder));
        }
        Ok(Self { events, folders })
    }

    /// The files that were opened up to now, each once. Folders that were only listed aren't among them.
    pub fn files(&self) -> io::Result<Vec<PathBuf>> {
        let mut buffer = [MaybeUninit::uninit(); 1 << 14];
        let mut events = inotify::Reader::new(&self.events, &mut buffer);
        let mut files = Vec::new();
        loop {
            let event = match events.next() {
                Err(rustix::io::Errno::AGAIN) => break,
                event => event?,
            };
            // Without this a test would be green because nobody looked.
            if event.events().contains(ReadFlags::QUEUE_OVERFLOW) {
                return Err(io::Error::other("more was opened than could be counted"));
            }
            let folder = self.folders.iter().find(|(watch, _)| *watch == event.wd());
            if let (Some((_, folder)), Some(name), false) =
                (folder, event.file_name(), event.events().contains(ReadFlags::ISDIR))
            {
                files.push(folder.join(OsStr::from_bytes(name.to_bytes())));
            }
        }
        files.sort();
        files.dedup();
        Ok(files)
    }
}
