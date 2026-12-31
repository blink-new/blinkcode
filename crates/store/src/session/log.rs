//! Finding the lines of a session file, with or without the help of its offset file.

use std::{
    fs::File,
    io,
    ops::Range,
    path::Path,
    thread::{available_parallelism, scope},
};

use super::{BrokenLine, EventKind, Recovery, line, line::Entry};
use crate::{StoreError, fsio};

const CHUNK: usize = 1 << 20;
/// Long texts leave their line, so a longer line is damage and is not kept in memory.
const LONGEST_LINE: usize = 64 << 20;
/// Below this one thread is faster than several.
const WORTH_THREADS: u64 = 8 << 20;

#[derive(Debug, Default)]
pub(crate) struct Scan {
    pub entries: Vec<Entry>,
    pub broken: Vec<BrokenLine>,
    /// Where the next line starts. Half a line may already be there.
    pub end: u64,
    /// The last line has no line break.
    pub open_end: bool,
}

/// Read the first line. `None` when it is not a header: the events may still be good.
pub(crate) fn read_header(file: &File, path: &Path) -> crate::Result<Option<(line::Header, u64)>> {
    let len = file.metadata().map_err(StoreError::io(path))?.len();
    let mut start = vec![0; len.min(64 * 1024) as usize];
    fsio::read_at(file, &mut start, 0).map_err(StoreError::io(path))?;
    let Some(end) = memchr::memchr(b'\n', &start) else { return Ok(None) };
    let text = start[..end].strip_prefix(b"\xef\xbb\xbf").unwrap_or(&start[..end]);

    // The version first: a newer header may look different in every other way.
    #[derive(serde::Deserialize)]
    struct Version {
        blinkcode_session: u32,
        #[serde(default)]
        read_by: u32,
    }
    let Ok(version) = serde_json::from_slice::<Version>(text) else { return Ok(None) };
    if version.read_by > line::FORMAT {
        let found = version.blinkcode_session;
        return Err(StoreError::NewerFormat { found, known: line::FORMAT, readable: false });
    }
    Ok(serde_json::from_slice(text).ok().map(|header| (header, end as u64 + 1)))
}

/// Find every line from `from` to the end of the file.
pub(crate) fn scan(file: &File, from: u64) -> io::Result<Scan> {
    let end = file.metadata()?.len();
    if end.saturating_sub(from) < WORTH_THREADS {
        return scan_part(file, from..end, true);
    }
    let threads = available_parallelism().map_or(1, |n| n.get()).min(8) as u64;
    let part = (end - from).div_ceil(threads);
    let parts = scope(|s| {
        let running: Vec<_> = (0..threads)
            .map(|i| (from + i * part).min(end)..(from + (i + 1) * part).min(end))
            .map(|range| s.spawn(move || scan_part(file, range.clone(), range.start == from)))
            .collect();
        running
            .into_iter()
            .map(|t| t.join().map_err(|_| io::Error::other("a reader failed"))?)
            .collect::<io::Result<Vec<_>>>()
    })?;
    let mut all = Scan { end: from, ..Scan::default() };
    for part in parts {
        all.entries.extend(part.entries);
        all.broken.extend(part.broken);
        all.end = all.end.max(part.end);
        all.open_end |= part.open_end;
    }
    Ok(all)
}

/// Every line that starts inside `range`. The last may reach past it.
fn scan_part(file: &File, range: Range<u64>, starts_a_line: bool) -> io::Result<Scan> {
    let file_end = file.metadata()?.len();
    let mut found = Scan { end: range.start, ..Scan::default() };
    if range.is_empty() {
        return Ok(found);
    }
    // From one byte earlier, a line that starts right at the beginning is not missed.
    let mut at = if starts_a_line { range.start } else { range.start - 1 };
    let mut skipping = !starts_a_line;
    let mut line_start = range.start;
    let mut held: Vec<u8> = Vec::new();
    let mut too_long = false;
    let mut chunk = vec![0; CHUNK];
    while at < file_end {
        let n = (file_end - at).min(CHUNK as u64) as usize;
        fsio::read_at(file, &mut chunk[..n], at)?;
        let mut done = 0;
        for i in memchr::memchr_iter(b'\n', &chunk[..n]) {
            if !skipping {
                if too_long {
                    found.damaged(
                        line_start,
                        at + i as u64 - line_start,
                        "the line is too long".into(),
                        false,
                    );
                } else if held.is_empty() {
                    found.line(line_start, &chunk[done..i]);
                } else {
                    held.extend_from_slice(&chunk[done..i]);
                    found.line(line_start, &held);
                }
            }
            (skipping, too_long) = (false, false);
            held.clear();
            done = i + 1;
            line_start = at + done as u64;
            found.end = line_start;
            if line_start >= range.end {
                return Ok(found);
            }
        }
        if !skipping && !too_long {
            held.extend_from_slice(&chunk[done..n]);
            if held.len() > LONGEST_LINE {
                too_long = true;
                held = Vec::new();
            }
        }
        at += n as u64;
    }
    if !skipping && line_start < file_end {
        found.open_end = true;
        let bytes = file_end - line_start;
        if too_long {
            found.damaged(line_start, bytes, "the line is too long".into(), true);
        } else if let Ok(entry) = line::read_head(&held, line_start) {
            // Only the line break is missing.
            found.entries.push(entry);
            found.end = file_end;
        } else {
            found.damaged(line_start, bytes, "the program stopped while writing it".into(), true);
        }
    }
    Ok(found)
}

