//! Files that stand in for missing ones would be new files to Git: `git status` would name them, and
//! `git add -A` would put them into the next commit. So a command sees another `.git/info/exclude`, the
//! repository's own list with their names behind it. On the disk nothing of that is ever written.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Read},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
};

use crate::{plan::Filler, repository::entry_of};

/// More than any list that somebody wrote.
const LONGEST: u64 = 1024 * 1024;

/// What has to stand in the list of each repository. `missing` are the places that something stands in for.
pub fn left_out(missing: &[(PathBuf, Filler)]) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut lines: BTreeMap<PathBuf, String> = BTreeMap::new();
    // Git leaves empty folders out by itself.
    for (place, _) in missing.iter().filter(|(_, filler)| matches!(filler, Filler::File(_))) {
        let Some((root, git)) = place.ancestors().skip(1).find_map(|root| Some((root, git_of(root)?))) else {
            continue;
        };
        if let Some(line) = place.strip_prefix(root).ok().and_then(line_for) {
            lines.entry(git.join("info/exclude")).or_default().push_str(&line);
        }
    }
    let with_lines = |(path, lines): (PathBuf, String)| {
        let mut list = read(&path)?;
        if !list.is_empty() && !list.ends_with(b"\n") {
            list.push(b'\n');
        }
        list.extend_from_slice(lines.as_bytes());
        Some((path, list))
    };
    lines.into_iter().filter_map(with_lines).collect()
}

/// The list as it is, or an empty one where there is none. We read it out here, and commands can put a link in its
/// place at any moment, to a file that they can't see. So what was opened has to be the very file of that name.
fn read(path: &Path) -> Option<Vec<u8>> {
    let folder = path.parent()?.symlink_metadata();
    if folder.is_ok_and(|about| !about.is_dir()) {
        return None;
    }
    // Something that waits for a writer would hold us up.
    let file = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path);
    let file = match file {
        Err(error) if error.kind() == ErrorKind::NotFound => return Some(Vec::new()),
        file => file.ok()?,
    };
    let real = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()?;
    let is_plain = file.metadata().is_ok_and(|about| about.is_file() && about.len() <= LONGEST);
    if real != path || !is_plain {
        return None;
    }
    let mut list = Vec::new();
    file.take(LONGEST).read_to_end(&mut list).ok()?;
    Some(list)
}

/// Of a worktree that is the folder of its repository, which has the only list.
fn git_of(root: &Path) -> Option<PathBuf> {
    let own = root.join(".git").canonicalize().ok()?;
    if own.join("HEAD").is_file() { Some(own) } else { entry_of(root).map(|(repository, _)| repository) }
}

/// None for what lies in `.git` itself, which Git never lists.
fn line_for(inside: &Path) -> Option<String> {
    let name = inside.to_str().filter(|name| !name.contains('\n') && !inside.starts_with(".git"))?;
    let mut line = String::from("/");
    for letter in name.chars() {
        if matches!(letter, '*' | '?' | '[' | '\\') {
            line.push('\\');
        }
        line.push(letter);
    }
    line.push('\n');
    Some(line)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn only_files_outside_of_git_are_added_to_the_list_of_their_repository() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let home = folder.join("home");
        for (file, text) in [(".git/HEAD", "ref: refs/heads/main\n"), (".git/info/exclude", "mine")] {
            std::fs::create_dir_all(home.join(file).parent().unwrap()).unwrap();
            std::fs::write(home.join(file), text).unwrap();
        }
        let places = [
            ("home/.gitconfig", Filler::File("")),
            ("home/a[b]*/x", Filler::File("")),
            ("home/.claude", Filler::Folder),
            ("home/.git/commondir", Filler::File(".\n")),
            ("elsewhere/.bashrc", Filler::File("")),
        ];
        let lists = left_out(&places.map(|(name, filler)| (folder.join(name), filler)));
        let wanted = b"mine\n/.gitconfig\n/a\\[b]\\*/x\n".to_vec();
        assert_eq!(lists, BTreeMap::from([(home.join(".git/info/exclude"), wanted)]));
    }

    /// A command can write in there, and it must not get to see through us what is hidden from it.
    #[test]
    fn nothing_is_read_through_a_link() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let (git, secrets) = (folder.join("home/.git"), folder.join("secrets"));
        std::fs::create_dir_all(git.join("info")).unwrap();
        std::fs::create_dir(&secrets).unwrap();
        std::fs::write(git.join("HEAD"), "").unwrap();
        std::fs::write(secrets.join("exclude"), "SECRET").unwrap();
        let list = git.join("info/exclude");
        let look = || left_out(&[(folder.join("home/.gitconfig"), Filler::File(""))]);
        assert_eq!(look()[&list], b"/.gitconfig\n", "there is none yet");

        std::os::unix::fs::symlink(secrets.join("exclude"), &list).unwrap();
        assert!(look().is_empty(), "the file");
        std::fs::remove_dir_all(git.join("info")).unwrap();
        std::os::unix::fs::symlink(&secrets, git.join("info")).unwrap();
        assert!(look().is_empty(), "the folder");
        std::fs::remove_file(git.join("info")).unwrap();
        std::fs::create_dir(git.join("info")).unwrap();
        let name = std::ffi::CString::new(list.to_str().unwrap()).unwrap();
        // SAFETY: the name ends with a zero byte.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(look().is_empty(), "nobody waits for a writer");
    }
}
