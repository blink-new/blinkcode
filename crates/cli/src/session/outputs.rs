//! How much room the saved outputs of commands may take, over all sessions.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use blinkcode_tools::{RoomFor, disk_has_room};

/// For all sessions together. What is over it goes, the oldest first.
const MOST: u64 = 5 * 1024 * 1024 * 1024;
/// A file that changed so lately may belong to a command that still runs.
const IN_USE: Duration = Duration::from_secs(600);

/// Asked before an output is saved, and again while it grows.
pub fn room(data: &Path) -> RoomFor {
    let sessions = data.join("sessions");
    Arc::new(move |file| {
        tidy(&sessions, file, MOST);
        disk_has_room(file)
    })
}

/// Outputs lie in `<project>/<session>.out/commands`. What can't be read or deleted stays.
fn tidy(sessions: &Path, but_not: &Path, most: u64) {
    let below =
        |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let is_outputs = |path: &PathBuf| path.extension().is_some_and(|ending| ending == "out");
    let mut files: Vec<(SystemTime, u64, PathBuf)> = below(sessions)
        .flat_map(|project| below(&project).filter(is_outputs).collect::<Vec<_>>())
        .flat_map(|outputs| below(&outputs.join("commands")).collect::<Vec<_>>())
        .filter_map(|path| {
            // Commands can write there, so a link is not followed.
            let about = path.symlink_metadata().ok().filter(|about| about.is_file())?;
            Some((about.modified().ok()?, room_of(&about), path))
        })
        .collect();
    let mut all: u64 = files.iter().map(|(_, size, _)| size).sum();
    if all <= most {
        return;
    }
    files.sort();
    for (changed, size, path) in files {
        let is_in_use = changed.elapsed().map_or(true, |age| age < IN_USE);
        if all <= most || is_in_use {
            return;
        }
        if path != but_not && fs::remove_file(&path).is_ok() {
            all -= size;
        }
    }
}

/// What a file takes on the disk. Its length can be anything: `truncate -s 10T x` takes nothing.
#[cfg(unix)]
fn room_of(about: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(about) * 512
}

#[cfg(not(unix))]
fn room_of(about: &fs::Metadata) -> u64 {
    about.len()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    const SIZE: u64 = 256 * 1024;

    #[test]
    fn the_oldest_outputs_go_first_and_only_those_of_commands() {
        let folder = tempfile::tempdir().unwrap();
        let make = |name: &str, hours: u64| {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut file = fs::File::create(&path).unwrap();
            file.write_all(&[b'x'; SIZE as usize]).unwrap();
            // Some disks count the room only once it is written.
            file.sync_all().unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
            path
        };
        let own = make("p/one.out/commands/own.txt", 9);
        let oldest = make("p/one.out/commands/shell_1.txt", 8);
        let older = make("q/two.out/commands/shell_1.txt", 7);
        let newer = make("q/two.out/commands/shell_2.txt", 6);
        let running = make("q/two.out/commands/shell_3.txt", 0);
        let others = [make("p/one.jsonl", 20), make("p/one.out/report.md", 20)];
        let long = make("q/two.out/commands/long.txt", 10);
        let sparse = fs::File::options().write(true).truncate(true).open(&long).unwrap();
        sparse.set_len(10 << 40).unwrap();
        sparse.set_modified(SystemTime::now() - Duration::from_secs(36_000)).unwrap();
        // Five files of one size, and one that is long and takes nothing.
        tidy(folder.path(), &own, 5 * SIZE + SIZE / 2);
        assert!(oldest.exists() && long.exists(), "nothing goes below the limit");
        fs::remove_file(long).unwrap();
        tidy(folder.path(), &own, 3 * SIZE + SIZE / 2);
        assert_eq!([&oldest, &older, &newer].map(|path| path.exists()), [false, false, true]);
        tidy(folder.path(), &own, 0);
        assert!(!newer.exists() && running.exists() && own.exists());
        assert!(others.iter().all(|path| path.exists()));
    }
}
