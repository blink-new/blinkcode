//! What goes by itself after the start. Sessions nobody uses are deleted only when the person or the
//! company said after how many days, and never before the person was told.

use std::{
    fs, io,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use blinkcode_config::Sessions;
use blinkcode_store::{ChangeLimits, CleanRules, Store};
use jiff::{SignedDuration, Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};
use tokio::task::{JoinHandle, spawn_blocking};

use super::{files::change_limits, saved::Saved};

pub struct Cleaning {
    store: Store,
    limits: ChangeLimits,
    /// Sessions nobody used for so many days go.
    days: Option<u64>,
}

/// What the person has to know before the first sessions go.
#[derive(Debug)]
pub struct Announcement {
    pub words: String,
    file: PathBuf,
    days: u64,
}

/// That it was said, for which number of days, and when.
#[derive(Serialize, Deserialize)]
struct Mark {
    days: u64,
    at: i64,
}

impl Announcement {
    /// From the next start on they go.
    pub fn was_said(self) -> io::Result<()> {
        let mark = Mark { days: self.days, at: Timestamp::now().as_millisecond() };
        fs::write(self.file, serde_json::to_vec(&mark)?)
    }
}

impl Cleaning {
    /// Nothing for a session that leaves no file: its store goes with it.
    pub fn new(saved: &Saved, sessions: &Sessions) -> Option<Self> {
        let days = sessions.keep_days.filter(|days| *days > 0);
        let is_kept = saved.scratch.is_none();
        is_kept.then(|| Self { store: saved.store.clone(), limits: change_limits(sessions), days })
    }

    /// Once in a program, away from everybody who waits. What isn't done when the program ends is
    /// done at the next start.
    pub fn begin(self) -> JoinHandle<Option<Announcement>> {
        static HAS_BEGUN: AtomicBool = AtomicBool::new(false);
        let now = Timestamp::now();
        spawn_blocking(move || {
            if HAS_BEGUN.swap(true, Ordering::Relaxed) {
                return None;
            }
            let announcement = self.sessions(now);
            spawn_blocking(move || self.store.clean_changes(&self.limits));
            announcement
        })
    }

    /// `began` is when this program started: what another one says meanwhile, this person hasn't read.
    fn sessions(&self, began: Timestamp) -> Option<Announcement> {
        let file = self.store.data().join("sessions").join(".announced.json");
        let mark = fs::read(&file).ok().and_then(|text| serde_json::from_slice::<Mark>(&text).ok());
        let mark = mark.filter(|mark| Some(mark.days) == self.days);
        let limit = self.days.map(|days| Duration::from_secs(days.saturating_mul(24 * 60 * 60)));
        let was_told = mark.as_ref().is_some_and(|mark| mark.at < began.as_millisecond());
        // It is tried again at the next start.
        let _ = self
            .store
            .clean(&CleanRules { delete_unused_after: limit.filter(|_| was_told), ..CleanRules::default() });
        let (days, None) = (self.days?, mark) else { return None };
        let rules = CleanRules { delete_unused_after: limit, dry_run: true, ..CleanRules::default() };
        let count = self.store.clean(&rules).ok()?.deleted.len();
        (count > 0).then(|| Announcement { words: words(count, days, began), file, days })
    }
}

fn words(count: usize, days: u64, now: Timestamp) -> String {
    let ago = SignedDuration::from_hours(i64::try_from(days).unwrap_or(i64::MAX).saturating_mul(24));
    let since = now.checked_sub(ago).unwrap_or(Timestamp::MIN).to_zoned_datetime(TimeZone::system()).date();
    let (sessions, they) = if count == 1 {
        ("One session was".to_owned(), "it is")
    } else {
        (format!("{count} sessions were"), "they are")
    };
    format!(
        "{sessions} not used since {since} or longer. sessions.keepDays is {days}, so {they} deleted at the next \
         start. For 30 days after that, `blinkcode sessions undelete` brings one back. A session with a name stays."
    )
}
