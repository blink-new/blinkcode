//! Files that stand in for missing ones would be new files to Git: `git status` would name them, and
//! `git add -A` would put them into the next commit. So a command sees another `.git/info/exclude`, the
//! repository's own list with their names behind it. On the disk nothing of that is ever written.
//!
//! That list doesn't count for a file that Git knows already and that the person has deleted. There a folder
//! stands in, which Git takes for nothing.
//!
//! All of this is read out here, where nothing is hidden, and commands can have made every `.git` on the way. So
//! it is only done for a repository that the command may write to. It can't commit to any other.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Read},
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

use crate::{
    plan::{AtHome, Filler},
    repository::entry_where,
};

/// More than any list that somebody wrote.
const LONGEST_LIST: u64 = 1024 * 1024;
/// About 300,000 files.
const LONGEST_INDEX: u64 = 32 * 1024 * 1024;

/// Whether the command may write there, and sees it. The path is a real one.
type IsOpen<'a> = &'a dyn Fn(&Path) -> bool;

/// The repository that Git finds from a place.
struct Repository<'a> {
    root: &'a Path,
    /// What all worktrees share, the list too.
    all: PathBuf,
    /// What this worktree has for itself, such as the index.
    own: PathBuf,
}

/// None when it isn't open to the command.
fn around<'a>(place: &'a Path, is_open: IsOpen<'_>) -> Option<Repository<'a>> {
    for root in place.ancestors().skip(1) {
        let Ok(git) = root.join(".git").canonicalize() else { continue };
        if !is_open(&git) {
            return None;
        }
        if git.join("HEAD").is_file() {
            return Some(Repository { root, all: git.clone(), own: git });
        }
        if let Some((all, own)) = entry_where(root, is_open) {
            return is_open(&all).then_some(Repository { root, all, own });
        }
    }
    None
}

/// The places that something stands in for, each with what that is to be. Of the files at home those that Git
/// knows become folders. Not `.gitconfig`: with a folder there Git does nothing any more.
pub fn settled(
    missing: &[(PathBuf, Filler)],
    at_home: &[AtHome],
    is_open: IsOpen<'_>,
) -> Vec<(PathBuf, Filler)> {
    let mut indexes = BTreeMap::new();
    let mut is_known = |place: &Path| {
        let is_at_home = at_home.iter().any(|(_, name, _)| *name != ".gitconfig" && place.ends_with(name));
        let Some(repository) = is_at_home.then(|| around(place, is_open)).flatten() else { return false };
        let Ok(inside) = place.strip_prefix(repository.root) else { return false };
        let index = indexes.entry(repository.own.clone()).or_insert_with_key(|own| names_known(own));
        // When nobody can tell, a deletion that isn't lost is worth more than a shell without a message.
        index.as_ref().is_none_or(|names| has(names, inside))
    };
    let settle = |(place, filler): &(PathBuf, Filler)| {
        let is_file = matches!(filler, Filler::File(_));
        (place.clone(), if is_file && is_known(place) { Filler::Folder } else { *filler })
    };
    missing.iter().map(settle).collect()
}

/// The index as it is. None in the forms that don't have each name in one piece, and when it can't be read.
fn names_known(own: &Path) -> Option<Vec<u8>> {
    let index = read(&own.join("index"), LONGEST_INDEX)?;
    let version = index.get(4..8);
    let is_split = std::fs::read_dir(own).is_ok_and(|mut files| {
        files.any(|file| file.is_ok_and(|file| file.file_name().as_bytes().starts_with(b"sharedindex.")))
    });
    let is_plain = index.is_empty() || matches!(version, Some([0, 0, 0, 2 | 3])) && !is_split;
    is_plain.then_some(index)
}

/// A name ends with a zero byte there, and before it stand numbers. One more in a deeper folder does no harm.
fn has(index: &[u8], inside: &Path) -> bool {
    index.split(|byte| *byte == 0).any(|part| part.ends_with(inside.as_os_str().as_bytes()))
}

/// What has to stand in the list of each repository. `missing` are the places that something stands in for.
pub fn left_out(missing: &[(PathBuf, Filler)], is_open: IsOpen<'_>) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut lines: BTreeMap<PathBuf, String> = BTreeMap::new();
    for (place, _) in missing.iter().filter(|(place, filler)| {
        // Git leaves empty folders out by itself, and never lists what lies in `.git`.
        matches!(filler, Filler::File(_)) && !place.iter().any(|part| part == ".git")
    }) {
        let Some(repository) = around(place, is_open) else { continue };
        let list = repository.all.join("info/exclude");
        if let Some(line) = place.strip_prefix(repository.root).ok().and_then(line_for)
            && is_open(&list)
        {
            lines.entry(list).or_default().push_str(&line);
        }
    }
    let with_lines = |(path, lines): (PathBuf, String)| {
        let mut list = read(&path, LONGEST_LIST)?;
        if !list.is_empty() && !list.ends_with(b"\n") {
            list.push(b'\n');
        }
        list.extend_from_slice(lines.as_bytes());
        Some((path, list))
    };
    lines.into_iter().filter_map(with_lines).collect()
}

