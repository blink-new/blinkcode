//! Earlier prompts, kept in one file for all projects.
//!
//! Each prompt is one line of JSON, added with a single write, so two programs can use the
//! file at once and a damaged line costs only itself.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    ops::Range,
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{composer::Kept, drafts, words::Words};

/// Read at most the end of the file: the newest prompts, and a start that is never slow.
const MAX_READ: u64 = 4 * 1024 * 1024;
/// Longer prompts are files somebody pasted; they stay in the session.
const MAX_ENTRY: usize = 64 * 1024;
const MAX_ENTRIES: usize = 5_000;

#[derive(Serialize, Deserialize)]
struct Entry {
    text: String,
    /// Where it came from elsewhere, in bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pasted: Vec<Range<usize>>,
    folder: String,
    /// The person ran it after `!`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_own: bool,
}

/// What was written in a folder, oldest first, each only once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Earlier {
    pub prompts: Vec<Words>,
    /// Commands that were run after `!`.
    pub own: Vec<Words>,
    /// Prompts that were put aside, with the names of their files.
    pub aside: Vec<(String, Kept)>,
}

pub fn read(path: &Path, folder: &str) -> Earlier {
    let mut earlier = Earlier { aside: drafts::read(path, folder), ..Earlier::default() };
    let mut seen = std::collections::HashSet::new();
    for line in read_end(path).unwrap_or_default().split(|byte| *byte == b'\n').rev() {
        // A line that was cut off by a crash, or isn't ours, is skipped.
        let Ok(entry) = serde_json::from_slice::<Entry>(line) else { continue };
        if entry.folder == folder && seen.insert((entry.is_own, entry.text.clone())) {
            let words = Words::with(entry.text, entry.pasted);
            if entry.is_own { &mut earlier.own } else { &mut earlier.prompts }.push(words);
        }
        if seen.len() == MAX_ENTRIES {
            break;
        }
    }
    earlier.prompts.reverse();
    earlier.own.reverse();
    earlier
}

fn read_end(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(MAX_READ)))?;
    let mut bytes = Vec::new();
    file.take(MAX_READ).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Add a prompt or a command. One that begins with a space is meant to be forgotten.
pub fn add(path: &Path, folder: &str, words: &Words, is_own: bool) -> io::Result<()> {
    let text = words.text();
    if text.trim().is_empty() || text.starts_with(' ') || text.len() > MAX_ENTRY {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true).read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    let mut line = Vec::new();
    // A crash may have left half a line at the end.
    if file.seek(SeekFrom::End(-1)).is_ok() {
        let mut last = [0];
        file.read_exact(&mut last)?;
        if last != *b"\n" {
            line.push(b'\n');
        }
    }
    let (text, pasted) = (text.to_owned(), words.ranges().to_vec());
    serde_json::to_writer(&mut line, &Entry { text, pasted, folder: folder.to_owned(), is_own })?;
    line.push(b'\n');
    file.write_all(&line)
}

fn is_of(line: &[u8], mut wanted: impl FnMut(&str) -> bool) -> bool {
    serde_json::from_slice::<Entry>(line).is_ok_and(|entry| wanted(&entry.folder))
}

/// How many prompts of the wanted folders are kept. `wanted` gets the folder as it was shown on the
/// screen, such as `~/code/orders`.
pub fn count(path: &Path, mut wanted: impl FnMut(&str) -> bool) -> usize {
    count_sent(path, &mut wanted) + drafts::count(path, wanted)
}

fn count_sent(path: &Path, mut wanted: impl FnMut(&str) -> bool) -> usize {
    let bytes = fs::read(path).unwrap_or_default();
    bytes.split(|byte| *byte == b'\n').filter(|line| is_of(line, &mut wanted)).count()
}

/// Take the prompts of the wanted folders out. Those of others stay as they are.
pub fn forget(path: &Path, mut wanted: impl FnMut(&str) -> bool) -> io::Result<()> {
    drafts::forget(path, &mut wanted)?;
    if count_sent(path, &mut wanted) == 0 {
        return Ok(());
    }
    let bytes = fs::read(path)?;
    let mut others = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|byte| *byte == b'\n').filter(|line| !is_of(line, &mut wanted)) {
        others.extend_from_slice(line);
    }
    // In one step, so that a crash leaves the old file or the new one.
    let half = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&half)?.write_all(&others)?;
    fs::rename(&half, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(all: &[Words]) -> Vec<&str> {
        all.iter().map(Words::text).collect()
    }

    /// What was pasted is known in the next session too. A file from before has no word about it.
    #[test]
    fn what_was_pasted_stays_known() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.jsonl");
        let mut words = Words::from("Read ü this: ");
        words.push(&Words::pasted("one\ntwo"));
        words.push(&" please".into());
        add(&path, "/work", &words, false).unwrap();
        assert_eq!(read(&path, "/work").prompts, [words]);
        fs::write(&path, "{\"text\":\"old\",\"folder\":\"/work\"}\n").unwrap();
        assert_eq!(read(&path, "/work").prompts, [Words::from("old")]);
    }

    /// TUI-242, TUI-244
    #[test]
    fn two_programs_lose_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/history.jsonl");
        std::thread::scope(|scope| {
            for window in ["a", "b"] {
                let path = &path;
                scope.spawn(move || {
                    for number in 0..50 {
                        add(path, "/work", &format!("{window}{number}\nsecond line").into(), false).unwrap();
                    }
                });
            }
        });
        add(&path, "/work", &" a secret".into(), false).unwrap();
        add(&path, "/elsewhere", &"other".into(), false).unwrap();
        add(&path, "/work", &"a7\nsecond line".into(), false).unwrap();
        add(&path, "/work", &"a7\nsecond line".into(), true).unwrap();
        let Earlier { prompts: read, own, .. } = read(&path, "/work");
        assert_eq!(
            texts(&own),
            ["a7\nsecond line"],
            "a command and a prompt with the same words are two things"
        );
        assert_eq!(read.len(), 100);
        assert_eq!(read.last().unwrap().text(), "a7\nsecond line", "used again, so it is the newest");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    /// TUI-243
    #[test]
    fn a_damaged_file_costs_only_the_damaged_lines() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.jsonl");
        add(&path, "/work", &"first".into(), false).unwrap();
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&[0; 500]).unwrap();
        file.write_all(b"\n{\"text\":\"cut o").unwrap();
        add(&path, "/work", &"second".into(), false).unwrap();
        assert_eq!(texts(&read(&path, "/work").prompts), ["first", "second"]);
        file.write_all(&vec![b'x'; 9 * 1024 * 1024]).unwrap();
        add(&path, "/work", &"third".into(), false).unwrap();
        let begun = std::time::Instant::now();
        assert_eq!(texts(&read(&path, "/work").prompts), ["third"]);
        assert!(begun.elapsed().as_secs() < 30, "{:?}", begun.elapsed());
        assert_eq!(read(Path::new("/nowhere"), "/work"), Earlier::default());
    }
}
