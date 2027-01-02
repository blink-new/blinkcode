//! Lists and search. Made from the session files, and made again whenever it is missing or
//! damaged. It is never the truth, so no failure here is a failure of a session.

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read as _, Seek, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, SystemTime},
};

use blinkcode_protocol::{EventBody, Goal, Role, Schedule, Usage};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, TransactionBehavior, params};

use crate::{
    ProjectId, Result, SessionId, StoreError, database, fsio, meta, project,
    session::{EventKind, Imported, Lock, Paths, SessionReader, said_by_person},
};

/// What a list shows about a session.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionSummary {
    pub id: SessionId,
    pub project: ProjectId,
    /// The name the person gave, or else the beginning of the first prompt. One line, without
    /// control characters.
    pub title: String,
    pub named: bool,
    pub tags: Vec<String>,
    /// The last one that answered the person. One that was only chosen, or failed, doesn't count.
    pub model: Option<String>,
    pub usd: f64,
    pub usage: Usage,
    pub events: u64,
    /// How often the person wrote to the model.
    pub prompts: u64,
    /// Milliseconds since 1970.
    pub created_at: u64,
    pub used_at: u64,
    pub archived: bool,
    pub deleted_at: Option<u64>,
    pub forked_from: Option<SessionId>,
    /// The other agent this came from, such as `claude-code`.
    pub imported_from: Option<String>,
    /// The file has damage, or nothing in it can be read.
    pub damaged: bool,
}

/// Sessions without any prompt, command of the person or name are left out: somebody opened the program and
/// closed it again.
#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    /// `None` lists every project.
    pub project: Option<ProjectId>,
    pub tag: Option<String>,
    /// Part of a title.
    pub title: Option<String>,
    /// List the archived ones instead.
    pub archived: bool,
    /// List what can still be brought back instead.
    pub deleted: bool,
    /// Only copies of this session.
    pub forked_from: Option<SessionId>,
    /// 0 means 50.
    pub limit: usize,
    /// [`Page::next`] of the page before.
    pub after: Option<String>,
}

/// Most recently used first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub sessions: Vec<SessionSummary>,
    pub next: Option<String>,
    /// Everything that belongs to it could be read. Else some are only named, or as they were before, and a moment later
    /// there may be more.
    pub is_whole: bool,
}

/// The words of `text` in any order; the last may be unfinished. No character is special.
#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub text: String,
    pub project: Option<ProjectId>,
    /// Only the archived ones, or only the others. `None` searches both.
    pub archived: Option<bool>,
    /// Search what can still be brought back instead. That isn't in the index, so its files are read.
    pub deleted: bool,
    /// 0 means 50.
    pub limit: usize,
}

/// One session that matches, with its newest match. Thinking and tool output are not
/// searched.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub session: SessionSummary,
    /// The event that matches. `None` when only the title does.
    pub seq: Option<u64>,
    /// The text around the match, on one line.
    pub snippet: String,
    /// Bytes of `snippet` to highlight.
    pub matches: Vec<Range<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexState {
    Ready,
    /// Being made from the session files. Lists are complete already, search is not yet.
    Building {
        done: usize,
        total: usize,
    },
    /// The disk refuses it. Lists come from the files, and search doesn't work.
    Unavailable,
}

