//! How much room the saved outputs of commands may take, over all sessions.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use blinkcode_tools::{RoomFor, disk_has_room};

/// For all sessions together. What is over it goes from the session that takes the most.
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
///
/// The session that takes the most gives up its oldest ones first. Commands can write there and
/// make files of any size and age, so a session may never cost another one its outputs.
fn tidy(sessions: &Path, but_not: &Path, most: u64) {
    let below =
        |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let is_outputs = |path: &PathBuf| path.extension().is_some_and(|ending| ending == "out");
    let files_of = |outputs: PathBuf| -> Vec<(SystemTime, u64, PathBuf)> {
        let files = below(&outputs.join("commands")).filter_map(|path| {
            // A link is not followed.
            let about = path.symlink_metadata().ok().filter(|about| about.is_file())?;
            Some((about.modified().ok()?, room_of(&about), path))
        });
        files.collect()
    };
    let room = |files: &[(SystemTime, u64, PathBuf)]| {
        files.iter().fold(0u64, |sum, (_, size, _)| sum.saturating_add(*size))
    };
    let mut all: Vec<_> = below(sessions)
        .flat_map(|project| below(&project).filter(is_outputs).collect::<Vec<_>>())
        .map(files_of)
        .collect();
    all.iter_mut().for_each(|files| files.sort());
    while all.iter().fold(0u64, |sum, files| sum.saturating_add(room(files))) > most {
        let Some(largest) = all.iter_mut().max_by_key(|files| room(files)) else { return };
        let is_old = |changed: &SystemTime| changed.elapsed().is_ok_and(|age| age >= IN_USE);
        let oldest = largest.iter().position(|(changed, _, path)| is_old(changed) && path != but_not);
        // The rest of it may still be in use. The free room on the disk is watched as well.
        let Some(oldest) = oldest else { return };
        let (_, _, path) = largest.remove(oldest);
        let _ = fs::remove_file(path);
    }
}

/// What a file takes on the disk, as the system says it. Its length says less: a file can be long
/// and empty.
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
    fn the_largest_session_gives_up_its_oldest_outputs() {
        let folder = tempfile::tempdir().unwrap();
        let make = |name: &str, count: usize, hours: u64| {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut file = fs::File::create(&path).unwrap();
            file.write_all(&vec![b'x'; count * SIZE as usize]).unwrap();
            // Some disks count the room only once it is written.
            file.sync_all().unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
            path
        };
        let small = make("p/one.out/commands/shell_1.txt", 1, 99);
        let own = make("q/two.out/commands/own.txt", 1, 9);
        let oldest = make("q/two.out/commands/shell_1.txt", 1, 8);
        let older = make("q/two.out/commands/shell_2.txt", 1, 7);
        let running = make("q/two.out/commands/shell_3.txt", 1, 0);
        let others = [make("p/one.jsonl", 9, 20), make("p/one.out/report.md", 9, 20)];
        let there = || [&small, &own, &oldest, &older, &running].map(|path| path.exists());
        let tidy_to = |count: u64| tidy(folder.path(), &own, count * SIZE + SIZE / 2);
        tidy_to(5);
        assert_eq!(there(), [true; 5], "nothing goes below the limit");
        tidy_to(4);
        assert_eq!(there(), [true, true, false, true, true]);

        // As long as a command can make it, new, and with some content, which some disks count
        // as if all of it were there.
        let flood = make("q/two.out/commands/flood", 1, 0);
        if cfg!(unix) {
            // Windows takes the room for it at once.
            fs::File::options().write(true).open(&flood).unwrap().set_len(10 << 40).unwrap();
        }
        make("q/two.out/commands/shell_4.txt", 9, 0);
        tidy_to(4);
        assert_eq!(there(), [true, true, false, false, true], "only its own session pays for it");
        assert!(others.iter().all(|path| path.exists()));
    }
}
