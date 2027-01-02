//! Whose work is it? While a command runs, the person may save a file in their editor. No system
//! tells an ordinary program who wrote a file, so this looks at what speaks for the command. What
//! has nothing to speak for it is left out of an undo until the person has seen it.
//!
//! A mistake to one side asks the person once more than needed. To the other it takes their
//! work away without a word, so in doubt it asks.

use std::{
    ffi::OsStr,
    fs,
    io::Read,
    path::Path,
    time::{Duration, SystemTime},
};

use super::walk;

/// Whoever starts a command needs this long to change to another window and save there.
const HANDS_ARE_SLOW: Duration = Duration::from_secs(1);
/// Programs write the files of one piece of work this close together.
const TOGETHER: Duration = Duration::from_millis(300);
/// Nobody types a file larger than this.
const TYPED: u64 = 2 << 20;

/// What is known about the command.
#[derive(Debug, Clone)]
pub(super) struct Command {
    pub text: String,
    pub began: SystemTime,
}

/// A file that exists and whose content is new.
#[derive(Debug, Clone, Copy)]
pub(super) struct Written<'a> {
    pub path: &'a Path,
    /// It wasn't there before.
    pub is_new: bool,
    /// When it was changed last, as the system has written it down.
    pub changed: Option<SystemTime>,
}

/// Which of the files a command left behind may have been written by the person.
pub(super) fn may_be_theirs(command: &Command, root: &Path, all: &[Written]) -> Vec<bool> {
    let written = |file: &Written| {
        let meta = fs::symlink_metadata(file.path).ok()?;
        let modified = meta.modified().ok()?;
        // A copy or an archive gives a file an old time. When it really came is written down beside that.
        let time = if modified < command.began { file.changed.max(Some(modified))? } else { modified };
        Some((time, meta.len()))
    };
    let times: Vec<Option<(SystemTime, u64)>> = all.iter().map(written).collect();
    let alone = |at: usize, time: SystemTime| {
        let apart = |other: SystemTime| {
            other.duration_since(time).or_else(|_| time.duration_since(other)).unwrap_or_default()
        };
        !times
            .iter()
            .enumerate()
            .any(|(i, other)| i != at && other.is_some_and(|(other, _)| apart(other) <= TOGETHER))
    };
    let judge = |(at, file): (usize, &Written)| {
        let Some((time, bytes)) = times[at] else { return false };
        let since_start = time.duration_since(command.began).unwrap_or_default();
        since_start >= HANDS_ARE_SLOW
            && bytes <= TYPED
            && !is_named(&command.text, root, file.path)
            && !is_kept_by_programs(file.path)
            && alone(at, time)
            && !(file.is_new && walk::is_ignored(root, file.path))
            && is_text(file.path)
    };
    all.iter().enumerate().map(judge).collect()
}

/// The command names the file, or a folder it is in.
fn is_named(command: &str, root: &Path, path: &Path) -> bool {
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || "'\"`;|&<>()=,:".contains(c))
        .flat_map(|word| word.split(['/', '\\']))
        .filter(|word| !word.is_empty() && *word != "." && *word != "..")
        .collect();
    let inside = path.strip_prefix(root).unwrap_or(path);
    let parts = inside.iter().chain(path.file_stem());
    parts.filter_map(OsStr::to_str).any(|part| words.contains(&part))
}

/// Lists that a program keeps for itself.
fn is_kept_by_programs(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    let names = ["package-lock.json", "npm-shrinkwrap.json", "pnpm-lock.yaml", "go.sum"];
    matches!(&*ending, "lock" | "lockb" | "log" | "snap" | "map" | "pid" | "tmp") || names.contains(&&*name)
}

fn is_text(path: &Path) -> bool {
    let mut start = Vec::new();
    let read = super::place::open_file(path).map(|(file, _)| file.take(8192).read_to_end(&mut start));
    matches!(read, Ok(Ok(_))) && !start.contains(&0)
}
