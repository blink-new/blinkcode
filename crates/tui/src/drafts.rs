//! Prompts that were put aside, until somebody takes them back.
//!
//! Each is a file of its own, so that two windows never lose one another's.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::composer::Kept;

/// More have piled up only when nobody wants them any more.
const MOST: usize = 50;

#[derive(Serialize, Deserialize)]
struct File {
    folder: String,
    draft: Kept,
}

/// They lie beside the earlier prompts.
fn place(history: &Path) -> PathBuf {
    history.with_file_name("drafts")
}

pub fn keep(history: &Path, folder: &str, name: &str, draft: Kept) -> io::Result<()> {
    let place = place(history);
    fs::create_dir_all(&place)?;
    let half = place.join(format!("{name}.tmp"));
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let bytes = serde_json::to_vec(&File { folder: folder.to_owned(), draft })?;
    options.open(&half)?.write_all(&bytes)?;
    // In one step, so that nobody reads half of it.
    fs::rename(&half, place.join(format!("{name}.json")))
}

pub fn drop_one(history: &Path, name: &str) -> io::Result<()> {
    fs::remove_file(place(history).join(format!("{name}.json")))
}

/// Each with its name, the oldest first: names begin with the time.
fn all(history: &Path) -> Vec<(String, File)> {
    let files = fs::read_dir(place(history)).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut found: Vec<_> = files
        .filter(|path| path.extension().is_some_and(|ending| ending == "json"))
        .filter_map(|path| {
            let name = path.file_stem()?.to_str()?.to_owned();
            Some((name, serde_json::from_slice(&fs::read(&path).ok()?).ok()?))
        })
        .collect();
    found.sort_by(|(one, _), (other, _)| one.cmp(other));
    found
}

pub fn read(history: &Path, folder: &str) -> Vec<(String, Kept)> {
    let ours = all(history).into_iter().filter(|(_, file)| file.folder == folder);
    let mut ours: Vec<_> = ours.map(|(name, file)| (name, file.draft)).collect();
    ours.drain(..ours.len().saturating_sub(MOST));
    ours
}

pub fn count(history: &Path, mut wanted: impl FnMut(&str) -> bool) -> usize {
    all(history).iter().filter(|(_, file)| wanted(&file.folder)).count()
}

pub fn forget(history: &Path, mut wanted: impl FnMut(&str) -> bool) -> io::Result<()> {
    let mut ours = all(history).into_iter().filter(|(_, file)| wanted(&file.folder));
    ours.try_for_each(|(name, _)| drop_one(history, &name))
}