/// Another version uses another file, so two versions can run side by side. The number goes up when a
/// session is read in another way, so that all of them are read once more.
const NAME: &str = "index-v3";
/// The same of earlier versions. They hold what was said in sessions.
const EARLIER: [&str; 2] = ["index-v1", "index-v2"];
const A_DAY: Duration = Duration::from_secs(24 * 60 * 60);
const PAGE: usize = 50;
/// What a list shows: somebody said something in it, or gave it a name.
const HAS_WORDS: &str = "(first_prompt != '' OR prompts > 0 OR named = 1)";
/// A list waits for so many sessions to be read. With more the newest files are read instead.
const MOST_TO_CATCH_UP: usize = 100;
/// A line without an end may be half of one. A longer one is looked at in any case.
const LONGEST_HALF: u64 = 64 * 1024;
/// More of one message than this is not searched.
const MOST_TEXT: usize = 32 * 1024;
/// A word that is in more messages than this shows the newest only.
const MOST_ROWS: usize = 50_000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions(
  key INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, project TEXT NOT NULL,
  title TEXT NOT NULL, named INTEGER NOT NULL, tags TEXT NOT NULL, model TEXT, usd REAL NOT NULL,
  input INTEGER NOT NULL, cache_read INTEGER NOT NULL, cache_write INTEGER NOT NULL,
  output INTEGER NOT NULL, reasoning INTEGER NOT NULL,
  events INTEGER NOT NULL, prompts INTEGER NOT NULL, created INTEGER NOT NULL, used INTEGER NOT NULL,
  archived INTEGER NOT NULL, deleted INTEGER, forked_from TEXT, imported_from TEXT, damaged INTEGER NOT NULL,
  first_prompt TEXT NOT NULL, covered INTEGER NOT NULL, meta INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS sessions_project ON sessions(project, used DESC, key DESC);
CREATE INDEX IF NOT EXISTS sessions_used ON sessions(used DESC, key DESC);
CREATE INDEX IF NOT EXISTS sessions_fork ON sessions(forked_from) WHERE forked_from IS NOT NULL;
CREATE TABLE IF NOT EXISTS places(
  key INTEGER PRIMARY KEY, session INTEGER NOT NULL, seq INTEGER -- NULL for a title
);
CREATE INDEX IF NOT EXISTS places_session ON places(session);
CREATE VIRTUAL TABLE IF NOT EXISTS texts USING fts5(
  body, scope, tokenize = \"unicode61 remove_diacritics 2\", prefix = '1 2 3'
);
INSERT INTO texts(texts, rank) VALUES('secure-delete', 1);
CREATE TABLE IF NOT EXISTS facts(name TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;
";

#[derive(Debug)]
pub(crate) struct Index {
    dir: PathBuf,
    db: Mutex<Option<Connection>>,
    /// One refresh after the other in this program. Between programs, a file lock.
    refreshing: Mutex<()>,
    done: AtomicUsize,
    /// 0 when nothing is being built.
    total: AtomicUsize,
}

/// Nothing that was said stays in a list that was put aside. One that others go on from stays as a mark, empty.
fn clear(list: &Path, is_mark: bool) {
    for ending in ["", "-wal", "-shm"] {
        let mut name = list.as_os_str().to_owned();
        name.push(ending);
        if !(ending.is_empty() && is_mark) {
            let _ = fs::remove_file(name);
        } else if fs::metadata(list).is_ok_and(|meta| meta.len() > 0) {
            let _ = fsio::replace(list, b"");
        }
    }
}

/// What was read from one session file.
struct Read {
    summary: SessionSummary,
    /// Or the first command with `!` in front, as long as there is no prompt.
    first_prompt: String,
    /// Bytes of the file that are in it.
    covered: u64,
    meta: i64,
    texts: Vec<(u64, String)>,
    /// Add to what is there, instead of replacing it.
    more: bool,
}

/// What the index knows about a session already.
#[derive(Debug, Clone)]
struct Known {
    covered: u64,
    meta: i64,
    summary: SessionSummary,
    first_prompt: String,
}

fn failed(error: rusqlite::Error) -> StoreError {
    StoreError::Index(error.to_string())
}

fn is_damage(error: &rusqlite::Error) -> bool {
    let text = error.to_string();
    matches!(error.sqlite_error_code(), Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase))
        // A table that is gone, or looks different.
        || ["no such table", "no such column", "has no column"].iter().any(|part| text.contains(part))
}

impl Index {
    pub fn new(sessions: PathBuf) -> Self {
        Self {
            dir: sessions,
            db: Mutex::new(None),
            refreshing: Mutex::new(()),
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
        }
    }

    fn connect(&self) -> rusqlite::Result<Connection> {
        let path = self.file();
        let refused = |_| {
            rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN), None)
        };
        // Nothing to list means nothing to make.
        if !self.dir.is_dir() {
            return Err(refused(()));
        }
        let _alone = database::alone(&path);
        database::make(&path).map_err(|_| refused(()))?;
        let db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        // Never wait for the disk: on a busy one that takes seconds, and holds up the end of
        // the program. What a power cut can do to the file is looked for by `refresh`.
        db.pragma_update(None, "synchronous", "OFF")?;
        // A network disk may refuse this. The older way of working is fine as well.
        let _: String = db.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        db.pragma_update(None, "secure_delete", "ON")?;
        db.pragma_update(None, "cache_size", -8000)?;
        // Made completely before, and now a part is missing.
        let made: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let there: i64 = db.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('sessions', 'places', 'texts', 'facts')",
            [],
            |row| row.get(0),
        )?;
        if made == 1 && there < 4 {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
                None,
            ));
        }
        if made == 0 {
            db.execute_batch(&format!("BEGIN; {SCHEMA} PRAGMA user_version = 1; COMMIT"))?;
        }
        Ok(db)
    }

    #[cfg(test)]
    pub fn make(&self) -> Result<()> {
        self.with(|_| Ok(()))
    }

    /// Ask the index only when there is one. A plain start never makes it.
    fn ask<T>(&self, run: impl Fn(&mut Connection) -> rusqlite::Result<T>) -> Result<T> {
        if self.lock().is_none() && !self.file().exists() {
            return Err(StoreError::Index("there is none yet".into()));
        }
        self.with(run)
    }

    /// Once in each run of the machine, look for what a power cut may have done.
    fn check_after_restart(&self) -> Result<()> {
        let run = crate::fsio::this_run().unwrap_or_default();
        let run =
            i64::from_le_bytes(*blake3::hash(run.as_bytes()).as_bytes().first_chunk().unwrap_or(&[0; 8]));
        let good = self.with(|db| {
            let known =
                db.query_row("SELECT value FROM facts WHERE name = 'run'", [], |row| row.get::<_, i64>(0));
            if known.optional()? == Some(run) {
                return Ok(true);
            }
            let said: String = db.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
            db.execute("INSERT INTO texts(texts) VALUES ('integrity-check')", [])?;
            db.execute("INSERT OR REPLACE INTO facts VALUES ('run', ?1)", [run])?;
            Ok(said == "ok")
        });
        // Damage that SQLite reports itself was dealt with by `with`. Being busy is none.
        if !good? {
            let mut slot = self.lock();
            *slot = None;
            self.put_aside();
        }
        Ok(())
    }

    /// Use the index. A damaged one is put aside, and made again by the next
    /// [`refresh`](Self::refresh).
    fn with<T>(&self, run: impl Fn(&mut Connection) -> rusqlite::Result<T>) -> Result<T> {
        let mut slot = self.lock();
        for last in [false, true] {
            if slot.is_none() {
                match self.connect() {
                    Ok(db) => *slot = Some(db),
                    Err(e) if is_damage(&e) && !last => {
                        self.put_aside();
                        continue;
                    }
                    Err(e) => return Err(failed(e)),
                }
            }
            let Some(db) = slot.as_mut() else { continue };
            match run(db) {
                Err(e) if is_damage(&e) && !last => {
                    *slot = None;
                    self.put_aside();
                }
                other => return other.map_err(failed),
            }
        }
        Err(StoreError::Index("it can't be used".into()))
    }

    fn lock(&self) -> MutexGuard<'_, Option<Connection>> {
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The file in use: `index-v3.sqlite`, or the last `index-v3.<n>.sqlite` after damage.
    fn file(&self) -> PathBuf {
        let last = (1..).take_while(|n| self.numbered(*n).exists()).last();
        last.map_or_else(|| self.dir.join(format!("{NAME}.sqlite")), |n| self.numbered(n))
    }

    fn numbered(&self, n: usize) -> PathBuf {
        self.dir.join(format!("{NAME}.{n}.sqlite"))
    }

    /// Go on with a new file under a new name. The old one may still be open in another
    /// program, and SQLite doesn't survive two databases that take turns under one name.
    fn put_aside(&self) {
        let old = self.file();
        let next = (1..).find(|n| !self.numbered(*n).exists()).unwrap_or(1);
        // Empty, which is a new database. Its name has to be taken before the old one goes.
        if fsio::private_file().write(true).create_new(true).open(self.numbered(next)).is_err() {
            return;
        }
        clear(&old, next > 1);
    }

    /// What was put aside goes now, if it couldn't then: Windows removes no file that another window has open.
    fn drop_put_aside(&self) {
        let Some(last) = (1..).take_while(|n| self.numbered(*n).exists()).last() else { return };
        clear(&self.dir.join(format!("{NAME}.sqlite")), false);
        (1..last).for_each(|n| clear(&self.numbered(n), true));
    }

    pub fn state(&self) -> IndexState {
        let total = self.total.load(Relaxed);
        if total > 0 {
            return IndexState::Building { done: self.done.load(Relaxed).min(total), total };
        }
        match self.complete() {
            Ok(true) => IndexState::Ready,
            Ok(false) => IndexState::Building { done: 0, total: 0 },
            Err(_) if !self.dir.is_dir() => IndexState::Ready,
            // There was none, or it was busy. Another program may have made it by now, so only trying says more.
            Err(_) if self.can_be_used() => IndexState::Building { done: 0, total: 0 },
            Err(_) => IndexState::Unavailable,
        }
    }

    fn can_be_used(&self) -> bool {
        self.with(|_| Ok(())).is_ok()
    }

    /// Whether every session has been in it once. What came later is added as it happens.
    fn complete(&self) -> Result<bool> {
        self.ask(|db| {
            let found = db
                .query_row("SELECT value FROM facts WHERE name = 'complete'", [], |row| row.get::<_, i64>(0));
            Ok(found.optional()? == Some(1))
        })
    }

    // ---- Keeping it up to date ----

    /// Bring one session up to date.
    pub fn update(&self, paths: &Paths) -> Result<()> {
        // Not being known, or not having an index yet, comes to the same.
        let known = self.known(paths.id()).ok().flatten();
        if let Some(read) = read_session(paths, known.as_ref()) {
            self.put_all(&[read])?;
        }
        Ok(())
    }

    /// Read what the files of one project have more of than the index. A program tells it a moment after it writes, and
    /// one that was killed never did. It fails when that is too much to wait for. For all projects, and for any
    /// number, there is [`refresh`](Self::refresh).
    ///
    /// Gives whether everything could be read.
    fn catch_up(&self, project: &ProjectId) -> Result<bool> {
        // Without all of them in it, lists are made from the files anyway. Should it be complete a moment later, nobody
        // has compared it with them.
        if !self.complete()? {
            return Ok(false);
        }
        let covered: HashMap<String, (u64, bool)> = self.ask(|db| {
            let mut rows = db.prepare_cached(&format!(
                "SELECT id, covered, {HAS_WORDS} AND covered > 0 FROM sessions WHERE project = ?1"
            ))?;
            let rows = rows.query_map([project.as_str()], |row| {
                Ok((row.get(0)?, (row.get::<_, i64>(1)? as u64, row.get(2)?)))
            })?;
            rows.collect()
        })?;
        let is_behind = |(paths, len, _): &(Paths, u64, SystemTime)| match covered.get(paths.id().as_str()) {
            Some((covered, _)) if covered == len => false,
            // Whoever writes to it now tells the index itself, and a list is asked for with every key. But one that the
            // list would leave out is read: its program may be gone, and Windows still holds its lock.
            Some((covered, is_listed)) if covered < len => {
                !(*is_listed && Lock::is_held(&paths.lock())) && has_a_line(paths, *covered)
            }
            _ => true,
        };
        let (mut behind, _) = session_files(&self.dir, Some(project))?;
        behind.retain(is_behind);
        if behind.len() > MOST_TO_CATCH_UP {
            return Err(StoreError::Index(format!("it lacks {} sessions", behind.len())));
        }
        behind.iter().try_for_each(|(paths, ..)| self.update(paths))?;
        // What was read now is no longer behind.
        Ok(behind.iter().all(|(paths, ..)| self.covers(paths)))
    }

    /// Whether all there is in the file is known, as far as its lines are whole.
    fn covers(&self, paths: &Paths) -> bool {
        let covered = self.known(paths.id()).ok().flatten().map_or(0, |known| known.covered);
        matches!(paths.log().try_exists(), Ok(false)) || !has_a_line(paths, covered)
    }

    /// One session, from here or else from its file.
    pub fn summary(&self, paths: &Paths) -> Option<SessionSummary> {
        let known = self.known(paths.id()).ok().flatten();
        // Only what was added since the index was written is read.
        let now = read_session(paths, known.as_ref()).map(|read| read.summary);
        now.or(known.map(|known| known.summary))
    }

    /// Reading takes time, and nobody is kept out of a session for it. So what was read counts only when
    /// the session is still there with the same names, and that is asked while nobody else can write here.
    /// Whoever removes a session or changes its names does that to the files first and comes here after it:
    /// either it is seen here already, or they come later and put it right.
    fn put_all(&self, reads: &[Read]) -> Result<()> {
        self.with(|db| {
            let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            for read in reads {
                let project = self.dir.join(read.summary.project.as_str());
                let paths = Paths::new(project, read.summary.id.clone());
                let is_gone = matches!(paths.log().try_exists(), Ok(false));
                if !is_gone && names_of(&paths) == read.meta {
                    put(&transaction, read)?;
                }
            }
            transaction.commit()
        })
    }

    /// Those of earlier versions go when nobody has used them for `unused`. Until then a window of such a
    /// version may still be open. It makes its own again when it misses it.
    fn drop_earlier(&self, unused: Duration) {
        let is_earlier = |path: &PathBuf| {
            let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            EARLIER.iter().any(|earlier| name.strip_prefix(earlier).is_some_and(|rest| rest.starts_with('.')))
        };
        let entries = fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|entry| entry.path());
        let all: Vec<PathBuf> = entries.filter(is_earlier).collect();
        let is_unused = |path: &PathBuf| {
            let time = fs::metadata(path).and_then(|meta| meta.modified());
            time.is_ok_and(|time| time.elapsed().is_ok_and(|since| since >= unused))
        };
        if all.iter().all(is_unused) {
            all.iter().for_each(|path| drop(fs::remove_file(path)));
        }
    }

    pub fn remove(&self, id: &SessionId) -> Result<()> {
        // It must not live on in one of them.
        self.drop_earlier(Duration::ZERO);
        self.drop_put_aside();
        self.with(|db| {
            let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            drop_session(&transaction, id.as_str())?;
            transaction.commit()?;
            empty_log(db)
        })
    }

    fn known(&self, id: &SessionId) -> Result<Option<Known>> {
        self.ask(|db| {
            db.query_row(&format!("SELECT {COLUMNS} FROM sessions WHERE id = ?1"), [id.as_str()], known_of)
                .optional()
        })
    }

    /// Compare with the files and read what is new. One program at a time does it.
    pub fn refresh(&self) -> Result<()> {
        if !self.dir.is_dir() {
            return Ok(());
        }
        let _here = self.refreshing.lock().unwrap_or_else(PoisonError::into_inner);
        let _ours = match Lock::take(&self.dir.join("index.lock")) {
            Err(StoreError::InUse { .. }) => return Ok(()),
            other => other?,
        };
        self.check_after_restart()?;
        let known: HashMap<String, Known> = self.with(|db| {
            let mut query = db.prepare(&format!("SELECT {COLUMNS} FROM sessions"))?;
            let rows = query.query_map([], known_of)?;
            rows.map(|row| row.map(|known| (known.summary.id.to_string(), known))).collect()
        })?;
        let (mut all, unread) = session_files(&self.dir, None)?;
        let present: HashSet<&str> = all.iter().map(|(paths, ..)| paths.id().as_str()).collect();
        let is_gone = |(id, known): &(&String, &Known)| {
            !present.contains(id.as_str()) && !unread.contains(&known.summary.project)
        };
        let gone: Vec<String> = known.iter().filter(is_gone).map(|(id, _)| id.clone()).collect();
        let stale = |(paths, len, _): &(Paths, u64, SystemTime)| {
            known.get(paths.id().as_str()).is_none_or(|k| (k.covered, k.meta) != (*len, names_of(paths)))
        };
        all.retain(stale);
        // Oldest first, so that a search meets the newest first.
        all.sort_by_key(|(_, _, time)| *time);
        self.done.store(0, Relaxed);
        self.total.store(all.len(), Relaxed);
        let result = self.read_all(&all, &known);
        self.total.store(0, Relaxed);
        result?;
        self.with(|db| {
            let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            for id in &gone {
                drop_session(&transaction, id)?;
            }
            transaction.execute("INSERT OR REPLACE INTO facts VALUES ('complete', 1)", [])?;
            transaction.commit()?;
            // The list is right without it, too.
            let _ = empty_log(db);
            Ok(())
        })?;
        self.drop_earlier(A_DAY);
        self.drop_put_aside();
        Ok(())
    }

    fn read_all(&self, all: &[(Paths, u64, SystemTime)], known: &HashMap<String, Known>) -> Result<()> {
        let threads =
            std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 8).min(all.len().max(1));
        // In order, and never more than a little ahead: the results are texts in memory.
        std::thread::scope(|scope| {
            let mut lanes = Vec::new();
            for lane in 0..threads {
                let (send, receive) = mpsc::sync_channel::<Option<Read>>(16);
                scope.spawn(move || {
                    for (paths, ..) in all.iter().skip(lane).step_by(threads) {
                        if send.send(read_session(paths, known.get(paths.id().as_str()))).is_err() {
                            return;
                        }
                    }
                });
                lanes.push(receive);
            }
            let mut batch = Vec::new();
            for i in 0..all.len() {
                if let Ok(Some(read)) = lanes[i % threads].recv() {
                    batch.push(read);
                }
                if batch.len() == 500 || i + 1 == all.len() {
                    self.put_all(&batch)?;
                    batch.clear();
                }
                self.done.fetch_add(1, Relaxed);
            }
            Ok(())
        })
    }

    // ---- Answers ----

    pub fn list(&self, query: &ListQuery) -> Result<Page> {
        let limit = if query.limit == 0 { PAGE } else { query.limit };
        // A list that began with the files goes on with them, or it would skip some.
        let began_with_files = query.after.as_deref().is_some_and(|after| after.starts_with("files."));
        // To go on with an older session without a word is worse than to read a few files.
        let caught_up = match &query.project {
            Some(project) if query.after.is_none() => self.catch_up(project),
            _ => Ok(true),
        };
        let is_whole = match caught_up {
            Ok(is_whole) if !began_with_files && self.complete().unwrap_or(false) => is_whole,
            _ => return self.list_files(query, limit),
        };
        let listed = self.with(|db| {
            let mut wanted = vec![HAS_WORDS.to_owned()];
            let mut with: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
            let mut add = |condition: &str, value: Box<dyn rusqlite::ToSql>| {
                with.push(value);
                wanted.push(condition.replace('?', &format!("?{}", with.len())));
            };
            if let Some(project) = &query.project {
                add("project = ?", Box::new(project.as_str().to_owned()));
            }
            if let Some(tag) = &query.tag {
                add("EXISTS (SELECT 1 FROM json_each(tags) WHERE value = ?)", Box::new(tag.clone()));
            }
            if let Some(title) = &query.title {
                add("instr(lower(title), lower(?)) > 0", Box::new(title.clone()));
            }
            if let Some((used, key)) = query.after.as_deref().and_then(|after| after.split_once('.')) {
                let number = |text: &str| text.parse::<i64>().unwrap_or(0);
                add("used <= ?", Box::new(number(used)));
                add(&format!("(used < {} OR key < ?)", number(used)), Box::new(number(key)));
            }
            if let Some(id) = &query.forked_from {
                add("forked_from = ?", Box::new(id.to_string()));
            }
            wanted.push(if query.deleted { "deleted IS NOT NULL" } else { "deleted IS NULL" }.into());
            if !query.deleted {
                wanted.push(format!("archived = {}", i64::from(query.archived)));
            }
            let mut found = db.prepare_cached(&format!(
                "SELECT {COLUMNS}, key FROM sessions WHERE {} ORDER BY used DESC, key DESC LIMIT {}",
                wanted.join(" AND "),
                limit + 1
            ))?;
            let with: Vec<&dyn rusqlite::ToSql> = with.iter().map(|b| b.as_ref()).collect();
            let rows = found
                .query_map(with.as_slice(), |row| Ok((known_of(row)?.summary, row.get::<_, i64>("key")?)))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        });
        let Ok(mut rows) = listed else { return self.list_files(query, limit) };
        let more = rows.len() > limit;
        rows.truncate(limit);
        let next = rows.last().filter(|_| more).map(|(last, key)| format!("{}.{key}", last.used_at));
        let sessions = rows.into_iter().map(|(summary, _)| summary.shown()).collect();
        Ok(Page { sessions, next, is_whole })
    }

    /// Without an index: the newest files by their time, read one by one until the page is
    /// full.
    pub fn list_files(&self, query: &ListQuery, limit: usize) -> Result<Page> {
        let (mut files, unread) = session_files(&self.dir, query.project.as_ref())?;
        files.sort_by(|(a, _, x), (b, _, y)| y.cmp(x).then_with(|| b.id().cmp(a.id())));
        // A page that began with the index goes on by time.
        let after = query.after.as_deref().and_then(|after| after.split_once('.'));
        let number = |text: &str| text.parse::<u64>().unwrap_or(0);
        let skip = after.filter(|(from, _)| *from == "files").map_or(0, |(_, i)| number(i) as usize);
        let before = after.filter(|(from, _)| *from != "files").map_or(u64::MAX, |(used, _)| number(used));
        let mut page = Page { is_whole: unread.is_empty(), ..Page::default() };
        for (i, (paths, ..)) in files.iter().enumerate().skip(skip) {
            if page.sessions.len() == limit {
                page.next = Some(format!("files.{i}"));
                break;
            }
            let Some(read) = read_session(paths, None).filter(|read| read.summary.used_at < before) else {
                continue;
            };
            let summary = read.summary;
            page.is_whole &= read.covered > 0 || !has_a_line(paths, 0);
            let title = summary.title.to_lowercase();
            let wanted = (!read.first_prompt.is_empty() || summary.prompts > 0 || summary.named)
                && summary.deleted_at.is_some() == query.deleted
                && (query.deleted || summary.archived == query.archived)
                && query.tag.as_ref().is_none_or(|tag| summary.tags.contains(tag))
                && query.forked_from.as_ref().is_none_or(|id| summary.forked_from.as_ref() == Some(id))
                && query.title.as_ref().is_none_or(|part| title.contains(&part.to_lowercase()));
            if wanted {
                page.sessions.push(summary.shown());
            }
        }
        Ok(page)
    }

    pub fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>> {
        let limit = if query.limit == 0 { PAGE } else { query.limit };
        let Some(mut wanted) = match_expression(&query.text) else { return Ok(Vec::new()) };
        if let Some(project) = &query.project {
            // What can't be read into it now is missing in what is found.
            let _ = self.catch_up(project);
            wanted = format!("scope : \"{}\" AND {wanted}", scope(project.as_str()));
        }
        let found = if query.deleted {
            self.matching_deleted(&wanted, query.project.as_ref(), limit)?
        } else {
            self.with(|db| matching(db, &wanted, query.archived, limit))?
        };
        let words: Vec<String> = query.text.split_whitespace().map(str::to_lowercase).collect();
        let hit = |(session, seq): (SessionSummary, Option<u64>)| {
            let text =
                seq.and_then(|seq| self.text_of(&session, seq)).unwrap_or_else(|| session.title.clone());
            let (snippet, matches) = snippet(&text, &words);
            SearchHit { session, seq, snippet, matches }
        };
        Ok(found.into_iter().map(hit).collect())
    }

    /// One after the other, the last used first, in a list that is only in memory.
    fn matching_deleted(
        &self,
        wanted: &str,
        project: Option<&ProjectId>,
        limit: usize,
    ) -> Result<Vec<(SessionSummary, Option<u64>)>> {
        let query =
            ListQuery { project: project.cloned(), deleted: true, limit: MOST_ROWS, ..ListQuery::default() };
        let db = Connection::open_in_memory().map_err(failed)?;
        db.execute_batch(SCHEMA).map_err(failed)?;
        let mut all = Vec::new();
        for session in self.list(&query)?.sessions {
            let paths = Paths::new(self.dir.join(session.project.as_str()), session.id.clone());
            let Some(mut read) = read_session(&paths, None) else { continue };
            // Else its words would be left out here, too.
            read.summary.deleted_at = None;
            put(&db, &read).map_err(failed)?;
            let found = matching(&db, wanted, None, 1).map_err(failed)?;
            all.extend(found.into_iter().map(|(_, seq)| (session.clone(), seq)));
            drop_session(&db, session.id.as_str()).map_err(failed)?;
            if all.len() == limit {
                break;
            }
        }
        Ok(all)
    }

    fn text_of(&self, session: &SessionSummary, seq: u64) -> Option<String> {
        let paths = Paths::new(self.dir.join(session.project.as_str()), session.id.clone());
        let reader = SessionReader::open(paths).ok()?;
        let at = reader.position(seq)?;
        let record = reader.records(at..at + 1).ok()?.pop()?;
        match reader.whole(&record).unwrap_or(record).known()? {
            EventBody::MessageAdded { message } if message.role == Role::User => said_by_person(message),
            EventBody::MessageAdded { message } => Some(message.plain_text()),
            _ => None,
        }
    }

    /// The project of a session, if it is known here.
    pub fn project_of(&self, id: &SessionId) -> Option<ProjectId> {
        self.known(id).ok()?.map(|known| known.summary.project)
    }

    /// The session that was made from this one of another agent.
    pub fn imported(&self, from: &Imported) -> Option<SessionId> {
        let query =
            "SELECT id FROM sessions WHERE imported_from = ?1 AND deleted IS NULL ORDER BY key DESC LIMIT 1";
        let found = self
            .with(|db| db.query_row(query, [origin_text(from)], |row| row.get::<_, String>(0)).optional());
        found.ok()??.parse().ok()
    }

    /// Whether another session was forked from this one.
    pub fn has_forks(&self, id: &SessionId) -> bool {
        self.has_known_forks(id).unwrap_or_else(|| {
            let is_fork = |paths: Paths| {
                let header = SessionReader::open(paths).ok().and_then(|r| r.header().forked_from.clone());
                header.is_some_and(|origin| origin.id == *id)
            };
            // Who can't look keeps what a fork would need.
            session_files(&self.dir, None).map_or(true, |(all, unread)| {
                !unread.is_empty() || all.into_iter().any(|(paths, ..)| is_fork(paths))
            })
        })
    }

    fn has_known_forks(&self, id: &SessionId) -> Option<bool> {
        if !self.complete().ok()? {
            return None;
        }
        self.ask(|db| {
            db.prepare_cached("SELECT 1 FROM sessions WHERE forked_from = ?1")?.exists([id.as_str()])
        })
        .ok()
    }

    /// Larger than the last use of every session, so that a clock that was set back doesn't
    /// put a new session behind old ones.
    pub fn next_order(&self) -> u64 {
        let last = self.ask(|db| {
            db.query_row("SELECT COALESCE(MAX(used), 0) FROM sessions", [], |row| row.get::<_, i64>(0))
        });
        fsio::now_ms().max(last.map_or(0, |used| used as u64 + 1))
    }
}

