//! What a server offered last time, so that it can wait for its first use, and which
//! descriptions the person has let in.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    connection::Era,
    content::create_private,
    offer::{Offer, Seen},
};

const FORMAT: u32 = 1;

/// One file for each entry of a settings file, named after its fingerprint: another command or
/// address is another server.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Memory {
    format: u32,
    saved_at: u64,
    pub(crate) era: Option<Era>,
    pub(crate) offer: Offer,
    pub(crate) seen: Seen,
}

impl Memory {
    pub(crate) fn new(era: Era, offer: Offer, seen: Seen) -> Self {
        Self { format: FORMAT, saved_at: now(), era: Some(era), offer, seen }
    }

    /// `None` when there is none, or none we can read: then the server is asked again.
    pub(crate) fn load(folder: &Path, fingerprint: &str) -> Option<Self> {
        let bytes = fs::read(file(folder, fingerprint)).ok()?;
        let memory: Self = serde_json::from_slice(&bytes).ok()?;
        (memory.format == FORMAT).then_some(memory)
    }

    /// In one move, so that another window never reads half of it.
    pub(crate) fn save(&self, folder: &Path, fingerprint: &str) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let target = file(folder, fingerprint);
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let part = folder.join(format!("{fingerprint}.{}.{count}.part", std::process::id()));
        // Left behind by a crash.
        fs::remove_file(&part).ok();
        io::Write::write_all(&mut create_private(&part)?, &serde_json::to_vec(self)?)?;
        fs::rename(&part, target)
    }

    pub(crate) fn age(&self) -> Duration {
        Duration::from_secs(now().saturating_sub(self.saved_at))
    }
}

fn file(folder: &Path, fingerprint: &str) -> PathBuf {
    folder.join(format!("{fingerprint}.json"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_or_foreign_file_counts_as_none() {
        let folder = tempfile::tempdir().unwrap();
        assert!(Memory::load(folder.path(), "a").is_none());
        let memory = Memory::new(Era::Handshake, Offer::default(), Seen::new());
        memory.save(folder.path(), "a").unwrap();
        memory.save(folder.path(), "a").unwrap();
        assert_eq!(Memory::load(folder.path(), "a").unwrap().era, Some(Era::Handshake));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
        fs::write(folder.path().join("a.json"), "{\"format\":").unwrap();
        assert!(Memory::load(folder.path(), "a").is_none());
        fs::write(folder.path().join("a.json"), r#"{"format":2,"saved_at":0}"#).unwrap();
        assert!(Memory::load(folder.path(), "a").is_none());
    }
}