/// The file as it is, or an empty one where there is none. Commands can put a link in its place at any moment, to
/// a file that they can't see. So what was opened has to be the very file of that name.
fn read(path: &Path, longest: u64) -> Option<Vec<u8>> {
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
    let is_plain = file.metadata().is_ok_and(|about| about.is_file() && about.len() <= longest);
    if real != path || !is_plain {
        return None;
    }
    let mut text = Vec::new();
    file.take(longest).read_to_end(&mut text).ok()?;
    Some(text)
}

fn line_for(inside: &Path) -> Option<String> {
    let name = inside.to_str().filter(|name| !name.contains('\n'))?;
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
    use std::os::unix::fs::symlink;

    use super::*;

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let real = folder.path().canonicalize().unwrap();
        (folder, real)
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn only_files_outside_of_git_are_added_to_the_list_of_their_repository() {
        let (_folder, folder) = folder();
        let list = folder.join("home/.git/info/exclude");
        write(&folder.join("home/.git/HEAD"), "ref: refs/heads/main\n");
        write(&list, "mine");
        let places = [
            ("home/.gitconfig", Filler::File("")),
            ("home/a[b]*/x", Filler::File("")),
            ("home/.claude", Filler::Folder),
            ("home/.git/commondir", Filler::File(".\n")),
            ("elsewhere/.bashrc", Filler::File("")),
        ];
        let lists = left_out(&places.map(|(name, filler)| (folder.join(name), filler)), &|_| true);
        let wanted = b"mine\n/.gitconfig\n/a\\[b]\\*/x\n".to_vec();
        assert_eq!(lists, BTreeMap::from([(list, wanted)]));
    }

    /// A command can write in there, and it must not get to see through us what is hidden from it.
    #[test]
    fn nothing_is_read_through_a_link() {
        let (_folder, folder) = folder();
        let (git, secrets) = (folder.join("home/.git"), folder.join("secrets"));
        write(&git.join("HEAD"), "");
        write(&secrets.join("exclude"), "SECRET");
        std::fs::create_dir(git.join("info")).unwrap();
        let list = git.join("info/exclude");
        let look = || left_out(&[(folder.join("home/.gitconfig"), Filler::File(""))], &|_| true);
        assert_eq!(look()[&list], b"/.gitconfig\n", "there is none yet");

        symlink(secrets.join("exclude"), &list).unwrap();
        assert!(look().is_empty(), "the file");
        std::fs::remove_dir_all(git.join("info")).unwrap();
        symlink(&secrets, git.join("info")).unwrap();
        assert!(look().is_empty(), "the folder");
        std::fs::remove_file(git.join("info")).unwrap();
        std::fs::create_dir(git.join("info")).unwrap();
        let name = std::ffi::CString::new(list.to_str().unwrap()).unwrap();
        // SAFETY: the name ends with a zero byte.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(look().is_empty(), "nobody waits for a writer");
    }

    #[test]
    fn a_file_that_git_knows_gets_a_folder() {
        let (_folder, folder) = folder();
        let git = folder.join("home/.git");
        write(&git.join("HEAD"), "");
        let at_home =
            [".bashrc", ".zshrc", ".gitconfig"].map(|name| (folder.join("home"), name, Filler::File("")));
        let places = at_home.clone().map(|(home, name, filler)| (home.join(name), filler));
        let folders = || {
            let settled = settled(&places, &at_home, &|_| true);
            let folders = settled.into_iter().filter(|(_, filler)| *filler == Filler::Folder);
            folders.map(|(place, _)| place.file_name().unwrap().to_owned()).collect::<Vec<_>>()
        };
        assert!(folders().is_empty(), "nothing was ever committed");
        let index =
            |version: char| format!("DIRC\0\0\0{version}\0\0\0\u{2}\0\u{7}.bashrc\0\0\u{a}.gitconfig\0");
        write(&git.join("index"), &index('\u{2}'));
        assert_eq!(folders(), [".bashrc"]);
        // Then nobody can tell, and both could be known.
        write(&git.join("index"), &index('\u{4}'));
        assert_eq!(folders(), [".bashrc", ".zshrc"]);
        write(&git.join("index"), &index('\u{2}'));
        write(&git.join("sharedindex.0"), "");
        assert_eq!(folders(), [".bashrc", ".zshrc"]);
    }
}
