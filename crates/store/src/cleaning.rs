//! What goes by itself: sessions that were deleted long ago, those nobody used for as long as the
//! person says, and what undo keeps beyond its limits.
//!
//! Everything here can end in the middle, with the program. A session goes with its first file, and
//! what is left of it then is found the next time.

use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use blinkcode_protocol::When;

use crate::{
    ChangeLimits, Result, SessionId, SessionReader, Store, StoreError,
    changes::{self, Standing},
    fsio, meta, project,
    session::{Lock, Paths, planned},
};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone)]
pub struct CleanRules {
    /// How long a deleted session can be brought back.
    pub keep_deleted: Duration,
    /// Delete sessions nobody used for this long. `None`, the default, keeps them all. One with a
    /// name, one that is open and one with a prompt that is still to come stay in any case.
    pub delete_unused_after: Option<Duration>,
    /// Only say what would go.
    pub dry_run: bool,
}

impl Default for CleanRules {
    fn default() -> Self {
        Self { keep_deleted: 30 * DAY, delete_unused_after: None, dry_run: false }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanReport {
    /// Files removed for good.
    pub erased: Vec<SessionId>,
    /// Newly deleted because nobody used them; they can be brought back.
    pub deleted: Vec<SessionId>,
    pub bytes: u64,
}

impl Store {
    /// Remove what is past its time. Run it in the background after the first frame. Does
    /// nothing when the clock has jumped since the last time, or while another program does it.
    pub fn clean(&self, rules: &CleanRules) -> Result<CleanReport> {
        let mut report = CleanReport::default();
        let now = fsio::now_ms();
        let _alone = match Lock::take(&self.sessions().join(".cleaning.lock")) {
            _ if rules.dry_run => None,
            Err(StoreError::InUse { .. }) => return Ok(report),
            other => other.ok(),
        };
        if !rules.dry_run && self.clock_jumped(now) {
            return Ok(report);
        }
        for project in project::folders(&self.sessions()) {
            let dir = self.sessions().join(project.as_str());
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let Ok(name) = entry.file_name().into_string() else { continue };
                let modified = entry.metadata().and_then(|meta| meta.modified()).unwrap_or(SystemTime::now());
                let Some(id) = name.strip_suffix(".jsonl").and_then(|id| id.parse::<SessionId>().ok()) else {
                    let is_old = modified.elapsed().is_ok_and(|age| age > DAY);
                    if !rules.dry_run && is_old && self.is_left_over(&dir, &name) {
                        let _ = fs::remove_file(entry.path()).or_else(|_| fs::remove_dir_all(entry.path()));
                    }
                    continue;
                };
                let paths = Paths::new(dir.clone(), id.clone());
                let since = |at: u64| Duration::from_millis(now.saturating_sub(at));
                let meta = meta::read(&paths);
                if let Some(deleted) = meta.deleted_at {
                    let bytes = paths.size();
                    // One that is open somewhere stays until next time.
                    if since(deleted) > rules.keep_deleted && (rules.dry_run || self.erase(&id).is_ok()) {
                        report.erased.push(id);
                        report.bytes += bytes;
                    }
                    continue;
                }
                let written = modified.duration_since(UNIX_EPOCH).map_or(0, |at| at.as_millis() as u64);
                let used = written.max(meta.brought_back_at.unwrap_or(0));
                if rules.delete_unused_after.is_some_and(|limit| since(used) > limit)
                    && !is_wanted(&paths, &meta, now)
                    && (rules.dry_run || self.delete_unused(&paths).is_ok())
                {
                    report.deleted.push(id);
                }
            }
        }
        report.erased.sort();
        report.deleted.sort();
        Ok(report)
    }

    /// Nobody can open it meanwhile, and one that was opened just now stays.
    fn delete_unused(&self, paths: &Paths) -> Result<()> {
        let _ours = Lock::take(&paths.lock())?;
        self.delete(paths.id())
    }

    /// Whether more time seems to have passed since the last cleaning than is believable, or
    /// less than none. A clock that is wrong by a year must not delete anything. After a long
    /// holiday this only puts it off until the next time.
    fn clock_jumped(&self, now: u64) -> bool {
        const BELIEVABLE: u64 = 14 * DAY.as_millis() as u64;
        let path = self.sessions().join(".cleaned");
        let last = fs::read_to_string(&path).ok().and_then(|text| text.trim().parse::<u64>().ok());
        // Not being able to write it down is no reason not to clean.
        let _ = fsio::replace(&path, now.to_string().as_bytes());
        last.is_some_and(|last| now < last || now - last > BELIEVABLE)
    }

    /// Whether a file is what a crash left of a session that is gone.
    fn is_left_over(&self, dir: &Path, name: &str) -> bool {
        if name.starts_with('.') {
            return name.ends_with(".tmp");
        }
        let Some((id, ending)) = name.split_once('.') else { return false };
        let Ok(id) = id.parse::<SessionId>() else { return false };
        ["meta.json", "big", "idx", "lock", "out"].contains(&ending)
            && !Paths::new(dir.into(), id.clone()).log().exists()
            && (ending != "out" || !self.has_forks(&id))
    }

    /// Forget what undo keeps beyond its limits, and of sessions that are gone, in every project.
    /// The oldest goes first, and nothing of a session that is open. Returns the bytes that are
    /// free now. Run it in the background: whoever works in a project meanwhile waits for one step
    /// of it at most.
    pub fn clean_changes(&self, limits: &ChangeLimits) -> u64 {
        let folders = fs::read_dir(self.data().join("changes")).into_iter().flatten().flatten();
        let clean = |folder: fs::DirEntry| {
            let sessions = self.sessions().join(folder.file_name());
            changes::clean(&folder.path(), limits, &|session| self.standing(&sessions, session))
        };
        // What goes wrong in one project is tried again at the next start.
        folders.map(|folder| clean(folder).unwrap_or(0)).sum()
    }

    /// `sessions` is the folder of the project. Only when that can be read, a session that isn't there
    /// is gone: a disk that is away for a moment must not cost anybody their undo.
    fn standing(&self, sessions: &Path, session: &str) -> Standing {
        let Ok(id) = session.parse::<SessionId>() else { return Standing::Closed };
        if Lock::is_held(&Paths::new(sessions.into(), id.clone()).lock()) {
            return Standing::Open;
        }
        let is_gone = matches!(self.locate(&id), Err(StoreError::NoSuchSession(_)));
        if is_gone && fs::read_dir(sessions).is_ok() { Standing::Gone } else { Standing::Closed }
    }
}

/// Whether a session stays though nobody used it for long.
fn is_wanted(paths: &Paths, meta: &meta::Meta, now: u64) -> bool {
    if meta.title.is_some() || Lock::is_held(&paths.lock()) {
        return true;
    }
    // What can't be read isn't ours to judge.
    let Ok(reader) = SessionReader::open(paths.clone()) else { return true };
    let is_to_come = |schedule: &blinkcode_protocol::Schedule| match schedule.when {
        When::Every { .. } | When::OwnPace => false,
        When::Once => schedule.next.is_some_and(|next| next > now),
        When::Daily { .. } => schedule.until.is_none_or(|until| until > now),
    };
    reader.header().title.is_some() || planned(&reader).is_ok_and(|all| all.iter().any(is_to_come))
}