/// Each with its length and when it last changed.
type Files = Vec<(Paths, u64, SystemTime)>;

/// Every session file, and the projects whose folder can't be read now. Of a single project that is an error.
fn session_files(sessions: &Path, project: Option<&ProjectId>) -> Result<(Files, Vec<ProjectId>)> {
    let (mut all, mut unread) = (Vec::new(), Vec::new());
    let projects = match project {
        Some(project) => vec![project.clone()],
        None => project::try_folders(sessions).map_err(StoreError::io(sessions))?,
    };
    for one in projects {
        let dir = sessions.join(one.as_str());
        let entries = match fsio::entries(&dir) {
            Ok(entries) => entries,
            Err(error) if project.is_some() => return Err(StoreError::io(&dir)(error)),
            Err(_) => {
                unread.push(one);
                continue;
            }
        };
        for entry in entries {
            let name = entry.file_name();
            // Copies of a sync service and other strangers have names we never give.
            let id =
                name.to_str().and_then(|name| name.strip_suffix(".jsonl")).and_then(|id| id.parse().ok());
            let Some(id) = id else { continue };
            let (len, time) = match fsio::patiently(|| fsio::metadata_now(&entry)) {
                Ok(meta) if meta.is_file() => (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)),
                Err(error) if error.kind() != io::ErrorKind::NotFound => (0, SystemTime::UNIX_EPOCH),
                _ => continue,
            };
            all.push((Paths::new(dir.clone(), id), len, time));
        }
    }
    Ok((all, unread))
}

