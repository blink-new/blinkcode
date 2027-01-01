//! Which folder a history of changes belongs to.
//!
//! Its paths are relative, so that it survives a move of the project. In another folder they would name
//! other files, and in a copy or a second worktree even files with the same content. So a history is only
//! ever used with the folder it was written for: the same folder on the same disk, whatever it is called now.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use super::{db::Db, path_text};
use crate::{Result, StoreError, project};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS folder(only_one INTEGER PRIMARY KEY CHECK(only_one = 1), path TEXT NOT NULL, identity TEXT);
CREATE TABLE IF NOT EXISTS elsewhere(session TEXT NOT NULL, history TEXT NOT NULL, PRIMARY KEY(session, history))
  WITHOUT ROWID;
";

/// A folder as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Root {
    path: PathBuf,
    /// `None` where the disk can't tell. Then only the path counts.
    identity: Option<String>,
}

impl Root {
    /// `path` is a real path.
    pub fn new(path: PathBuf) -> Self {
        let identity = project::identity(&path);
        Self { path, identity }
    }

    fn is(&self, other: &Self) -> bool {
        match (&self.identity, &other.identity) {
            (Some(one), Some(other)) => one == other,
            _ => self.path == other.path,
        }
    }
}

/// Whether a program has the session with this id open now.
pub(crate) type IsOpen = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// The history of one folder, for one session.
pub(crate) struct History {
    pub db: Db,
    /// Others in which this session has changes too.
    pub elsewhere: Vec<PathBuf>,
    pub is_open: IsOpen,
}

#[cfg(test)]
impl History {
    pub fn alone(db: Db) -> Self {
        Self { db, elsewhere: Vec::new(), is_open: Box::new(|_| true) }
    }
}

/// The histories of a store, each in a folder of its own.
pub(crate) struct Histories<'a> {
    /// `changes/` in the data folder.
    pub all: &'a Path,
    pub root: &'a Root,
    /// Whether the project with this name was this very folder, by what the list of projects says.
    pub was_here: &'a dyn Fn(&str) -> bool,
}

impl Histories<'_> {
    /// The history for a session in this folder, and the names of others that have changes of it. `usual` is
    /// the one of the project the session began in, and `here` the one of the project this folder is now.
    pub fn of(
        &self,
        session: &str,
        usual: &str,
        here: impl FnOnce() -> Result<String>,
    ) -> Result<(Db, Vec<PathBuf>)> {
        let mut first = Db::open(&self.all.join(usual))?;
        let mut others = histories_elsewhere(&first.db, session)?;
        if self.take(&mut first, usual)? {
            others.retain(|name| name != usual);
            return Ok((first, others.iter().map(|name| self.all.join(name)).collect()));
        }
        let here = here()?;
        for number in 1.. {
            // The folder that was here before may have the first one, or a copy of the project.
            let name = if number == 1 { here.clone() } else { format!("{here}.{number}") };
            if name == usual {
                continue;
            }
            let mut db = Db::open(&self.all.join(&name))?;
            if self.take(&mut db, &name)? {
                first
                    .db
                    .execute("INSERT OR IGNORE INTO elsewhere VALUES (?1, ?2)", params![session, name])?;
                others.retain(|other| *other != name);
                others.push(usual.to_owned());
                return Ok((db, others.iter().map(|name| self.all.join(name)).collect()));
            }
        }
        Err(StoreError::Changes("no place for the undo history".into()))
    }

    /// Whether this history is the one of the folder. A new one is from now on.
    fn take(&self, db: &mut Db, name: &str) -> Result<bool> {
        db.transaction(|db| {
            let is_ours = match owner(db)? {
                Some(owner) => owner.is(self.root),
                None => self.was_ours(db, name)?,
            };
            if is_ours {
                belongs_to(db, self.root)?;
            }
            Ok(is_ours)
        })
    }

    /// One from before this was written down. The last look at the project knows the number of its folder.
    fn was_ours(&self, db: &Connection, name: &str) -> Result<bool> {
        let is_new = "SELECT NOT EXISTS(SELECT 1 FROM changes) AND NOT EXISTS(SELECT 1 FROM known)";
        if db.query_row(is_new, [], |row| row.get(0))? {
            return Ok(true);
        }
        let number: Option<i64> =
            db.query_row("SELECT number FROM known WHERE path = ''", [], |row| row.get(0)).optional()?;
        let now =
            std::fs::symlink_metadata(&self.root.path).ok().map(|meta| super::place::stat_of(&meta).number);
        Ok(match (number.filter(|number| *number != 0), now) {
            (Some(number), Some(now)) => number as u64 == now,
            _ => (self.was_here)(name),
        })
    }
}

fn owner(db: &Connection) -> Result<Option<Root>> {
    let root = |row: &rusqlite::Row<'_>| {
        Ok(Root { path: path_text::from_text(&row.get::<_, String>(0)?), identity: row.get(1)? })
    };
    Ok(db.query_row("SELECT path, identity FROM folder", [], root).optional()?)
}

/// Also while a session runs: a command can have deleted the project and made it again.
pub(crate) fn belongs_to(db: &Connection, root: &Root) -> Result<()> {
    if owner(db)?.as_ref() != Some(root) {
        let path = path_text::to_text(&root.path);
        db.execute("INSERT OR REPLACE INTO folder VALUES (1, ?1, ?2)", params![path, root.identity])?;
    }
    Ok(())
}

fn histories_elsewhere(db: &Connection, session: &str) -> Result<Vec<String>> {
    let mut query = db.prepare("SELECT history FROM elsewhere WHERE session = ?1")?;
    Ok(query.query_map([session], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// The folder of this history, when the session changed anything there since that event.
pub(crate) fn changed_there(dir: &Path, session: &str, to_event: u64) -> Result<Option<PathBuf>> {
    if !dir.exists() {
        return Ok(None);
    }
    let db = Db::open(dir)?;
    let changed = "SELECT EXISTS(SELECT 1 FROM changes WHERE session = ?1 AND event >= ?2 AND done = 1)";
    let is_changed: bool = db.db.query_row(changed, params![session, to_event as i64], |row| row.get(0))?;
    Ok(owner(&db.db)?.filter(|_| is_changed).map(|owner| owner.path))
}
