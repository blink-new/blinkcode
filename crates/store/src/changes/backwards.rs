//! Goes back through what a session changed, and knows at each step what all of it since then comes to. Each
//! change is compared once, however many steps there are, and nothing in the project is looked at.

use std::{collections::HashMap, path::Path};

use blinkcode_protocol::report::FileCount;

use super::{
    FileState, Ignored,
    core::{Core, Own, same_state},
    db::{Contents, Row},
    git,
    place::Kept,
};
use crate::Result;

/// Counting the lines of a larger file is not worth a pause.
const LARGEST: u64 = 4 << 20;

/// Whether a file doesn't count, by its path and whether Git ignores it.
pub type Skips<'a> = dyn Fn(&Path, bool) -> bool + 'a;

pub struct Backwards<'a> {
    core: &'a Core,
    contents: Contents,
    own: Own,
    ignored: Ignored,
    skips: &'a Skips<'a>,
    /// Those still to come, the next one last.
    rows: Vec<Row>,
    files: HashMap<String, File>,
    sum: FileCount,
}

/// One file as it was before the first change of those seen and after the last.
struct File {
    before: (i64, Kept),
    after: (i64, Kept),
    is_skipped: bool,
    count: FileCount,
}

impl<'a> Backwards<'a> {
    /// `rows` are the changes since the oldest event that will be asked for.
    pub(super) fn new(core: &'a Core, mut rows: Vec<Row>, skips: &'a Skips<'a>) -> Result<Self> {
        // What went on in the background was found after later calls, and belongs to its own.
        rows.sort_by_key(|row| (row.event, row.change));
        let (contents, own) = (core.contents()?, core.own());
        let ignored = Ignored::new(core.path(""));
        Ok(Self {
            core,
            contents,
            own,
            ignored,
            skips,
            rows,
            files: HashMap::new(),
            sum: FileCount::default(),
        })
    }

    /// What changed since just before an event. Each one asked for is older than the one before.
    pub fn since(&mut self, event: u64) -> Result<FileCount> {
        while let Some(row) = self.rows.pop_if(|row| row.event >= event) {
            if row.ours && !row.rather_theirs && !self.core.is_own_work(&row, &self.own) {
                self.add(row)?;
            }
        }
        Ok(self.sum)
    }

    fn add(&mut self, row: Row) -> Result<()> {
        let (before, after) = ((row.change, row.before), (row.change, row.after));
        let file = match self.files.remove(&row.path) {
            Some(mut file) => {
                if before.0 < file.before.0 {
                    file.before = before;
                }
                if after.0 > file.after.0 {
                    file.after = after;
                }
                add(&mut self.sum, &file.count, u64::wrapping_sub);
                file
            }
            None => {
                let path = self.core.path(&row.path);
                let is_skipped = (self.skips)(&path, self.ignored.has(&path));
                File { before, after, is_skipped, count: FileCount::default() }
            }
        };
        let count =
            if file.is_skipped { FileCount::default() } else { self.count(&file.before.1, &file.after.1)? };
        add(&mut self.sum, &count, u64::wrapping_add);
        self.files.insert(row.path, File { count, ..file });
        Ok(())
    }

    /// A folder comes and goes with its files.
    fn count(&self, before: &Kept, after: &Kept) -> Result<FileCount> {
        let mut count = FileCount::default();
        let is_folder = |kept: &Kept| matches!(kept.state, FileState::Folder { .. });
        if is_folder(before) || is_folder(after) || same_state(before, after, &self.contents)? {
            return Ok(count);
        }
        match (&before.state, &after.state) {
            (FileState::Absent, _) => count.created = 1,
            (_, FileState::Absent) => count.deleted = 1,
            _ => count.changed = 1,
        }
        let text = |state: &FileState| match state {
            FileState::Absent => Some(Vec::new()),
            FileState::File { content, bytes, .. } if *bytes < LARGEST => self.contents.bytes(content).ok(),
            _ => None,
        };
        let lines = text(&before.state).zip(text(&after.state)).and_then(|(old, new)| git::lines(&old, &new));
        (count.lines_added, count.lines_removed) = lines.unwrap_or_default();
        Ok(count)
    }
}

fn add(sum: &mut FileCount, more: &FileCount, how: fn(u64, u64) -> u64) {
    for (all, one) in [
        (&mut sum.changed, more.changed),
        (&mut sum.created, more.created),
        (&mut sum.deleted, more.deleted),
        (&mut sum.lines_added, more.lines_added),
        (&mut sum.lines_removed, more.lines_removed),
    ] {
        *all = how(*all, one);
    }
}
