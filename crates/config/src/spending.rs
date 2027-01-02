//! What all sessions of this computer spend, by day and month, and the limits on it.
//!
//! The sums are in one small file that every program changes under a lock. What a call costs at
//! least and at most is written down before it is sent. The limits hold the most while it runs, so no
//! two sessions cross one together. The least counts when its program was killed in the middle.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use jiff::{ToSpan, ZonedDateTime, civil::Date};
use serde::{Deserialize, Serialize};

use crate::{
    Budget, Config,
    files::{self, Unread},
};

/// Its name in the data folder.
const FILE: &str = "spending.json";
const LARGEST: u64 = 4 << 20;
/// From this share of a limit on the person is told.
const NEARLY: f64 = 0.8;
/// Where nobody can tell whether its program still lives, a call that is older may have died with it, and nobody
/// waits for it.
const STILL_RUNS: i64 = 10 * 60 * 1000;
/// Then what was set aside counts as spent for good.
const NEVER_SETTLED: i64 = 24 * 60 * 60 * 1000;
/// By number and not by age: a clock that jumps ahead must not make us forget today.
const MOST_DAYS: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Period {
    Day,
    Month,
}

impl Period {
    fn first_day(self, today: Date) -> Date {
        match self {
            Self::Day => today,
            Self::Month => today.first_of_month(),
        }
    }

    /// When it begins anew, on this computer's clock.
    fn end(self, now: &ZonedDateTime) -> Option<ZonedDateTime> {
        let next = match self {
            Self::Day => now.date().tomorrow().ok()?,
            Self::Month => now.date().first_of_month().checked_add(1.month()).ok()?,
        };
        next.to_zoned_datetime(now.time_zone().clone()).ok()
    }