impl Scan {
    fn line(&mut self, offset: u64, line: &[u8]) {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return;
        }
        match line::read_head(line, offset) {
            Ok(entry) => self.entries.push(entry),
            Err(reason) => self.damaged(offset, line.len() as u64, reason, false),
        }
    }

    fn damaged(&mut self, offset: u64, bytes: u64, reason: String, half_written: bool) {
        self.broken.push(BrokenLine { offset, bytes, reason, half_written });
    }
}

/// Tell harmless damage from lost events, by their numbers.
pub(crate) fn recovery(entries: &[Entry], mut broken: Vec<BrokenLine>) -> Recovery {
    let mut missing = Vec::new();
    let mut highest = 0;
    for entry in entries {
        if entry.seq > highest + 1 {
            missing.push(highest + 1..entry.seq);
        }
        highest = highest.max(entry.seq);
    }
    for line in &mut broken {
        let next = entries.partition_point(|e| e.offset < line.offset);
        let before = next.checked_sub(1).map_or(0, |i| entries[i].seq);
        // The event that follows took the same number: this one was never acknowledged.
        line.half_written |= entries.get(next).is_some_and(|e| e.seq == before + 1);
    }
    Recovery { broken, missing }
}

/// The last byte goes up when the kind of an event changes, because the kinds are in this file.
const INDEX_MAGIC: &[u8; 8] = b"BCIDX\0\0\x03";
const INDEX_HEAD: usize = 24;
const INDEX_ENTRY: usize = 24;

/// The start of an offset file. It is tied to its session by the header line.
pub(crate) fn index_head(header_line: &[u8]) -> Vec<u8> {
    let mut head = INDEX_MAGIC.to_vec();
    head.extend_from_slice(&blake3::hash(header_line).as_bytes()[..INDEX_HEAD - 8]);
    head
}

pub(crate) fn index_entry(entry: &Entry) -> [u8; INDEX_ENTRY] {
    let mut out = [0; INDEX_ENTRY];
    out[..8].copy_from_slice(&entry.offset.to_le_bytes());
    out[8..16].copy_from_slice(&entry.seq.to_le_bytes());
    out[16..20].copy_from_slice(&entry.len.to_le_bytes());
    out[20] = entry.kind as u8;
    out[21] = entry.of_agent.into();
    out
}

fn read_index_entry(bytes: &[u8]) -> Option<Entry> {
    Some(Entry {
        offset: u64::from_le_bytes(bytes[..8].try_into().ok()?),
        seq: u64::from_le_bytes(bytes[8..16].try_into().ok()?),
        len: u32::from_le_bytes(bytes[16..20].try_into().ok()?),
        kind: EventKind::from_byte(bytes[20])?,
        of_agent: bytes[21] != 0,
    })
}

/// Use the offset file for what it covers, and scan the rest. `None` when it can't be
/// trusted: it only saves time, the session file is the truth.
pub(crate) fn scan_with_index(file: &File, index: &Path, header: &[u8], from: u64) -> Option<Scan> {
    let bytes = {
        let index = fsio::open_ours(index, fsio::private_file().read(true)).ok()?;
        let mut bytes = vec![0; usize::try_from(index.metadata().ok()?.len()).ok()?];
        fsio::read_at(&index, &mut bytes, 0).ok()?;
        bytes
    };
    let entries = bytes.strip_prefix(index_head(header).as_slice())?;
    let entries: Vec<Entry> =
        entries.as_chunks::<INDEX_ENTRY>().0.iter().map(|e| read_index_entry(e)).collect::<Option<_>>()?;
    let len = file.metadata().ok()?.len();

    let mut end = from;
    let mut broken = Vec::new();
    for entry in &entries {
        if entry.offset < end {
            return None;
        }
        // More than a line break between two lines: something there could not be read.
        if entry.offset > end + 1 {
            let bytes = entry.offset - end - 1;
            broken.push(BrokenLine { offset: end, bytes, reason: "damaged".into(), half_written: false });
        }
        end = entry.offset + u64::from(entry.len) + 1;
    }
    if end > len {
        return None;
    }
    // A sample, the last one always among them.
    let step = (entries.len() / 16).max(1);
    if !entries.iter().rev().step_by(step).all(|entry| is_there(file, entry)) {
        return None;
    }
    let rest = scan(file, end).ok()?;
    broken.extend(rest.broken);
    Some(Scan { entries: [entries, rest.entries].concat(), broken, end: rest.end, open_end: rest.open_end })
}

fn is_there(file: &File, entry: &Entry) -> bool {
    let mut line = vec![0; entry.len as usize + 1];
    let found = fsio::read_at(file, &mut line, entry.offset).is_ok();
    found && line.pop() == Some(b'\n') && line::read_head(&line, entry.offset).as_ref() == Ok(entry)
}