/// Whether a whole line, or a very long one, stands behind this place. Half a line is what a program that was killed
/// leaves, and nobody can read it.
fn has_a_line(paths: &Paths, from: u64) -> bool {
    let read = || {
        let mut file = fsio::open_ours(&paths.log(), fsio::private_file().read(true)).ok()?;
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut next = Vec::new();
        file.take(LONGEST_HALF).read_to_end(&mut next).ok()?;
        Some(next.contains(&b'\n') || next.len() as u64 == LONGEST_HALF)
    };
    // What can't be read is for whoever reads all of it.
    read().unwrap_or(true)
}

/// Tells one version of the names file from another. Its time is too coarse for that.
fn names_of(paths: &Paths) -> i64 {
    match fsio::patiently(|| fs::read(paths.meta())) {
        Ok(text) => i64::from_le_bytes(*blake3::hash(&text).as_bytes().first_chunk().unwrap_or(&[1; 8])),
        Err(_) => 0,
    }
}

fn modified(path: &Path) -> i64 {
    let time = fs::metadata(path).and_then(|meta| meta.modified()).ok();
    let since = time.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    since.map_or(0, |d| d.as_nanos() as i64)
}

/// Prompts that a step back has taken away are no longer part of the conversation. The name stays when none is
/// left, or nobody would find the session again.
fn leave_out_what_was_taken_back(
    reader: &SessionReader,
    summary: &mut SessionSummary,
    first_prompt: &mut String,
) {
    let Ok(mut prompts) = reader.prompts() else { return };
    prompts.retain(|prompt| prompt.text != "/swarm apply");
    summary.prompts = prompts.len() as u64;
    if let Some(first) = prompts.first() {
        *first_prompt = meta::one_line(first.text.strip_prefix("/goal ").unwrap_or(&first.text));
    }
}

