//! What is kept of the project's past: contents, once each, and who changed what when.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};

use super::{
    ChangeSource, ContentId, FileState, Uncovered, UncoveredReason,
    place::{Kept, Stat},
};
use crate::{Result, StoreError, database, fsio};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS contents(
  id TEXT PRIMARY KEY, bytes INTEGER NOT NULL, stored INTEGER NOT NULL,
  hash TEXT, -- of a clone, once somebody had to know
  data BLOB  -- compressed; NULL for a clone, which is a file of its own
);
CREATE TABLE IF NOT EXISTS changes(
  id INTEGER PRIMARY KEY AUTOINCREMENT, session TEXT NOT NULL, event INTEGER NOT NULL,
  call TEXT NOT NULL, agent TEXT, source TEXT NOT NULL, at INTEGER NOT NULL,
  done INTEGER NOT NULL,
  owed TEXT, -- done, but not yet forced to the disk; the run of the machine it was done in
  rewound TEXT -- the event a rewind still has to add to its session
);
CREATE INDEX IF NOT EXISTS changes_session ON changes(session, event);
CREATE TABLE IF NOT EXISTS files(
  change INTEGER NOT NULL, path TEXT NOT NULL, before TEXT NOT NULL, after TEXT NOT NULL,
  before_content TEXT, after_content TEXT, written_over INTEGER NOT NULL DEFAULT 0,
  maybe_theirs INTEGER NOT NULL DEFAULT 0, -- a command left it so, or the person did meanwhile; 2: rather they did
  PRIMARY KEY(change, path)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS files_path ON files(path, change);
CREATE TABLE IF NOT EXISTS uncovered(change INTEGER NOT NULL, path TEXT NOT NULL, reason TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS known(
  path TEXT PRIMARY KEY, size INTEGER, modified INTEGER, changed INTEGER, number INTEGER, mode INTEGER,
  state TEXT NOT NULL, content TEXT
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS left_out(
  path TEXT PRIMARY KEY, reason TEXT NOT NULL, modified INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS forgotten(session TEXT PRIMARY KEY, event INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS watches(
  id INTEGER PRIMARY KEY AUTOINCREMENT, session TEXT NOT NULL, event INTEGER NOT NULL,
  call TEXT NOT NULL, agent TEXT, command TEXT NOT NULL DEFAULT '', began INTEGER NOT NULL DEFAULT 0,
  behind INTEGER NOT NULL DEFAULT 0, -- it goes on in the background; 2: it began there
  alone INTEGER NOT NULL DEFAULT 0, -- the person was looking on from its start to its end
  unseen INTEGER NOT NULL DEFAULT 0, -- it began before the look at the project was over
  ended INTEGER NOT NULL DEFAULT 0 -- and what it changed is still looked for
);
CREATE TABLE IF NOT EXISTS facts(name TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;
";

/// Columns that came later, for a history that was begun without them.
fn add_missing_columns(db: &Connection) -> rusqlite::Result<()> {
    let columns = [
        ("files", "maybe_theirs", "INTEGER NOT NULL DEFAULT 0"),
        ("watches", "command", "TEXT NOT NULL DEFAULT ''"),
        ("watches", "began", "INTEGER NOT NULL DEFAULT 0"),
        ("watches", "behind", "INTEGER NOT NULL DEFAULT 0"),
        ("watches", "alone", "INTEGER NOT NULL DEFAULT 0"),
        ("watches", "unseen", "INTEGER NOT NULL DEFAULT 0"),
        ("watches", "ended", "INTEGER NOT NULL DEFAULT 0"),
    ];
    for (table, column, kind) in columns {
        let query = "SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2";
        if !db.prepare(query)?.exists([table, column])? {
            db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    Ok(())
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::*;
        let text = match error.sqlite_error_code() {
            Some(DiskFull) => "the disk is full, so the old contents of files can't be kept for undo".into(),
            Some(ReadOnly | CannotOpen | PermissionDenied) => {
                "the data folder can't be written to, so the old contents of files can't be kept for undo"
                    .into()
            }
            _ => format!("the undo history: {error}"),
        };
        Self::Changes(text)
    }
}

/// The part of the work a change belongs to.
#[derive(Debug, Clone)]
pub(crate) struct Origin {
    pub session: String,
    /// The last event of the session when it happened. For a rewind, its own event.
    pub event: u64,
    pub call: String,
    pub agent: Option<String>,
}

/// One file of one change.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    /// Later ones have higher numbers.
    pub change: i64,
    /// The one it belongs to.
    pub event: u64,
    pub at: u64,
    pub path: String,
    pub before: Kept,
    pub after: Kept,
    pub source: ChangeSource,
    pub ours: bool,
    pub written_over: bool,
    /// Nothing speaks for the command, so it may be the work of the person.
    pub maybe_theirs: bool,
    /// More speaks for the person than for the command, which only ran in the background. Undo asks about it,
    /// and it doesn't count as the work of the session.
    pub rather_theirs: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct KnownFile {
    pub stat: Stat,
    pub kept: Kept,
}

pub(crate) struct Db {
    pub db: Connection,
    dir: PathBuf,
}

pub(crate) fn content_of(state: &FileState) -> Option<&str> {
    match state {
        FileState::File { content, .. } => Some(&content.0),
        _ => None,
    }
}

fn to_json(kept: &Kept) -> Result<String> {
    serde_json::to_string(kept).map_err(|e| StoreError::Changes(e.to_string()))
}

fn from_json(text: &str) -> Result<Kept> {
    serde_json::from_str(text).map_err(|e| StoreError::Changes(format!("the undo history: {e}")))
}

fn source_name(source: ChangeSource) -> &'static str {
    match source {
        ChangeSource::Edit => "edit",
        ChangeSource::Command => "command",
        ChangeSource::Rewind => "rewind",
    }
}

fn source_of(name: &str) -> ChangeSource {
    match name {
        "edit" => ChangeSource::Edit,
        "rewind" => ChangeSource::Rewind,
        _ => ChangeSource::Command,
    }
}

const FILE: &str = "undo-v1.sqlite";

impl Db {
    pub fn open(dir: &Path) -> Result<Self> {
        fsio::private_dir(&dir.join("clones")).map_err(StoreError::io(dir))?;
        fsio::private_dir(dir).map_err(StoreError::io(dir))?;
        let path = dir.join(FILE);
        let _alone = database::alone(&path);
        database::make(&path).map_err(StoreError::io(&path))?;
        let db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(20))?;
        db.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
        // On a network disk it stays with the older way of working, which is slower and safe.
        let _: String = db.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "secure_delete", "ON")?;
        db.execute_batch(SCHEMA)?;
        db.execute_batch(super::belongs::SCHEMA)?;
        add_missing_columns(&db)?;
        Ok(Self { db, dir: dir.into() })
    }

    pub fn never_wait_for_the_disk(&self) -> Result<()> {
        Ok(self.db.pragma_update(None, "synchronous", "OFF")?)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn clones(&self) -> PathBuf {
        self.dir.join("clones")
    }

    pub fn transaction<T>(&mut self, run: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let transaction = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done = run(&transaction)?;
        transaction.commit()?;
        Ok(done)
    }

    pub fn fact(&self, name: &str) -> Result<i64> {
        let found = self
            .db
            .query_row("SELECT value FROM facts WHERE name = ?1", [name], |row| row.get(0))
            .optional()?;
        Ok(found.unwrap_or(0))
    }

    pub fn known(&self) -> Result<HashMap<String, KnownFile>> {
        let mut query =
            self.db.prepare("SELECT path, size, modified, changed, number, mode, state FROM known")?;
        let mut rows = query.query([])?;
        let mut all = HashMap::new();
        while let Some(row) = rows.next()? {
            let stat = Stat {
                size: row.get::<_, i64>(1)? as u64,
                modified: row.get(2)?,
                changed: row.get(3)?,
                number: row.get::<_, i64>(4)? as u64,
                mode: row.get(5)?,
            };
            let kept = from_json(row.get_ref(6)?.as_str().map_err(rusqlite::Error::from)?)?;
            all.insert(row.get(0)?, KnownFile { stat, kept });
        }
        Ok(all)
    }

    /// What undo doesn't cover, why, and when it last changed.
    pub fn left_out(&self) -> Result<HashMap<String, (UncoveredReason, i64)>> {
        let mut query = self.db.prepare("SELECT path, reason, modified FROM left_out")?;
        let rows = query
            .query_map([], |row| Ok((row.get(0)?, (reason_of(&row.get::<_, String>(1)?), row.get(2)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The last event of a session whose changes were cleaned up.
    pub fn forgotten(&self, session: &str) -> Result<u64> {
        let query = "SELECT event FROM forgotten WHERE session = ?1";
        let event: Option<i64> = self.db.query_row(query, [session], |row| row.get(0)).optional()?;
        Ok(event.unwrap_or(0) as u64)
    }

    /// What this session's changes since `event`, and every other change after the first of
    /// them, did, oldest first.
    pub fn rows_since(&self, session: &str, event: u64) -> Result<Vec<Row>> {
        self.rows_between(session, event, None)
    }

    /// The same, where only what the session did before `until` counts as its own.
    pub fn rows_between(&self, session: &str, event: u64, until: Option<u64>) -> Result<Vec<Row>> {
        let first: Option<i64> = self.db.query_row(
            "SELECT MIN(id) FROM changes WHERE session = ?1 AND event >= ?2 AND done = 1",
            params![session, event as i64],
            |row| row.get(0),
        )?;
        let Some(first) = first else { return Ok(Vec::new()) };
        self.rows("c.id >= ?1 AND c.done = 1", params![first], |s, e| {
            s == session && e >= event && until.is_none_or(|until| e < until)
        })
    }

    /// Changes made after one that was seen already.
    pub fn rows_after(&self, change: i64) -> Result<Vec<Row>> {
        self.rows("c.id > ?1 AND c.done = 1", params![change], |_, _| false)
    }

    pub fn rows_of(&self, change: i64) -> Result<Vec<Row>> {
        self.rows("c.id = ?1", params![change], |_, _| true)
    }

    fn rows(
        &self,
        which: &str,
        with: &[&dyn rusqlite::ToSql],
        ours: impl Fn(&str, u64) -> bool,
    ) -> Result<Vec<Row>> {
        let mut query = self.db.prepare(&format!(
            "SELECT c.id, f.path, f.before, f.after, c.source, c.session, c.event, f.written_over, f.maybe_theirs, c.at
             FROM changes c JOIN files f ON f.change = c.id WHERE {which} ORDER BY c.id, f.path"
        ))?;
        let mut rows = query.query(with)?;
        let mut all = Vec::new();
        while let Some(row) = rows.next()? {
            let text = |i| row.get_ref(i).and_then(|v| v.as_str().map_err(Into::into));
            all.push(Row {
                change: row.get(0)?,
                event: row.get::<_, i64>(6)? as u64,
                at: row.get::<_, i64>(9)? as u64,
                path: row.get(1)?,
                before: from_json(text(2)?)?,
                after: from_json(text(3)?)?,
                source: source_of(text(4)?),
                ours: ours(text(5)?, row.get::<_, i64>(6)? as u64),
                written_over: row.get(7)?,
                maybe_theirs: row.get::<_, i64>(8)? > 0,
                rather_theirs: row.get::<_, i64>(8)? > 1,
            });
        }
        Ok(all)
    }

    pub fn uncovered_since(&self, session: &str, event: u64) -> Result<Vec<(String, UncoveredReason)>> {
        let mut query = self.db.prepare(
            "SELECT DISTINCT u.path, u.reason FROM uncovered u JOIN changes c ON c.id = u.change
             WHERE c.session = ?1 AND c.event >= ?2 ORDER BY u.path",
        )?;
        let rows = query.query_map(params![session, event as i64], |row| {
            Ok((row.get(0)?, reason_of(&row.get::<_, String>(1)?)))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Changes that were begun and not finished. Only true while nobody else changes files.
    pub fn unfinished(&self) -> Result<Vec<(i64, ChangeSource)>> {
        let mut query = self.db.prepare("SELECT id, source FROM changes WHERE done = 0 ORDER BY id DESC")?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, source_of(&row.get::<_, String>(1)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Changes that were not forced to the disk, and the run of the machine they were made in.
    pub fn owed(&self) -> Result<Vec<(i64, String)>> {
        let mut query = self.db.prepare("SELECT id, owed FROM changes WHERE owed IS NOT NULL ORDER BY id")?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether a later change touched the same path.
    pub fn is_last(&self, change: i64, path: &str) -> Result<bool> {
        let last: i64 =
            self.db.query_row("SELECT MAX(change) FROM files WHERE path = ?1", [path], |row| row.get(0))?;
        Ok(last == change)
    }

    /// Bytes on the disk that are only there for undo.
    pub fn stored(&self) -> Result<u64> {
        let sum: i64 = self.db.query_row(
            "SELECT COALESCE(SUM(stored), 0) FROM contents
             WHERE data IS NOT NULL OR id NOT IN (SELECT content FROM known WHERE content IS NOT NULL)",
            [],
            |row| row.get(0),
        )?;
        Ok(sum as u64)
    }

    /// Forget old changes, then every content nobody needs. Returns the bytes that are free.
    pub fn clean(&mut self, disk: u64, before: u64, session_exists: &dyn Fn(&str) -> bool) -> Result<u64> {
        let start = self.stored()?;
        let forget = |db: &Connection, id: i64| -> Result<()> {
            db.execute(
                "INSERT INTO forgotten SELECT session, event FROM changes WHERE id = ?1
                 ON CONFLICT(session) DO UPDATE SET event = MAX(event, excluded.event)",
                [id],
            )?;
            for table in ["files", "uncovered"] {
                db.execute(&format!("DELETE FROM {table} WHERE change = ?1"), [id])?;
            }
            db.execute("DELETE FROM changes WHERE id = ?1", [id])?;
            Ok(())
        };
        let mut changes: Vec<(i64, String, i64)> = {
            let mut query =
                self.db.prepare("SELECT id, session, at FROM changes WHERE done = 1 ORDER BY id")?;
            let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let sessions: HashMap<String, bool> = changes
            .iter()
            .map(|c| c.1.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .map(|s| (s.clone(), session_exists(&s)))
            .collect();
        self.transaction(|db| {
            for (id, _, _) in changes
                .extract_if(.., |(_, session, at)| (*at as u64) < before || !sessions[session.as_str()])
            {
                forget(db, id)?;
            }
            Ok(())
        })?;
        self.drop_unused()?;
        // The oldest go first, in steps, because contents are shared.
        let step = (changes.len() / 50).max(1);
        let mut oldest = changes.into_iter().map(|(id, _, _)| id);
        while self.stored()? > disk {
            let some: Vec<i64> = oldest.by_ref().take(step).collect();
            if some.is_empty() {
                break;
            }
            self.transaction(|db| some.iter().try_for_each(|&id| forget(db, id)))?;
            self.drop_unused()?;
        }
        self.db.execute_batch("PRAGMA incremental_vacuum")?;
        Ok(start.saturating_sub(self.stored()?))
    }

    fn drop_unused(&mut self) -> Result<()> {
        let gone: Vec<String> = self.transaction(|db| {
            let mut query = db.prepare(
                "DELETE FROM contents WHERE id NOT IN (
                   SELECT content FROM known WHERE content IS NOT NULL
                   UNION SELECT before_content FROM files WHERE before_content IS NOT NULL
                   UNION SELECT after_content FROM files WHERE after_content IS NOT NULL)
                 RETURNING id",
            )?;
            let rows = query.query_map([], |row| row.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })?;
        for id in gone.iter().filter(|id| is_clone(id)) {
            // One that stays behind is found by `drop_stray_clones`.
            let _ = fs::remove_file(self.clones().join(id));
        }
        Ok(())
    }

    /// Clones that were made just before a crash and never written down.
    pub fn drop_stray_clones(&self) -> Result<()> {
        let mut query = self.db.prepare("SELECT 1 FROM contents WHERE id = ?1")?;
        for entry in fs::read_dir(self.clones()).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if !query.exists([name.to_string_lossy()])? {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }
}

pub(crate) fn put_known(db: &Connection, path: &str, file: &KnownFile) -> Result<()> {
    db.prepare_cached("INSERT OR REPLACE INTO known VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?.execute(
        params![
            path,
            file.stat.size as i64,
            file.stat.modified,
            file.stat.changed,
            file.stat.number as i64,
            file.stat.mode,
            to_json(&file.kept)?,
            content_of(&file.kept.state),
        ],
    )?;
    Ok(())
}

pub(crate) fn drop_known(db: &Connection, path: &str) -> Result<()> {
    db.prepare_cached("DELETE FROM known WHERE path = ?1")?.execute([path])?;
    Ok(())
}

pub(crate) fn set_fact(db: &Connection, name: &str, value: i64) -> Result<()> {
    db.prepare_cached("INSERT OR REPLACE INTO facts VALUES (?1, ?2)")?.execute(params![name, value])?;
    Ok(())
}

pub(crate) fn put_change(
    db: &Connection,
    origin: &Origin,
    source: ChangeSource,
    files: &[(String, Kept, Kept)],
    done: bool,
) -> Result<i64> {
    db.prepare_cached(
        "INSERT INTO changes(session, event, call, agent, source, at, done) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        origin.session,
        origin.event as i64,
        origin.call,
        origin.agent,
        source_name(source),
        fsio::now_ms() as i64,
        done
    ])?;
    let change = db.last_insert_rowid();
    let mut insert = db.prepare_cached(
        "INSERT INTO files(change, path, before, after, before_content, after_content) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (path, before, after) in files {
        let (was, is) = (content_of(&before.state), content_of(&after.state));
        insert.execute(params![change, path, to_json(before)?, to_json(after)?, was, is])?;
    }
    Ok(change)
}

pub(crate) fn put_uncovered(
    db: &Connection,
    change: i64,
    uncovered: &[Uncovered],
    name: impl Fn(&Path) -> String,
) -> Result<()> {
    let mut insert = db.prepare_cached("INSERT INTO uncovered VALUES (?1, ?2, ?3)")?;
    for one in uncovered.iter().filter(|one| one.changed) {
        insert.execute(params![change, name(&one.path), reason_name(one.reason)])?;
    }
    Ok(())
}

pub(crate) fn reason_name(reason: UncoveredReason) -> &'static str {
    use UncoveredReason::*;
    match reason {
        Ignored => "ignored",
        Excluded => "excluded",
        VersionControl => "version_control",
        TooLarge => "too_large",
        TooManyFiles => "too_many_files",
        Unreadable => "unreadable",
        Busy => "busy",
        NoSpace => "no_space",
        NotReady => "not_ready",
        Forgotten => "forgotten",
        OnlyOnline => "only_online",
        TooWide => "too_wide",
        Elsewhere => "elsewhere",
        Replaced => "replaced",
    }
}

fn reason_of(name: &str) -> UncoveredReason {
    use UncoveredReason::*;
    [
        Ignored,
        Excluded,
        VersionControl,
        TooLarge,
        TooManyFiles,
        Busy,
        NoSpace,
        NotReady,
        Forgotten,
        OnlyOnline,
        TooWide,
        Elsewhere,
        Replaced,
    ]
    .into_iter()
    .find(|reason| reason_name(*reason) == name)
    .unwrap_or(Unreadable)
}

fn is_clone(id: &str) -> bool {
    id.starts_with("clone-")
}

/// A content that was saved, and how.
pub(crate) struct Saved {
    pub id: ContentId,
    pub bytes: u64,
    /// Compressed, unless it is a clone or was there before.
    pub data: Option<Vec<u8>>,
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex()[..40].to_owned()
}

impl Saved {
    pub fn of(bytes: &[u8]) -> Result<Self> {
        let data = zstd::bulk::compress(bytes, 1).map_err(|e| StoreError::Changes(e.to_string()))?;
        Ok(Self { id: ContentId(hash(bytes)), bytes: bytes.len() as u64, data: Some(data) })
    }

    /// Only its hash is known, because it was too large to keep. It can be recognised, and
    /// not brought back.
    pub fn only_hash(hash: &str) -> ContentId {
        ContentId(format!("unsaved-{hash}"))
    }

    pub fn new_clone(bytes: u64) -> Result<Self> {
        let name = fsio::random::<12>().map_err(|e| StoreError::Changes(e.to_string()))?;
        Ok(Self { id: ContentId(format!("clone-{}", fsio::hex(&name))), bytes, data: None })
    }

    pub fn put(&self, db: &Connection) -> Result<()> {
        let stored = self.data.as_ref().map_or(self.bytes, |data| data.len() as u64);
        db.prepare_cached("INSERT OR IGNORE INTO contents(id, bytes, stored, data) VALUES (?1, ?2, ?3, ?4)")?
            .execute(params![self.id.0, self.bytes as i64, stored as i64, self.data])?;
        Ok(())
    }
}

/// Reads contents.
pub(crate) struct Contents {
    db: Connection,
    clones: PathBuf,
}

/// The bytes of a content, or where they are.
pub(crate) enum Held {
    Bytes(Vec<u8>),
    Clone(PathBuf),
}

impl Contents {
    pub fn open(dir: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(dir.join(FILE), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(20))?;
        Ok(Self { db, clones: dir.join("clones") })
    }

    pub fn get(&self, id: &ContentId) -> Result<Held> {
        if id.0.starts_with("unsaved-") {
            return Err(StoreError::Changes("this content was too large to be saved".into()));
        }
        if is_clone(&id.0) {
            let path = self.clones.join(&id.0);
            return if path.is_file() { Ok(Held::Clone(path)) } else { Err(gone()) };
        }
        let mut query = self.db.prepare_cached("SELECT bytes, data FROM contents WHERE id = ?1")?;
        let found = query
            .query_row([&id.0], |row| Ok((row.get::<_, i64>(0)? as usize, row.get::<_, Vec<u8>>(1)?)))
            .optional()?;
        let (bytes, data) = found.ok_or_else(gone)?;
        let content = zstd::bulk::decompress(&data, bytes).map_err(|e| StoreError::Changes(e.to_string()))?;
        // Rather nothing than something else than what was there.
        if hash(&content) != id.0 {
            return Err(StoreError::Changes(
                "the undo history is damaged because a saved copy has changed".into(),
            ));
        }
        Ok(Held::Bytes(content))
    }

    pub fn bytes(&self, id: &ContentId) -> Result<Vec<u8>> {
        match self.get(id)? {
            Held::Bytes(bytes) => Ok(bytes),
            Held::Clone(path) => fs::read(&path).map_err(StoreError::io(path)),
        }
    }

    /// The hash of a content. A clone is read for it, which is why it isn't done before.
    pub fn hash(&self, id: &ContentId) -> Result<String> {
        if !is_clone(&id.0) {
            return Ok(id.0.trim_start_matches("unsaved-").to_owned());
        }
        let path = self.clones.join(&id.0);
        let file = File::open(&path).map_err(|_| gone())?;
        hash_file(&file).map_err(StoreError::io(path))
    }
}

pub(crate) fn hash_file(file: &File) -> std::io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    std::io::copy(&mut std::io::BufReader::with_capacity(1 << 20, file), &mut hasher)?;
    Ok(hasher.finalize().to_hex()[..40].to_owned())
}

fn gone() -> StoreError {
    StoreError::Changes("a saved copy was removed during cleanup and can't be restored".into())
}
