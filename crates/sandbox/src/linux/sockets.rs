//! Ways out of the sandbox that a read-only disk leaves open.

use std::{
    collections::BTreeSet,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
};

use crate::plan::Lookup;

/// The Unix sockets that programs outside listen on: agents, buses, `tmux`, editors. Whoever
/// sees the file of one can talk to it, read-only or not, and a network namespace changes
/// nothing about that. The list holds those of our own namespace only, so a server that a
/// command in a sandbox started is not on it.
///
/// Not found are sockets that are made later, while the command runs, outside `/run`.
///
/// An empty list is not the same as none that can be read: some containers show only part of
/// `/proc`.
pub fn outside(proc: &Path, lookup: &Lookup) -> Result<BTreeSet<PathBuf>, String> {
    let list = read(&proc.join("net/unix"))?;
    // `Num RefCount Protocol Flags Type St Inode Path`, where the path may have spaces.
    let paths = list.lines().skip(1).filter_map(|line| {
        let mut rest = line;
        for _ in 0..7 {
            rest = rest.trim_start().split_once(' ')?.1;
        }
        Some(rest.trim_start()).filter(|path| !path.is_empty() && !path.starts_with('@'))
    });
    let (whole, relative): (Vec<&str>, Vec<&str>) = paths.partition(|path| path.starts_with('/'));
    let mut all: BTreeSet<PathBuf> = whole.into_iter().map(PathBuf::from).collect();
    if !relative.is_empty() {
        let folders = folders_of_processes(proc);
        all.extend(folders.iter().flat_map(|folder| relative.iter().map(|path| folder.join(path))));
    }
    let there = all
        .iter()
        .filter(|path| path.symlink_metadata().is_ok_and(|about| about.file_type().is_socket()))
        .map(|path| lookup.real(path));
    Ok(there.collect())
}

fn read(list: &Path) -> Result<String, String> {
    let bytes = std::fs::read(list).map_err(|error| {
        format!("{} can't be read ({error}), so what has to be closed isn't known", list.display())
    })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// A socket may be listed by a name relative to where its program was.
fn folders_of_processes(proc: &Path) -> BTreeSet<PathBuf> {
    let processes = std::fs::read_dir(proc).into_iter().flatten().flatten();
    processes.filter_map(|process| std::fs::read_link(process.path().join("cwd")).ok()).collect()
}

/// The same places under other names, when a disk or a part of it is mounted twice.
pub fn other_ways(proc: &Path, places: &[PathBuf], lookup: &Lookup) -> Result<Vec<PathBuf>, String> {
    let list = read(&proc.join("self/mountinfo"))?;
    let mounts = mounts(&list);
    let same = |a: &Path, b: &Path| match (a.metadata(), b.metadata()) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    };
    let there = places.iter().filter(|place| place.exists());
    Ok(there
        .flat_map(|place| other_names(&lookup.real(place), &mounts))
        .filter(|(other, place)| same(other, place))
        .map(|(other, _)| other)
        .collect())
}

struct Mount<'a> {
    disk: &'a str,
    /// The folder of the disk that is shown.
    root: PathBuf,
    /// Where it is shown.
    at: PathBuf,
}

/// `36 35 98:0 /root /at options…`
fn mounts(list: &str) -> Vec<Mount<'_>> {
    let mount = |line| {
        let mut fields = str::split(line, ' ').skip(2);
        let disk = fields.next()?;
        Some(Mount { disk, root: plain(fields.next()?), at: plain(fields.next()?) })
    };
    list.lines().filter_map(mount).collect()
}

/// Each other name, and the known one it stands for.
fn other_names(place: &Path, mounts: &[Mount<'_>]) -> Vec<(PathBuf, PathBuf)> {
    let around = mounts.iter().filter(|mount| place.starts_with(&mount.at));
    let Some(home) = around.max_by_key(|mount| mount.at.components().count()) else { return Vec::new() };
    let Ok(rest) = place.strip_prefix(&home.at) else { return Vec::new() };
    let on_disk = home.root.join(rest);
    let same_disk = mounts.iter().filter(|mount| mount.disk == home.disk);
    same_disk
        .filter_map(|mount| match on_disk.strip_prefix(&mount.root) {
            Ok(rest) => Some((mount.at.components().chain(rest.components()).collect(), place.to_owned())),
            // Only a part of the place is shown there.
            Err(_) => Some((mount.at.clone(), place.join(mount.root.strip_prefix(&on_disk).ok()?))),
        })
        .filter(|(other, known)| other != known)
        .collect()
}

/// Spaces and the like are written as `\040`.
fn plain(field: &str) -> PathBuf {
    let mut bytes = Vec::with_capacity(field.len());
    let mut rest = field.as_bytes();
    while let [first, after @ ..] = rest {
        let code = (*first == b'\\')
            .then(|| after.get(..3))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &after[3..] } else { after };
    }
    PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_that_is_mounted_twice() {
        let mounts = "21 1 8:1 / / rw - ext4\n\
                      22 21 8:2 /@home /home rw - btrfs\n\
                      23 21 8:2 / /mnt/all\\040of\\040it rw - btrfs\n\
                      24 21 8:2 /@home/me/.ssh/keys /srv/keys rw - btrfs\n\
                      25 21 8:3 / /home/me/other rw - ext4\n";
        let mounts = &super::mounts(mounts);
        let names = other_names(Path::new("/home/me/.ssh"), mounts);
        let pair = |a: &str, b: &str| (PathBuf::from(a), PathBuf::from(b));
        assert_eq!(
            names,
            [pair("/mnt/all of it/@home/me/.ssh", "/home/me/.ssh"), pair("/srv/keys", "/home/me/.ssh/keys")]
        );
        assert!(other_names(Path::new("/etc/shadow"), mounts).is_empty());
        assert!(other_names(Path::new("/home/me/other/x"), mounts).is_empty());
    }

    #[test]
    fn a_socket_of_ours_is_found_with_any_name() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let path = folder.join("with space.sock");
        let _open = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let outside = || super::outside(Path::new("/proc"), &Lookup::default()).unwrap();
        assert!(outside().contains(&path));
        std::env::set_current_dir(&folder).unwrap();
        let _open = std::os::unix::net::UnixListener::bind("near.sock").unwrap();
        assert!(outside().contains(&folder.join("near.sock")));
        assert!(!outside().contains(&folder.join("never.sock")));
    }

    /// `/proc` mounted with `subset=pid` has neither list, and shown as empty they would leave
    /// every socket and every second name of a key open.
    #[test]
    fn lists_that_are_missing_are_not_empty() {
        let proc = tempfile::tempdir().unwrap();
        let why = outside(proc.path(), &Lookup::default()).unwrap_err();
        assert!(why.contains("net/unix can't be read"), "{why}");
        let why = other_ways(proc.path(), &["/etc".into()], &Lookup::default()).unwrap_err();
        assert!(why.contains("mountinfo can't be read"), "{why}");
    }
}