/// Read a session, or only what was added to it. `None` when nothing is new or it is gone. One that is there and can't
/// be read keeps the row it has, or gets one that says so, and every list tries it again.
fn read_session(paths: &Paths, known: Option<&Known>) -> Option<Read> {
    match try_to_read(paths, known) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) if known.is_some() => None,
        // Nothing of it is covered, so it is behind until it was read.
        Err(_) => Some(unreadable(paths, 0)?),
    }
}

fn unreadable(paths: &Paths, covered: u64) -> Option<Read> {
    let project = ProjectId(paths.dir().file_name()?.to_string_lossy().into_owned());
    let changed = meta::read(paths);
    let mut summary = SessionSummary::empty(paths.id().clone(), project);
    summary.title = changed.title.unwrap_or_else(|| "(can't be read)".into());
    (summary.named, summary.damaged) = (true, true);
    // When nobody can tell, it may be the last one of all.
    summary.used_at = match modified(&paths.log()) {
        0 => fsio::now_ms(),
        time => time as u64 / 1_000_000,
    };
    summary.deleted_at = changed.deleted_at;
    let meta = names_of(paths);
    Some(Read { summary, first_prompt: String::new(), covered, meta, texts: Vec::new(), more: false })
}

/// An error means that the system doesn't let us read it now. What is in it is another matter.
fn try_to_read(paths: &Paths, known: Option<&Known>) -> io::Result<Option<Read>> {
    let len = fsio::patiently(|| fs::metadata(paths.log()))?.len();
    let names = names_of(paths);
    if known.is_some_and(|k| (k.covered, k.meta) == (len, names)) {
        return Ok(None);
    }
    let Some(project) = paths.dir().file_name().map(|name| ProjectId(name.to_string_lossy().into_owned()))
    else {
        return Ok(None);
    };
    fsio::patiently(|| fsio::open_ours(&paths.log(), fsio::private_file().read(true)))?;
    let reader = match SessionReader::open(paths.clone()) {
        Ok(reader) => reader,
        Err(StoreError::Io { source, .. }) if is_for_now(&source) => return Err(source),
        // What is in it makes no sense, and still it must not disappear without a word.
        Err(_) => return Ok(unreadable(paths, len)),
    };
    let changed = meta::read(paths);
    // A file only ever grows. One that is shorter is another one. And one that was deleted
    // has nothing in the search any more.
    let known = known.filter(|k| k.covered > 0 && k.covered <= len && k.summary.deleted_at.is_none());
    let header = reader.header();
    let mut summary = known.map_or_else(
        || SessionSummary {
            created_at: header.created_at,
            used_at: header.created_at.max(header.order),
            forked_from: header.forked_from.as_ref().map(|origin| origin.id.clone()),
            imported_from: header.imported_from.as_ref().map(origin_text),
            ..SessionSummary::empty(paths.id().clone(), project)
        },
        |k| k.summary.clone(),
    );
    let mut first_prompt = known.map_or(String::new(), |k| k.first_prompt.clone());
    let mut texts = Vec::new();
    let from = known.map_or(0, |k| reader.first_after(k.covered));
    for at in from..reader.len() {
        let Some(kind) = reader.kind(at) else { continue };
        if !matches!(
            kind,
            EventKind::Prompt | EventKind::Message | EventKind::Usage | EventKind::State | EventKind::Goal
        ) {
            continue;
        }
        // Subagents cost money, but what they say is not what the person looks for.
        if reader.of_agent(at) && kind != EventKind::Usage {
            continue;
        }
        let record = match reader.records(at..at + 1) {
            Err(StoreError::Io { source, .. }) => return Err(source),
            records => records.unwrap_or_default().pop(),
        };
        let Some(record) = record else { continue };
        summary.used_at = summary.used_at.max(record.at);
        match record.known() {
            Some(EventBody::MessageAdded { message })
                if matches!(message.role, Role::User | Role::Assistant) =>
            {
                let whole = if record.long.is_empty() { None } else { reader.whole(&record).ok() };
                let message = match whole.as_ref().and_then(|w| w.known()) {
                    Some(EventBody::MessageAdded { message }) => message,
                    _ => message,
                };
                // What the program puts beside a prompt is nothing anybody looks for.
                let text = if message.role == Role::User {
                    let Some(text) = said_by_person(message) else { continue };
                    text
                } else {
                    message.plain_text()
                };
                if kind == EventKind::Prompt {
                    summary.prompts += 1;
                    if summary.prompts == 1 || first_prompt.is_empty() {
                        first_prompt = meta::one_line(&text);
                    }
                }
                if !text.trim().is_empty() {
                    texts.push((record.seq, text));
                }
            }
            // The person's words too, though no message holds them: a session with nothing else is one to
            // go on with.
            Some(
                EventBody::Goal { goal: Goal { text, rounds: 0, .. }, .. }
                | EventBody::Scheduled { schedule: Schedule { prompt: text, rounds: 0, .. } },
            ) => {
                summary.prompts += 1;
                if summary.prompts == 1 || first_prompt.is_empty() {
                    first_prompt = meta::one_line(text);
                }
                texts.push((record.seq, text.clone()));
            }
            // Work of the person's own is worth coming back to as well.
            Some(EventBody::OwnStarted { command, .. }) => {
                if first_prompt.is_empty() {
                    first_prompt = meta::one_line(&format!("! {command}"));
                }
                texts.push((record.seq, command.clone()));
            }
            Some(EventBody::UsageUpdated { usage, cost, model, .. }) if record.seq > header.copied() => {
                summary.usage += *usage;
                summary.usd += cost.map_or(0.0, |c| c.usd);
                if usage.output > 0 && !reader.of_agent(at) {
                    summary.model = Some(model.clone());
                }
            }
            _ => {}
        }
    }
    if (0..reader.len()).any(|at| reader.kind(at) == Some(EventKind::Rewound) && !reader.of_agent(at)) {
        leave_out_what_was_taken_back(&reader, &mut summary, &mut first_prompt);
    }
    summary.events = reader.len() as u64;
    let recovery = reader.recovery();
    summary.damaged = !recovery.missing.is_empty() || recovery.broken.iter().any(|line| !line.half_written);
    summary.named = changed.title.is_some() || header.title.is_some();
    let name = changed.title.or_else(|| header.title.clone());
    summary.title = name
        .unwrap_or_else(|| if first_prompt.is_empty() { "(no text)".into() } else { first_prompt.clone() });
    (summary.tags, summary.archived, summary.deleted_at) =
        (changed.tags, changed.archived, changed.deleted_at);
    // Half a line at the end is read next time, when it is whole.
    let covered = reader.end().0;
    Ok(Some(Read { summary, first_prompt, covered, meta: names, texts, more: known.is_some() }))
}