    fn name(self) -> &'static str {
        match self {
            Self::Day => "a day",
            Self::Month => "a month",
        }
    }

    fn now(self) -> &'static str {
        match self {
            Self::Day => "today",
            Self::Month => "this month",
        }
    }

    /// Its limit among all the others.
    fn of(self) -> fn(&Budget) -> Option<f64> {
        match self {
            Self::Day => |budget| budget.day_usd,
            Self::Month => |budget| budget.month_usd,
        }
    }

    /// The setting a person can change.
    fn key(self) -> &'static str {
        match self {
            Self::Day => "budget.dayUsd",
            Self::Month => "budget.monthUsd",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpendingLimit {
    pub period: Period,
    pub usd: f64,
    /// The company's file, when the limit is the company's.
    pub by_company: Option<String>,
}

impl Config {
    /// The limits for a day and a month that count now: of each the smallest.
    pub fn spending_limits(&self) -> Vec<SpendingLimit> {
        let budget = &self.settings().budget;
        [(Period::Day, budget.day_usd), (Period::Month, budget.month_usd)]
            .into_iter()
            .filter_map(|(period, usd)| {
                let usd = usd?;
                let company =
                    self.companys_limit(period.key(), period.of()).filter(|(limit, _)| *limit <= usd);
                Some(SpendingLimit { period, usd, by_company: company.map(|(_, source)| source) })
            })
            .collect()
    }

    /// The company limits what is spent, in a session, a day or a month. Then only it says what a model
    /// costs: with a price of one's own a limit could be made to last forever.
    pub fn has_companys_limit(&self) -> bool {
        let of_periods = [Period::Day, Period::Month].map(|period| (period.key(), period.of()));
        let of_session: fn(&Budget) -> Option<f64> = |budget| budget.session_usd;
        let all = of_periods.into_iter().chain([("budget.sessionUsd", of_session)]);
        all.into_iter().any(|(key, of)| self.companys_limit(key, of).is_some())
    }

    fn companys_limit(&self, key: &str, of: fn(&Budget) -> Option<f64>) -> Option<(f64, String)> {
        let by_policy = self.policy().sources().iter();
        let by_policy =
            by_policy.filter_map(|source| Some((of(&source.policy.spending)?, source.name.clone())));
        let theirs = self.explain(key).into_iter();
        let theirs = theirs.filter(|found| found.origin.level == crate::Level::Company);
        let by_settings =
            theirs.filter_map(|found| Some((found.value.as_f64()?, found.origin.file.display().to_string())));
        by_policy.chain(by_settings).min_by(|a, b| a.0.total_cmp(&b.0))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Day {
    /// Billionths of a dollar, so that many small sums add up exactly.
    nano: u64,
    /// Calls whose price nobody knows.
    #[serde(default)]
    uncounted: u64,
}

/// Money for a call that is on its way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Waiting {
    id: String,
    /// The least it costs. So much is spent when its program was killed.
    nano: u64,
    /// The most it can cost, which the limits hold while it runs. Version 0.1.2 doesn't know this, reads the
    /// book all the same, and leaves it out when it writes.
    #[serde(default)]
    most: u64,
    /// Milliseconds since 1970.
    at: i64,
    day: Date,
    /// The file that its program keeps locked, see [`Alive`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    program: Option<String>,
    /// Whether that program lives, looked up whenever the book is read. `None` when nobody can tell.
    #[serde(skip)]
    lives: Option<bool>,
}

impl Waiting {
    fn runs(&self, now: i64) -> bool {
        self.lives.unwrap_or((0..STILL_RUNS).contains(&(now - self.at)))
    }
}

/// A file that a program keeps locked for as long as it lives. The system lets go of it, however the program ends: so
/// whoever gets the lock knows that it is gone. The number of its process wouldn't do. Those are used again, and
/// nobody outside a container knows the ones in it.
#[derive(Debug)]
struct Alive {
    name: String,
    path: PathBuf,
    _file: File,
}

/// The files that this very program keeps locked. Nobody asks the system about these: on a network disk a program
/// can get its own lock a second time, and lose it when it closes the second handle.
static OURS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn ours() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    OURS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Alive {
    fn drop(&mut self) {
        ours().remove(&self.path);
    }
}

impl Alive {
    const START: &str = "spending-";

    /// `None` where the disk knows no locks. Only while the book is locked: nobody may find the file before it is.
    fn begin(locks: &Path, id: &str) -> Option<Self> {
        let name = format!("{}{id}.lock", Self::START);
        let path = locks.join(&name);
        let file = OpenOptions::new().create_new(true).read(true).write(true).open(&path).ok()?;
        if file.try_lock().is_err() {
            drop(file);
            let _ = fs::remove_file(path);
            return None;
        }
        ours().insert(path.clone());
        Some(Self { name, path, _file: file })
    }

    fn lives(locks: &Path, name: &str) -> Option<bool> {
        // It comes from a file, and must not lead anywhere else.
        if !name.starts_with(Self::START) || name.contains(['/', '\\']) {
            return None;
        }
        let path = locks.join(name);
        if ours().contains(&path) {
            return Some(true);
        }
        let file = OpenOptions::new().read(true).write(true).open(path).ok()?;
        match file.try_lock() {
            Ok(()) => Some(false),
            Err(TryLockError::WouldBlock) => Some(true),
            Err(TryLockError::Error(_)) => None,
        }
    }

    /// Takes away the files of programs that are gone, but for those that a call in the book still needs.
    fn sweep(locks: &Path, waiting: &[Waiting]) {
        for file in fs::read_dir(locks).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let is_needed = waiting.iter().any(|call| call.program.as_ref() == Some(&name));
            if !is_needed && Self::lives(locks, &name) == Some(false) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Book {
    #[serde(default)]
    days: BTreeMap<Date, Day>,
    #[serde(default)]
    waiting: Vec<Waiting>,
}

impl Book {
    /// All that was spent since then, and also what was written down for later days: whoever sets
    /// the clock back has spent it all the same. The second sum is for calls that still run.
    fn since(&self, first: Date, now: i64) -> (Day, u64) {
        let mut all = Day::default();
        for day in self.days.range(first..).map(|(_, day)| day) {
            all.nano = all.nano.saturating_add(day.nano);
            all.uncounted += day.uncounted;
        }
        let mut running = 0u64;
        for call in self.waiting.iter().filter(|call| call.day >= first) {
            if call.runs(now) {
                running = running.saturating_add(call.nano.max(call.most));
            } else {
                all.nano = all.nano.saturating_add(call.nano);
            }
        }
        (all, running)
    }

    fn tidy(&mut self, today: Date, now: i64) {
        let (left, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|call| (now - call.at).abs() < NEVER_SETTLED);
        self.waiting = left;
        for call in gone {
            let day = self.days.entry(call.day).or_default();
            day.nano = day.nano.saturating_add(call.nano);
        }
        // A clock that was a year ahead must not take from every day until then.
        if let Ok(far) = today.checked_add(1.year()) {
            for (_, late) in self.days.split_off(&far) {
                let day = self.days.entry(today).or_default();
                day.nano = day.nano.saturating_add(late.nano);
                day.uncounted += late.uncounted;
            }
        }
        while self.days.len() > MOST_DAYS {
            self.days.pop_first();
        }
    }
}

/// Whether a call may be made.
#[derive(Debug)]
pub enum Room {
    Yes(SetAside),
    /// Calls that still run stand in the way, as the text says. When they end there may be room.
    Wait(String),
    /// Why not, until when, and what helps.
    No(String),
}

/// What was spent on this computer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Totals {
    pub today_usd: f64,
    pub month_usd: f64,
    /// Calls of this month whose price nobody knows. They are in neither sum.
    pub uncounted: u64,
}

type Clock = Arc<dyn Fn() -> ZonedDateTime + Send + Sync>;

/// The count of this computer. Every call may take as long as the disk does.
pub struct Spending {
    data: PathBuf,
    file: PathBuf,
    clock: Clock,
    /// One thread of this program at a time, before the programs take turns.
    turn: Mutex<()>,
    /// From the first call on. `None` inside where the disk knows no locks.
    alive: Mutex<Option<Option<Alive>>>,
    /// What this session has said already.
    told: Mutex<HashSet<(Period, Date, &'static str)>>,
}

impl std::fmt::Debug for Spending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spending").field("file", &self.file).finish_non_exhaustive()
    }
}

impl Spending {
    pub fn new(data: &Path) -> Arc<Self> {
        Self::with_clock(data, Arc::new(ZonedDateTime::now))
    }

    fn with_clock(data: &Path, clock: Clock) -> Arc<Self> {
        let (turn, alive, told) = (Mutex::default(), Mutex::default(), Mutex::default());
        Arc::new(Self { data: data.into(), file: data.join(FILE), clock, turn, alive, told })
    }

    /// Sets aside the most a call can cost, or says why it can't be made. It costs at least `least_usd`, and
    /// `None` is one whose price nobody knows. `takes` says how much of the free money it takes.
    pub fn set_aside(
        self: &Arc<Self>,
        limits: &[SpendingLimit],
        least_usd: Option<f64>,
        takes: impl FnOnce(f64) -> f64,
    ) -> Room {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let least = nano(least_usd.unwrap_or_default());
        let now = (self.clock)();
        let at = now.timestamp().as_millisecond();
        let id = format!("{}-{count}-{at}", std::process::id());
        let unknown = least_usd.is_none().then(|| limits.iter().find(|limit| limit.by_company.is_some()));
        if let Some(limit) = unknown.flatten() {
            return Room::No(format!(
                "Nobody knows the price of this model, so the limit of {} for {} can't be kept. {} Choose a model with a price.",
                dollars(limit.usd),
                limit.period.name(),
                set_by(limit),
            ));
        }
        let (mut room, mut most) = (None, least);
        let ours = self.name();
        let done = self.change(|book| {
            // What costs nothing crosses no limit.
            if least_usd != Some(0.0)
                && let Some(answer) =
                    limits.iter().find_map(|limit| in_the_way(book, limit, least, &now, ours.as_deref()))
            {
                room = Some(answer);
                return;
            }
            if least_usd.is_some() {
                let free = |limit: &SpendingLimit| {
                    let (spent, running) = book.since(limit.period.first_day(now.date()), at);
                    nano(limit.usd).saturating_sub(spent.nano.saturating_add(running))
                };
                let free = limits.iter().map(free).min().map_or(f64::INFINITY, usd);
                most = nano(takes(free)).max(least);
            }
            let (day, program) = (now.date(), self.lock_of_ours(&id, &book.waiting));
            book.waiting.push(Waiting { id: id.clone(), nano: least, most, at, day, program, lives: None });
        });
        match (done, room) {
            (_, Some(room)) => room,
            (Err(why), None) if !limits.is_empty() => {
                Room::No(format!("The limit on spending can't be kept, so nothing is sent: {why}"))
            }
            // Without a limit a broken count is no reason to stop working.
            _ => {
                let usd = (!limits.is_empty() && least_usd.is_some()).then(|| usd(most));
                Room::Yes(SetAside { spending: Arc::clone(self), usd, id, is_open: true })
            }
        }
    }

    fn locks(&self) -> PathBuf {
        self.data.join("locks")
    }

    /// That of the file which this one keeps locked, from its first call on.
    fn name(&self) -> Option<String> {
        let alive = self.alive.lock().unwrap_or_else(PoisonError::into_inner);
        alive.as_ref().and_then(Option::as_ref).map(|ours| ours.name.clone())
    }

    fn lock_of_ours(&self, id: &str, waiting: &[Waiting]) -> Option<String> {
        let mut alive = self.alive.lock().unwrap_or_else(PoisonError::into_inner);
        let ours = alive.get_or_insert_with(|| {
            Alive::sweep(&self.locks(), waiting);
            Alive::begin(&self.locks(), id)
        });
        ours.as_ref().map(|ours| ours.name.clone())
    }

    /// Of calls that have ended. What one that runs will cost, nobody knows yet.
    pub fn totals(&self) -> io::Result<Totals> {
        let now = (self.clock)();
        let at = now.timestamp().as_millisecond();
        let book = self.read()?;
        let (today, _) = book.since(now.date(), at);
        let (month, _) = book.since(now.date().first_of_month(), at);
        Ok(Totals { today_usd: usd(today.nano), month_usd: usd(month.nano), uncounted: month.uncounted })
    }

    fn read(&self) -> io::Result<Book> {
        let content = match files::read(&self.file, LARGEST) {
            Ok(content) => content,
            Err(Unread::Missing) => return Ok(Book::default()),
            Err(Unread::Unusable(why)) => {
                return Err(io::Error::other(format!("{}: {why}", self.file.display())));
            }
        };
        // Starting again at nothing would give the limit a second time.
        let mut book: Book = serde_json::from_slice(&content.bytes)
            .map_err(|error| io::Error::other(format!("{} is damaged: {error}", self.file.display())))?;
        let locks = self.locks();
        for call in &mut book.waiting {
            call.lives = call.program.as_deref().and_then(|name| Alive::lives(&locks, name));
        }
        Ok(book)
    }

    fn change(&self, work: impl FnOnce(&mut Book)) -> io::Result<()> {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        files::locked(&self.data, &self.file, || {
            let old = self.read()?;
            let mut new = old.clone();
            work(&mut new);
            if new == old {
                return Ok(());
            }
            files::write_quickly(&self.file, serde_json::to_string(&new)?.as_bytes())
        })
    }

    /// What the person should hear after a call, each once in its period.
    fn news(&self, book: &Book, limits: &[SpendingLimit], now: &ZonedDateTime) -> Vec<String> {
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        let mut news = Vec::new();
        for limit in limits {
            let first = limit.period.first_day(now.date());
            let (spent, _) = book.since(first, now.timestamp().as_millisecond());
            let share = usd(spent.nano) / limit.usd;
            if share >= NEARLY && told.insert((limit.period, first, "nearly")) {
                news.push(format!(
                    "{:.0}% of the limit for {} is spent: {} of {} on this computer {}.",
                    (share * 100.0).floor(),
                    limit.period.name(),
                    in_words(spent.nano),
                    dollars(limit.usd),
                    limit.period.now(),
                ));
            }
            if spent.uncounted > 0 && told.insert((limit.period, first, "uncounted")) {
                news.push(format!(
                    "Calls whose price nobody knows are not in the limit for {}: {} so far {}.",
                    limit.period.name(),
                    spent.uncounted,
                    limit.period.now(),
                ));
            }
        }
        news
    }
}

/// Money set aside for one call. Dropping it without a price gives it back.
#[derive(Debug)]
pub struct SetAside {
    /// How much it is. `None` when no limit holds, or nobody knows the price.
    pub usd: Option<f64>,
    spending: Arc<Spending>,
    id: String,
    is_open: bool,
}

impl SetAside {
    /// Counts the finished call. Returns what the person should hear now.
    pub fn settle(mut self, limits: &[SpendingLimit], cost_usd: Option<f64>) -> Vec<String> {
        self.is_open = false;
        let now = (self.spending.clock)();
        let mut news = Vec::new();
        let done = self.spending.change(|book| {
            // The day it began: its money was set aside there.
            let day = book.waiting.iter().position(|call| call.id == self.id);
            let day = day.map_or_else(|| now.date(), |at| book.waiting.swap_remove(at).day);
            let day = book.days.entry(day).or_default();
            match cost_usd {
                Some(cost) => day.nano = day.nano.saturating_add(nano(cost)),
                None => day.uncounted += 1,
            }
            book.tidy(now.date(), now.timestamp().as_millisecond());
            news = self.spending.news(book, limits, &now);
        });
        if let Err(why) = done
            && !limits.is_empty()
        {
            news.push(format!("What this call cost couldn't be written down: {why}"));
        }
        news
    }
}

impl Drop for SetAside {
    fn drop(&mut self) {
        if self.is_open {
            // When that fails it counts as spent, which is the careful side.
            let _ = self.spending.change(|book| book.waiting.retain(|call| call.id != self.id));
        }
    }
}

fn in_the_way(
    book: &Book,
    limit: &SpendingLimit,
    nano_usd: u64,
    now: &ZonedDateTime,
    ours: Option<&str>,
) -> Option<Room> {
    let (spent, running) = book.since(limit.period.first_day(now.date()), now.timestamp().as_millisecond());
    let most = nano(limit.usd);
    let at = now.timestamp().as_millisecond();
    let others_run =
        book.waiting.iter().any(|call| call.runs(at) && (ours.is_none() || call.program.as_deref() != ours));
    if spent.nano < most && spent.nano.saturating_add(running).saturating_add(nano_usd) <= most {
        return None;
    }
    if spent.nano < most && spent.nano.saturating_add(nano_usd) <= most {
        return Some(Room::Wait(format!(
            "Only {} of {}'s {} is left, so this waits for {} call to end",
            in_words(most - spent.nano),
            limit.period.now(),
            dollars(limit.usd),
            if others_run { "another session's" } else { "another agent's" },
        )));
    }
    let next = if nano_usd > 0 {
        format!(", and the next call costs at least {}", in_words(nano_usd))
    } else {
        String::new()
    };
    let end = limit.period.end(now).map(|end| end.strftime("%A, %-d %B, %H:%M").to_string());
    let help = if limit.by_company.is_some() {
        "Then the work can go on where it stopped.".into()
    } else {
        format!(
            "Then, or with a higher `{}` in your settings, the work goes on where it stopped.",
            limit.period.key()
        )
    };
    Some(Room::No(format!(
        "The limit of {} for {} is reached: {} was spent on this computer {}{next}. {} It holds until {}. {help}",
        dollars(limit.usd),
        limit.period.name(),
        in_words(spent.nano),
        limit.period.now(),
        set_by(limit),
        end.unwrap_or_else(|| "the next one".into()),
    )))
}

fn set_by(limit: &SpendingLimit) -> String {
    match &limit.by_company {
        Some(source) => format!("Your company set it, in {source}."),
        None => "You set it.".into(),
    }
}

fn nano(usd: f64) -> u64 {
    (usd * 1e9).round().max(0.0) as u64
}

fn usd(nano: u64) -> f64 {
    nano as f64 / 1e9
}

fn dollars(usd: f64) -> String {
    format!("${usd:.2}")
}

/// A sum above nothing is never shown as nothing.
fn in_words(nano: u64) -> String {
    match nano {
        0 => "$0".into(),
        1..10_000_000 => format!("${:.4}", usd(nano).max(0.0001)),
        _ => dollars(usd(nano)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer whose clock the test sets.
    struct Computer {
        folder: tempfile::TempDir,
        now: Arc<Mutex<ZonedDateTime>>,
    }

    impl Computer {
        fn at(time: &str) -> Self {
            let now = Arc::new(Mutex::new(zoned(time)));
            Self { folder: tempfile::tempdir().unwrap(), now }
        }

        fn set(&self, time: &str) {
            *self.now.lock().unwrap() = zoned(time);
        }

        /// One more program on it.
        fn program(&self) -> Arc<Spending> {
            let now = Arc::clone(&self.now);
            Spending::with_clock(self.folder.path(), Arc::new(move || now.lock().unwrap().clone()))
        }
    }

    fn zoned(time: &str) -> ZonedDateTime {
        format!("{time}[America/New_York]").parse().unwrap()
    }

    fn limit(period: Period, usd: f64) -> SpendingLimit {
        SpendingLimit { period, usd, by_company: None }
    }

    fn day(usd: f64) -> [SpendingLimit; 1] {
        [limit(Period::Day, usd)]
    }

    #[track_caller]
    fn spend(program: &Arc<Spending>, limits: &[SpendingLimit], usd: f64) -> Vec<String> {
        match program.set_aside(limits, Some(usd), |_| usd) {
            Room::Yes(aside) => aside.settle(limits, Some(usd)),
            other => panic!("{usd} can't be spent: {other:?}"),
        }
    }

    /// The system lets go of its lock, and nobody settles its call.
    fn kill(program: &Spending, call: SetAside) {
        std::mem::forget(call);
        *program.alive.lock().unwrap() = Some(None);
    }

    #[track_caller]
    fn refusal(program: &Arc<Spending>, limits: &[SpendingLimit], usd: f64) -> String {
        match program.set_aside(limits, Some(usd), |_| usd) {
            Room::No(why) => why,
            other => panic!("{usd} may be spent: {other:?}"),
        }
    }

    /// STATE-186: what one program spent counts for the next one, until the day is over.
    #[test]
    fn all_programs_count_together_until_a_new_day() {
        let computer = Computer::at("2026-12-30T15:00");
        spend(&computer.program(), &day(5.0), 3.0);
        let next = computer.program();
        assert_eq!(
            refusal(&next, &day(5.0), 2.5),
            "The limit of $5.00 for a day is reached: $3.00 was spent on this computer today, and the next call costs at least $2.50. You set it. It holds until Thursday, 31 December, 00:00. Then, or with a higher `budget.dayUsd` in your settings, the work goes on where it stopped."
        );
        spend(&next, &day(6.0), 2.5);
        computer.set("2026-12-31T00:01");
        spend(&next, &day(5.0), 4.5);
        let month = [limit(Period::Month, 11.0)];
        let why = refusal(&next, &month, 1.5);
        assert!(
            why.contains("for a month is reached: $10.00") && why.contains("Friday, 1 January, 00:00"),
            "{why}"
        );
        computer.set("2027-01-01T00:00");
        spend(&next, &month, 10.5);
        assert_eq!(next.totals().unwrap().month_usd, 10.5);
    }

    /// Setting the clock back, or ahead and back again, gives nobody a second limit.
    #[test]
    fn a_clock_that_is_changed_wins_nothing() {
        let computer = Computer::at("2026-12-30T15:00");
        let program = computer.program();
        let limits = [limit(Period::Day, 5.0), limit(Period::Month, 50.0)];
        spend(&program, &limits, 4.0);
        for back in ["2026-12-30T01:00", "2026-12-29T15:00", "2026-11-02T15:00"] {
            computer.set(back);
            refusal(&program, &limits, 2.0);
        }
        // Tomorrow's money can be spent today, and is gone tomorrow.
        computer.set("2026-12-31T15:00");
        spend(&program, &limits, 4.0);
        computer.set("2026-12-30T16:00");
        refusal(&program, &limits, 0.5);
        computer.set("2026-12-31T08:00");
        refusal(&program, &limits, 2.0);
        // Far back and forward again forgets nothing.
        computer.set("2026-12-30T17:00");
        computer.set("2026-10-30T17:00");
        spend(&program, &[], 0.1);
        computer.set("2026-12-31T09:00");
        refusal(&program, &limits, 2.0);
    }

    /// A computer that woke up in the wrong year takes from one day, and not from all of them.
    #[test]
    fn a_clock_that_was_years_ahead_is_no_limit_for_ever() {
        let computer = Computer::at("2037-01-01T00:00");
        let program = computer.program();
        spend(&program, &day(5.0), 4.0);
        computer.set("2026-12-30T15:00");
        refusal(&program, &day(5.0), 2.0);
        spend(&program, &day(5.0), 0.5);
        computer.set("2026-12-31T15:00");
        spend(&program, &day(5.0), 4.5);
    }

    /// The hour that comes twice in autumn, and the one that is missing in spring.
    #[test]
    fn a_day_with_another_length_is_one_day() {
        for (before, after, end) in [
            ("2026-11-01T00:30", "2026-11-01T23:30", "Monday, 2 November, 00:00"),
            ("2027-03-14T00:30", "2027-03-14T23:30", "Monday, 15 March, 00:00"),
        ] {
            let computer = Computer::at(before);
            let program = computer.program();
            spend(&program, &day(5.0), 4.0);
            computer.set(after);
            assert!(refusal(&program, &day(5.0), 2.0).contains(end));
        }
    }

    #[test]
    fn a_call_that_still_runs_is_waited_for() {
        let computer = Computer::at("2026-12-30T15:00");
        let (one, two) = (computer.program(), computer.program());
        let Room::Yes(first) = one.set_aside(&day(5.0), Some(3.0), |_| 3.0) else { panic!() };
        assert!(
            matches!(two.set_aside(&day(5.0), Some(3.0), |_| 3.0), Room::Wait(_)),
            "the first may cost less"
        );
        first.settle(&day(5.0), Some(1.0));
        let Room::Yes(second) = two.set_aside(&day(5.0), Some(3.0), |_| 3.0) else { panic!() };
        drop(second);
        assert_eq!(two.totals().unwrap().today_usd, 1.0, "a call that wasn't made gives its money back");
        // For as long as its program lives, however long it takes.
        let Room::Yes(slow) = one.set_aside(&day(5.0), Some(3.0), |_| 3.0) else { panic!() };
        for (program, whose) in [(&two, "another session's"), (&one, "another agent's")] {
            let Room::Wait(why) = program.set_aside(&day(5.0), Some(2.0), |_| 2.0) else { panic!() };
            assert_eq!(
                why,
                format!("Only $4.00 of today's $5.00 is left, so this waits for {whose} call to end")
            );
        }
        assert!(matches!(two.set_aside(&day(5.0), Some(2.0), |_| 2.0), Room::Wait(_)));
        computer.set("2026-12-30T15:41");
        assert!(matches!(two.set_aside(&day(5.0), Some(2.0), |_| 2.0), Room::Wait(_)));
        // One whose program was killed counts with what was set aside, and nobody waits for it.
        kill(&one, slow);
        refusal(&two, &day(5.0), 2.0);
        computer.set("2027-01-05T15:00");
        spend(&two, &day(5.0), 5.0);
        assert!(two.read().unwrap().waiting.is_empty(), "it is in the sum of its day by now");
        assert_eq!(two.read().unwrap().days[&"2026-12-30".parse().unwrap()].nano, 4_000_000_000);
    }

    /// What is free for the day, the month and beside calls that run, whichever is least, is what a call may take.
    #[test]
    fn a_call_is_told_what_is_free() {
        let computer = Computer::at("2026-12-30T15:00");
        let program = computer.program();
        spend(&program, &[], 4.0);
        let limits = [limit(Period::Day, 10.0), limit(Period::Month, 9.0)];
        let half = |free: f64| {
            assert_eq!(free, 5.0);
            free / 2.0
        };
        let Room::Yes(first) = program.set_aside(&limits, Some(0.5), half) else { panic!() };
        assert_eq!(first.usd, Some(2.5));
        let all = |free: f64| {
            assert_eq!(free, 2.5);
            free
        };
        let Room::Yes(second) = program.set_aside(&limits, Some(0.5), all) else { panic!() };
        assert!(matches!(program.set_aside(&limits, Some(0.5), |_| 0.5), Room::Wait(_)));
        assert_eq!(program.totals().unwrap().today_usd, 4.0, "nobody has spent what is only held");
        first.settle(&limits, Some(2.5));
        second.settle(&limits, Some(2.5));
        assert!(refusal(&program, &limits, 0.5).contains("for a month is reached: $9.00"));
        let Room::Yes(free) =
            program.set_aside(&[], Some(0.5), |free| if free.is_infinite() { 3.0 } else { 0.0 })
        else {
            panic!()
        };
        assert_eq!(free.usd, None, "without a limit nothing holds it");
        assert_eq!(program.read().unwrap().waiting[0].most, 3_000_000_000, "others see what it may cost");
    }

    /// The provider stops when nobody listens any more: what was held was never spent.
    #[test]
    fn a_call_of_a_killed_program_counts_with_the_least() {
        let computer = Computer::at("2026-12-30T15:00");
        let program = computer.program();
        let Room::Yes(killed) = program.set_aside(&day(10.0), Some(0.5), |free| free) else { panic!() };
        let beside = computer.program();
        assert!(matches!(beside.set_aside(&day(10.0), Some(0.5), |_| 0.5), Room::Wait(_)));
        kill(&program, killed);
        let program = beside;
        assert_eq!(program.totals().unwrap().today_usd, 0.5, "at once");
        let Room::Yes(next) = program.set_aside(&day(10.0), Some(0.5), |free| free) else { panic!() };
        assert_eq!(next.usd, Some(9.5));
        next.settle(&day(10.0), Some(1.0));
        computer.set("2027-01-05T15:00");
        spend(&program, &day(10.0), 1.0);
        assert_eq!(program.read().unwrap().days[&"2026-12-30".parse().unwrap()].nano, 1_500_000_000);
    }

    /// Where nobody can tell whether the program lives, a call counts as one that runs for ten minutes: the disk
    /// knows no locks, or somebody took the file away.
    #[test]
    fn without_locks_a_call_runs_for_ten_minutes() {
        for has_file in [false, true] {
            let computer = Computer::at("2026-12-30T15:00");
            let (one, two) = (computer.program(), computer.program());
            if !has_file {
                *one.alive.lock().unwrap() = Some(None);
            }
            let Room::Yes(call) = one.set_aside(&day(5.0), Some(3.0), |_| 3.0) else { panic!() };
            let name = one.read().unwrap().waiting[0].program.clone();
            assert_eq!(name.is_some(), has_file);
            kill(&one, call);
            if let Some(name) = name {
                fs::remove_file(two.locks().join(name)).unwrap();
            }
            assert!(matches!(two.set_aside(&day(5.0), Some(2.5), |_| 2.5), Room::Wait(_)));
            computer.set("2026-12-30T15:11");
            refusal(&two, &day(5.0), 2.5);
        }
    }

    /// A program knows that it lives, and never asks about its own file: here that one is another by now, which
    /// nobody holds. Also not for the page that shows what was spent, which reads the book by itself.
    #[cfg(unix)]
    #[test]
    fn a_program_never_asks_whether_it_lives_itself() {
        let computer = Computer::at("2026-12-30T15:00");
        let program = computer.program();
        let Room::Yes(call) = program.set_aside(&day(5.0), Some(1.0), |_| 4.0) else { panic!() };
        let file = program.locks().join(program.name().unwrap());
        fs::remove_file(&file).unwrap();
        fs::write(&file, "").unwrap();
        for reader in [&program, &computer.program()] {
            assert_eq!(reader.read().unwrap().waiting[0].lives, Some(true));
            assert_eq!(reader.totals().unwrap().today_usd, 0.0, "it still runs");
        }
        assert!(matches!(program.set_aside(&day(5.0), Some(2.0), |_| 2.0), Room::Wait(_)));
        kill(&program, call);
        assert_eq!(program.read().unwrap().waiting[0].lives, Some(false));
    }

    /// One small file for each program, and none for those that are gone and owe nothing.
    #[test]
    fn locks_of_programs_that_are_gone_are_swept_away() {
        let computer = Computer::at("2026-12-30T15:00");
        let files = || {
            let names = fs::read_dir(computer.folder.path().join("locks")).unwrap().flatten();
            names.filter(|file| file.file_name().to_string_lossy().starts_with(Alive::START)).count()
        };
        let (ended, killed, lives) = (computer.program(), computer.program(), computer.program());
        spend(&ended, &day(9.0), 1.0);
        spend(&lives, &day(9.0), 1.0);
        let Room::Yes(call) = killed.set_aside(&day(9.0), Some(1.0), |_| 1.0) else { panic!() };
        assert_eq!(files(), 3);
        drop(ended);
        kill(&killed, call);
        spend(&computer.program(), &day(9.0), 1.0);
        assert_eq!(files(), 3, "that of the living one, of the killed one with its call, and its own");
        assert_eq!(Alive::lives(&lives.locks(), "../spending.json"), None);
        // One that another program holds, which only the system knows.
        let name = format!("{}other.lock", Alive::START);
        let file = File::create(lives.locks().join(&name)).unwrap();
        file.try_lock().unwrap();
        assert_eq!(Alive::lives(&lives.locks(), &name), Some(true));
        drop(file);
        assert_eq!(Alive::lives(&lives.locks(), &name), Some(false));
    }

    /// The book as version 0.1.2 knows it.
    mod v0_1_2 {
        use super::*;

        #[derive(Serialize, Deserialize)]
        pub struct Waiting {
            pub id: String,
            pub nano: u64,
            pub at: i64,
            pub day: Date,
        }

        #[derive(Serialize, Deserialize)]
        pub struct Book {
            #[serde(default)]
            pub days: BTreeMap<Date, Day>,
            #[serde(default)]
            pub waiting: Vec<Waiting>,
        }
    }

    /// It can run beside this one: it reads the book, and what it writes back is still right.
    #[test]
    fn version_0_1_2_shares_the_book() {
        let computer = Computer::at("2026-12-30T15:00");
        let program = computer.program();
        let Room::Yes(aside) = program.set_aside(&day(10.0), Some(0.5), |_| 3.0) else { panic!() };
        let file = computer.folder.path().join(FILE);
        let old: v0_1_2::Book = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(old.waiting[0].nano, 500_000_000, "the least, as it writes it itself");
        std::fs::write(&file, serde_json::to_string(&old).unwrap()).unwrap();
        let Room::Yes(beside) = program.set_aside(&day(10.0), Some(0.5), |free| free) else { panic!() };
        assert_eq!(beside.usd, Some(9.5), "then the limit holds what 0.1.2 holds");
        drop(beside);
        aside.settle(&day(10.0), Some(2.0));
        assert_eq!(program.totals().unwrap().today_usd, 2.0);
        assert!(program.read().unwrap().waiting.is_empty());
    }

    #[test]
    fn many_at_once_never_pass_the_limit() {
        let computer = Computer::at("2026-12-30T15:00");
        let made = AtomicU64::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let program = computer.program();
                    let mut left = 10;
                    while left > 0 {
                        match program.set_aside(&day(1.0), Some(0.05), |_| 0.05) {
                            Room::Yes(aside) => {
                                aside.settle(&day(1.0), Some(0.05));
                                made.fetch_add(1, Ordering::Relaxed);
                                left -= 1;
                            }
                            Room::Wait(_) => std::thread::yield_now(),
                            Room::No(_) => break,
                        }
                    }
                });
            }
        });
        assert_eq!(made.load(Ordering::Relaxed), 20);
        assert_eq!(computer.program().totals().unwrap().today_usd, 1.0);
    }

    #[test]
    fn a_limit_that_is_nearly_reached_is_said_once() {
        let computer = Computer::at("2026-12-30T15:00");
        let program = computer.program();
        assert!(spend(&program, &day(5.0), 3.9).is_empty());
        let said = spend(&program, &day(5.0), 0.2);
        assert_eq!(said, ["82% of the limit for a day is spent: $4.10 of $5.00 on this computer today."]);
        assert!(spend(&program, &day(5.0), 0.2).is_empty());
        computer.set("2026-12-31T15:00");
        assert_eq!(spend(&program, &day(5.0), 4.5).len(), 1, "a new day has a line of its own");
    }

    /// MODEL-267: a price nobody knows is never nothing.
    #[test]
    fn a_call_without_a_price_is_said_and_not_counted() {
        let computer = Computer::at("2026-12-30T15:00");
        let program = computer.program();
        let Room::Yes(aside) = program.set_aside(&day(5.0), None, |_| 0.0) else { panic!() };
        let said = aside.settle(&day(5.0), None);
        assert_eq!(said, ["Calls whose price nobody knows are not in the limit for a day: 1 so far today."]);
        assert_eq!(program.totals().unwrap().uncounted, 1);
        let company = [SpendingLimit { by_company: Some("managed.json".into()), ..limit(Period::Day, 5.0) }];
        let Room::No(why) = program.set_aside(&company, None, |_| 0.0) else {
            panic!("nobody could keep it")
        };
        assert!(why.contains("Nobody knows the price") && why.contains("managed.json"), "{why}");
        // A model on this computer costs nothing and goes on.
        spend(&program, &day(5.0), 5.0);
        assert!(matches!(program.set_aside(&day(5.0), Some(0.0), |_| 0.0), Room::Yes(_)));
        assert!(matches!(program.set_aside(&day(5.0), None, |_| 0.0), Room::No(_)));
    }

    /// Half a file is no reason to begin at nothing.
    #[test]
    fn a_damaged_count_stops_only_who_has_a_limit() {
        let computer = Computer::at("2026-12-30T15:00");
        let program = computer.program();
        std::fs::write(computer.folder.path().join(FILE), r#"{"days": {"2026-12-30": {"na"#).unwrap();
        let why = refusal(&program, &day(5.0), 0.1);
        assert!(why.contains("nothing is sent") && why.contains(FILE), "{why}");
        let Room::Yes(aside) = program.set_aside(&[], Some(0.1), |_| 0.1) else { panic!() };
        assert!(aside.settle(&[], Some(0.1)).is_empty());
    }
}