/// Whether the system refuses, and not the content.
fn is_for_now(error: &io::Error) -> bool {
    !matches!(
        error.kind(),
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput | io::ErrorKind::UnexpectedEof
    )
}

/// `codex 1798639500000 <id>`: what the index keeps about an import. The first word is shown.
fn origin_text(from: &Imported) -> String {
    format!("{} {} {}", from.agent, from.used_at, from.id)
}

impl SessionSummary {
    /// Nothing in its file could be read, so all but its name and its time is unknown.
    pub fn is_unread(&self) -> bool {
        self.damaged && self.events == 0
    }

    /// For showing, only the name of the other agent.
    fn shown(mut self) -> Self {
        self.imported_from = self.imported_from.and_then(|from| Some(from.split(' ').next()?.to_owned()));
        self
    }

    fn empty(id: SessionId, project: ProjectId) -> Self {
        Self {
            id,
            project,
            title: String::new(),
            named: false,
            tags: Vec::new(),
            model: None,
            usd: 0.0,
            usage: Usage::default(),
            events: 0,
            prompts: 0,
            created_at: 0,
            used_at: 0,
            archived: false,
            deleted_at: None,
            forked_from: None,
            imported_from: None,
            damaged: false,
        }
    }
}

const COLUMNS: &str = "id, project, title, named, tags, model, usd, input, cache_read, cache_write, output, reasoning,
  events, prompts, created, used, archived, deleted, forked_from, imported_from, damaged, first_prompt, covered, meta";

fn known_of(row: &Row) -> rusqlite::Result<Known> {
    let number = |name: &str| row.get::<_, i64>(name).map(|n| n as u64);
    let id: String = row.get("id")?;
    let bad = |e: StoreError| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    };
    let forked: Option<String> = row.get("forked_from")?;
    let summary = SessionSummary {
        id: id.parse().map_err(bad)?,
        project: ProjectId(row.get("project")?),
        title: row.get("title")?,
        named: row.get("named")?,
        tags: serde_json::from_str(&row.get::<_, String>("tags")?).unwrap_or_default(),
        model: row.get("model")?,
        usd: row.get("usd")?,
        usage: Usage {
            input: number("input")?,
            cache_read: number("cache_read")?,
            cache_write: number("cache_write")?,
            output: number("output")?,
            reasoning: number("reasoning")?,
        },
        events: number("events")?,
        prompts: number("prompts")?,
        created_at: number("created")?,
        used_at: number("used")?,
        archived: row.get("archived")?,
        deleted_at: row.get::<_, Option<i64>>("deleted")?.map(|at| at as u64),
        forked_from: forked.and_then(|id| id.parse().ok()),
        imported_from: row.get("imported_from")?,
        damaged: row.get("damaged")?,
    };
    Ok(Known {
        summary,
        first_prompt: row.get("first_prompt")?,
        covered: number("covered")?,
        meta: row.get("meta")?,
    })
}

fn put(db: &Connection, read: &Read) -> rusqlite::Result<()> {
    let one = &read.summary;
    let id = one.id.as_str();
    // Deleted means that no search finds it any more, at once.
    if !read.more || one.deleted_at.is_some() {
        drop_texts(db, id)?;
    }
    let tags = serde_json::to_string(&one.tags).unwrap_or_else(|_| "[]".into());
    db.prepare_cached(&format!(
        "INSERT INTO sessions({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
           ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)
         ON CONFLICT(id) DO UPDATE SET project = excluded.project, title = excluded.title, named = excluded.named,
           tags = excluded.tags, model = excluded.model, usd = excluded.usd, input = excluded.input,
           cache_read = excluded.cache_read, cache_write = excluded.cache_write, output = excluded.output,
           reasoning = excluded.reasoning, events = excluded.events, prompts = excluded.prompts,
           created = excluded.created, used = excluded.used, archived = excluded.archived, deleted = excluded.deleted,
           forked_from = excluded.forked_from, imported_from = excluded.imported_from, damaged = excluded.damaged,
           first_prompt = excluded.first_prompt, covered = excluded.covered, meta = excluded.meta"
    ))?
    .execute(params![
        id,
        one.project.as_str(),
        one.title,
        one.named,
        tags,
        one.model,
        one.usd,
        one.usage.input as i64,
        one.usage.cache_read as i64,
        one.usage.cache_write as i64,
        one.usage.output as i64,
        one.usage.reasoning as i64,
        one.events as i64,
        one.prompts as i64,
        one.created_at as i64,
        one.used_at as i64,
        one.archived,
        one.deleted_at.map(|at| at as i64),
        one.forked_from.as_ref().map(SessionId::as_str),
        one.imported_from,
        one.damaged,
        read.first_prompt,
        read.covered as i64,
        read.meta,
    ])?;
    if one.deleted_at.is_some() {
        return Ok(());
    }
    let key: i64 =
        db.prepare_cached("SELECT key FROM sessions WHERE id = ?1")?.query_row([id], |row| row.get(0))?;
    let scope = scope(one.project.as_str());
    // A name can change, so it is written again each time. The first prompt is in it already.
    let mut titles =
        db.prepare_cached("DELETE FROM places WHERE session = ?1 AND seq IS NULL RETURNING key")?;
    let old: Vec<i64> = titles.query_map([key], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
    for old in old {
        db.prepare_cached("DELETE FROM texts WHERE rowid = ?1")?.execute([old])?;
    }
    let add = |seq: Option<u64>, text: &str| -> rusqlite::Result<()> {
        db.prepare_cached("INSERT INTO places(session, seq) VALUES (?1, ?2)")?
            .execute(params![key, seq.map(|s| s as i64)])?;
        let row = db.last_insert_rowid();
        db.prepare_cached("INSERT INTO texts(rowid, body, scope) VALUES (?1, ?2, ?3)")?
            .execute(params![row, text, scope])?;
        Ok(())
    };
    if one.named {
        add(None, &separate(&one.title))?;
    }
    for (seq, text) in &read.texts {
        add(Some(*seq), &separate(beginning(text, MOST_TEXT)))?;
    }
    Ok(())
}

/// Each session with its newest match.
fn matching(
    db: &Connection,
    wanted: &str,
    archived: Option<bool>,
    limit: usize,
) -> rusqlite::Result<Vec<(SessionSummary, Option<u64>)>> {
    let only = match archived {
        Some(archived) => {
            format!("JOIN sessions s ON s.key = p.session AND s.archived = {}", i64::from(archived))
        }
        None => String::new(),
    };
    let mut rows = db.prepare_cached(&format!(
        "SELECT p.session, p.seq FROM texts t JOIN places p ON p.key = t.rowid {only}
         WHERE texts MATCH ?1 ORDER BY t.rowid DESC LIMIT ?2"
    ))?;
    let mut one = db.prepare_cached(&format!("SELECT {COLUMNS} FROM sessions WHERE key = ?1"))?;
    let mut seen = HashSet::new();
    let mut hits = Vec::new();
    let mut rows = rows.query(params![wanted, MOST_ROWS as i64])?;
    while let Some(row) = rows.next()? {
        let session: i64 = row.get(0)?;
        if seen.insert(session) {
            let summary = one.query_row([session], known_of)?.summary.shown();
            hits.push((summary, row.get::<_, Option<i64>>(1)?.map(|seq| seq as u64)));
            if hits.len() == limit {
                break;
            }
        }
    }
    Ok(hits)
}

fn drop_texts(db: &Connection, id: &str) -> rusqlite::Result<()> {
    let places = "SELECT p.key FROM places p JOIN sessions s ON s.key = p.session WHERE s.id = ?1";
    db.prepare_cached(&format!("DELETE FROM texts WHERE rowid IN ({places})"))?.execute([id])?;
    db.prepare_cached(&format!("DELETE FROM places WHERE key IN ({places})"))?.execute([id])?;
    Ok(())
}

/// SQLite keeps what was written in a log beside the file until the last window closes, and longer when that one is
/// killed. What a session said would stay in there after the session is gone. Somebody who reads is waited for. When
/// that takes too long, the next refresh does it.
fn empty_log(db: &Connection) -> rusqlite::Result<()> {
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
}

fn drop_session(db: &Connection, id: &str) -> rusqlite::Result<()> {
    drop_texts(db, id)?;
    db.prepare_cached("DELETE FROM sessions WHERE id = ?1")?.execute([id])?;
    Ok(())
}

fn beginning(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// One word that stands for a project in the index.
fn scope(project: &str) -> String {
    project.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// Languages that write without spaces, where every character is found by itself.
fn is_wordless(c: char) -> bool {
    matches!(c, '\u{0e00}'..='\u{0eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{3040}'..='\u{30ff}'
        | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

fn separate(text: &str) -> String {
    if !text.contains(is_wordless) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        if is_wordless(c) {
            out.extend([' ', c, ' ']);
        } else {
            out.push(c);
        }
    }
    out
}

/// The search as FTS5 wants it: each word in quotes, where nothing is special, and the last
/// as a beginning. `None` when there is no letter or digit to look for.
fn match_expression(text: &str) -> Option<String> {
    let mut words: Vec<String> = text
        .split(|c: char| c.is_whitespace() || c == '\0')
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .take(20)
        .map(|word| format!("\"{}\"", separate(beginning(word, 200)).trim().replace('"', "\"\"")))
        .collect();
    // An unfinished word of a language with words may go on.
    if !text.ends_with(char::is_whitespace)
        && let Some(last) = words.last_mut()
    {
        last.push('*');
    }
    (!words.is_empty()).then(|| format!("body : ({})", words.join(" AND ")))
}

/// The part of `text` around the first word that matches, and where the words are in it.
fn snippet(text: &str, words: &[String]) -> (String, Vec<Range<usize>>) {
    const BEFORE: usize = 40;
    const LONG: usize = 160;
    // Compared character by character, because some change their length in lower case.
    let shown: Vec<char> = {
        let mut last = ' ';
        let one_line = beginning(text, MOST_TEXT).chars().map(|c| if c.is_whitespace() { ' ' } else { c });
        one_line.filter(|&c| !c.is_control()).filter(|&c| (c != ' ' || last != ' ', last = c).0).collect()
    };
    let lower: Vec<char> = shown.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let words: Vec<Vec<char>> = words.iter().map(|w| w.chars().collect()).collect();
    let starts = |at: usize| words.iter().filter(|w| lower[at..].starts_with(w)).map(Vec::len).max();
    let first = (0..lower.len()).find(|&at| starts(at).is_some()).unwrap_or(0);
    let from = first.saturating_sub(BEFORE);
    let to = (from + LONG).min(shown.len());

    let mut out = String::new();
    let mut matches: Vec<Range<usize>> = Vec::new();
    if from > 0 {
        out.push('…');
    }
    let mut marked_to = 0;
    for (at, c) in shown.iter().enumerate().take(to).skip(from) {
        if at >= marked_to
            && let Some(len) = starts(at)
        {
            marked_to = (at + len).min(to);
            matches.push(out.len()..out.len());
        }
        out.push(*c);
        if at < marked_to
            && let Some(last) = matches.last_mut()
        {
            last.end = out.len();
        }
    }
    if to < shown.len() {
        out.push('…');
    }
    (out, matches)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewSession, Store};

    /// Somebody reads a session for the list, and it is erased, deleted or renamed before what they read is
    /// stored. The old state never comes back.
    #[test]
    fn what_was_read_before_a_change_is_not_stored_after_it() {
        let place = tempfile::tempdir().unwrap();
        let store = Store::open(place.path().join("data")).unwrap();
        let folder = place.path().join("data/sessions");
        // Without the folder there is no index yet, and lists would come from the files.
        fs::create_dir_all(&folder).unwrap();
        store.refresh_index().unwrap();
        assert_eq!(store.index_state(), IndexState::Ready);
        let index = Index::new(folder);
        let titles = |query: &ListQuery| {
            let page = store.list(query).unwrap().sessions;
            page.into_iter().map(|session| session.title).collect::<Vec<_>>()
        };
        let (all, deleted) = (ListQuery::default(), ListQuery { deleted: true, ..ListQuery::default() });
        type Case<'a> = (&'a dyn Fn(&SessionId), &'a [&'a str], &'a [&'a str]);
        let changes: [Case<'_>; 3] = [
            (&|id| store.erase(id).unwrap(), &[], &[]),
            (&|id| store.delete(id).unwrap(), &[], &["one"]),
            (&|id| store.rename(id, "two").unwrap(), &["two"], &["one"]),
        ];
        for (change, listed, gone) in changes {
            let new = NewSession { cwd: place.path().into(), title: Some("one".into()), id: None };
            let session = store.create(new).unwrap();
            let _ = session.append(None, EventBody::Notice { text: "x".into() }).unwrap();
            session.sync().unwrap();
            let (id, paths) = (session.id().clone(), session.paths().clone());
            drop(session);
            let read = read_session(&paths, None).unwrap();
            change(&id);
            index.put_all(&[read]).unwrap();
            assert_eq!((titles(&all), titles(&deleted)), (owned(listed), owned(gone)));
        }
    }

    fn owned(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// STATE-052, STATE-053: whatever is typed is text.
    #[test]
    fn nothing_in_a_search_is_special() {
        assert_eq!(match_expression("--delete me").unwrap(), r#"body : ("--delete" AND "me"*)"#);
        assert_eq!(match_expression(r#"a"b OR "#).unwrap(), r#"body : ("a""b" AND "OR")"#);
        assert_eq!(match_expression("数据").unwrap(), "body : (\"数  据\"*)");
        for nothing in ["", "  ", "--", "\"*"] {
            assert_eq!(match_expression(nothing), None);
        }
    }

    #[test]
    fn a_snippet_shows_the_match_in_its_place() {
        let words = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let (text, marks) = snippet("Fix the\n\tLOGIN bug\u{1b}[2J in login.rs", &words("login"));
        assert_eq!(text, "Fix the LOGIN bug[2J in login.rs");
        assert_eq!(marks.iter().map(|m| &text[m.clone()]).collect::<Vec<_>>(), ["LOGIN", "login"]);
        let long = format!("{} İstanbul Größe {}", "x ".repeat(500), "y ".repeat(500));
        let (text, marks) = snippet(&long, &words("größe"));
        assert!(text.starts_with('…') && text.ends_with('…') && text.chars().count() < 170);
        assert_eq!(&text[marks[0].clone()], "Größe");
        assert_eq!(snippet("", &words("a")), (String::new(), vec![]));
    }
}
