//! What Git knows, read from its own files without running Git or writing anything. Those files can come from anybody
//! with a folder, and a command of the agent can write them.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::place;

/// The repository around a folder: its files, and what Git keeps about them.
fn around(folder: &Path) -> Option<(&Path, PathBuf)> {
    let top = folder.ancestors().find(|p| p.join(".git").exists())?;
    let mut git = top.join(".git");
    if git.is_file() {
        // A worktree or submodule: a line that says where the folder is.
        let text = String::from_utf8(place::read_some(&git, 1 << 16).ok()?).ok()?;
        git = top.join(text.strip_prefix("gitdir:")?.trim());
    }
    Some((top, git))
}

/// How many commits were made here since a time, in milliseconds since 1970, as Git's own record of the
/// branch says. None when the branch is back where it was.
pub(crate) fn commits_since(folder: &Path, since: u64) -> usize {
    let moves = head_moves(folder, since);
    match (moves.last(), moves.first()) {
        (Some(first), Some(last)) if first.from != last.to => {
            moves.iter().filter(|went| went.is_commit).count()
        }
        _ => 0,
    }
}

/// The name that Git gives to a commit or a tree: 40 or 64 hex digits, and nothing else. So none that was read from a file
/// can be an option or a path when Git gets to see it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ObjectId(String);

impl ObjectId {
    pub fn parse(text: &str) -> Option<Self> {
        let is_name = [40, 64].contains(&text.len()) && text.bytes().all(|digit| digit.is_ascii_hexdigit());
        is_name.then(|| Self(text.to_owned()))
    }

    /// The tree without any file, which every repository knows.
    pub fn empty_tree() -> Self {
        Self("4b825dc642cb6eb9a060e54bf8d69288fbee4904".to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// How HEAD went from one commit to another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadMove {
    /// In seconds since 1970. Git keeps no finer time.
    pub at: u64,
    /// The empty tree when there was no commit yet.
    pub from: ObjectId,
    to: ObjectId,
    is_commit: bool,
}

/// What Git's own record says of a folder since a time, in milliseconds since 1970, the newest first. What isn't a line
/// of Git is left out.
pub fn head_moves(folder: &Path, since: u64) -> Vec<HeadMove> {
    let record = around(folder).and_then(|(_, git)| place::read_some(&git.join("logs/HEAD"), 64 << 20).ok());
    let record = record.unwrap_or_default();
    // `<from> <to> <name> <<address>> <seconds> <zone>\t<what>`
    let entry = |line: &[u8]| {
        let line = String::from_utf8_lossy(line);
        let (who, what) = line.split_once('\t')?;
        let at: u64 = who.rsplit(' ').nth(1)?.parse().ok()?;
        let mut ids = who.split(' ').map(|id| {
            let has_none = id.bytes().all(|digit| digit == b'0');
            ObjectId::parse(id).map(|id| if has_none { ObjectId::empty_tree() } else { id })
        });
        let is_commit =
            ["commit", "merge", "cherry-pick", "revert"].iter().any(|word| what.starts_with(word));
        Some(HeadMove { at, from: ids.next()??, to: ids.next()??, is_commit })
    };
    let lines = record.split(|byte| *byte == b'\n').rev();
    lines.filter_map(entry).take_while(|went| went.at >= since / 1000).collect()
}

/// The branch of a folder, or the beginning of its commit when it is on none.
pub fn branch(folder: &Path) -> Option<String> {
    let (_, git) = around(folder)?;
    let head = String::from_utf8(place::read_some(&git.join("HEAD"), 1 << 16).ok()?).ok()?;
    let head = head.trim();
    Some(head.strip_prefix("ref: refs/heads/").map_or_else(|| head.chars().take(8).collect(), str::to_owned))
}

/// The files Git tracks around a folder, by real path. `None` when there is no repository or
/// its index can't be read, and then nothing is claimed.
pub(crate) fn tracked(folder: &Path) -> Option<HashSet<PathBuf>> {
    let (top, git) = around(folder)?;
    let index = git.join("index");
    let names = names(&place::read_some(&index, u64::MAX).ok()?)?;
    Some(names.into_iter().map(|name| top.join(name)).collect())
}

/// The names in an index of version 2, 3 or 4
/// (<https://git-scm.com/docs/index-format>).
fn names(index: &[u8]) -> Option<Vec<PathBuf>> {
    let number = |at: usize| Some(u32::from_be_bytes(index.get(at..at + 4)?.try_into().ok()?));
    if index.get(..4)? != b"DIRC" {
        return None;
    }
    let (version, count) = (number(4)?, number(8)?);
    if !(2..=4).contains(&version) {
        return None;
    }
    let mut out = Vec::new();
    let mut last: Vec<u8> = Vec::new();
    let mut at = 12;
    for _ in 0..count {
        let start = at;
        let flags = u16::from_be_bytes(index.get(at + 60..at + 62)?.try_into().ok()?);
        at += if flags & 0x4000 != 0 && version > 2 { 64 } else { 62 };
        if version == 4 {
            // How much of the name before to drop, then the rest.
            let mut drop = usize::from(index.get(at)? & 0x7f);
            while index.get(at)? & 0x80 != 0 {
                at += 1;
                drop = (drop + 1) << 7 | usize::from(index.get(at)? & 0x7f);
            }
            at += 1;
            last.truncate(last.len().checked_sub(drop)?);
        } else {
            last.clear();
        }
        let end = at + memchr::memchr(0, index.get(at..)?)?;
        last.extend_from_slice(&index[at..end]);
        at = if version == 4 { end + 1 } else { start + (end - start + 8) / 8 * 8 };
        out.push(super::path_text::from_text(std::str::from_utf8(&last).unwrap_or_default()));
    }
    Some(out)
}

/// Lines `new` has and `old` doesn't, and the other way round. `None` when one is not text.
pub(crate) fn lines(old: &[u8], new: &[u8]) -> Option<(u64, u64)> {
    let text = |bytes: &[u8]| super::text::TextFormat::read(bytes).map(|(text, _)| text);
    let (old, new) = (text(old)?, text(new)?);
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[head..], &b[head..]);
    let tail = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[..a.len() - tail], &b[..b.len() - tail]);
    // The number of edits, by Myers. The difference in length then gives both numbers.
    let edits = distance(a, b).unwrap_or(a.len() + b.len());
    let gained = (edits + b.len()).saturating_sub(a.len()) / 2;
    Some((gained as u64, (edits - gained) as u64))
}

fn distance(a: &[&str], b: &[&str]) -> Option<usize> {
    /// A rewrite this large is shown as one.
    const MOST: usize = 2000;
    let (n, m) = (a.len() as isize, b.len() as isize);
    let most = (a.len() + b.len()).min(MOST);
    let middle = most as isize + 1;
    let mut far = vec![0isize; 2 * most + 3];
    for d in 0..=most as isize {
        for k in (-d..=d).step_by(2) {
            let at = |k: isize| (k + middle) as usize;
            let mut x = if k == -d || (k != d && far[at(k - 1)] < far[at(k + 1)]) {
                far[at(k + 1)]
            } else {
                far[at(k - 1)] + 1
            };
            while x < n && x - k < m && x - k >= 0 && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            far[at(k)] = x;
            if x >= n && x - k >= m {
                return Some(d as usize);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn lines_are_counted_like_a_diff() {
        assert_eq!(lines(b"a\nb\nc\n", b"a\nB\nc\n"), Some((1, 1)));
        assert_eq!(lines(b"", b"a\nb\n"), Some((2, 0)));
        assert_eq!(lines(b"a\nb\nc\nd\n", b"b\nd\ne\n"), Some((1, 2)));
        assert_eq!(lines(b"same\n", b"same\n"), Some((0, 0)));
        assert_eq!(lines(b"\0", b"a"), None);
        let many: String = (0..5000).map(|i| format!("{i}\n")).collect();
        assert_eq!(lines(many.as_bytes(), b"x\n"), Some((1, 5000)));
    }

    #[test]
    fn git_says_what_it_tracks_without_being_run_later() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git").args(args).current_dir(dir.path()).output().unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        assert_eq!(tracked(dir.path()), None);
        git(&["init", "-q"]);
        let names = ["a.txt", "deep/er/b.txt", "deep/er/bb.txt", "é.txt"];
        for name in names {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
        git(&["add", "."]);
        fs::write(dir.path().join("new.txt"), "").unwrap();
        for version in ["2", "4"] {
            git(&["update-index", "--index-version", version]);
            let want: HashSet<PathBuf> = names.iter().map(|n| dir.path().join(n)).collect();
            assert_eq!(tracked(&dir.path().join("deep")), Some(want), "version {version}");
        }
    }

    /// Nothing else can be made of it, whatever a file says.
    #[test]
    fn the_name_of_a_commit_is_hex_digits_and_nothing_else() {
        let (short, long) = ("0123456789abcdefABCD".repeat(2), "0123456789abcdef".repeat(4));
        for name in [&short, &long] {
            assert_eq!(ObjectId::parse(name).unwrap().as_str(), name);
        }
        let option = format!("{:-<40}", "--output=/tmp/x");
        for other in ["", "HEAD", &short[1..], &format!("{short}0"), &format!("{}\n", &short[1..]), &option] {
            assert_eq!(ObjectId::parse(other), None, "{other:?}");
        }
    }

    /// A commit of the same second counts: Git keeps no finer time.
    #[test]
    fn commits_are_counted_from_a_time_until_the_branch_is_back() {
        let dir = tempfile::tempdir().unwrap();
        let record = dir.path().join(".git/logs/HEAD");
        fs::create_dir_all(record.parent().unwrap()).unwrap();
        assert_eq!(commits_since(dir.path(), 0), 0);
        let entries = [
            ("0", "a", 100, "commit (initial): start"),
            ("a", "b", 200, "commit: one\ttab"),
            ("b", "c", 300, "checkout: moving from main to commit"),
            ("c", "d", 300, "commit (amend): two"),
            ("d", "a", 400, "reset: moving to a"),
        ];
        let text = |entries: &[(&str, &str, u64, &str)]| -> String {
            let line = |(from, to, at, what): &(&str, &str, _, _)| {
                // What isn't of Git hides none of what is.
                let (from, to) = (from.repeat(40), to.repeat(40));
                format!(
                    "{from} {to} A B <a@b.c> {at} -0800\t{what}\n--output=x {to} A <a> {at} -0800\tcommit: x\n"
                )
            };
            entries.iter().map(line).collect()
        };
        fs::write(&record, text(&entries[..4])).unwrap();
        let deep = dir.path().join("deep/er");
        for (since, count) in [(0, 3), (100_999, 3), (101_000, 2), (201_000, 1), (301_000, 0)] {
            assert_eq!(commits_since(&deep, since), count, "since {since}");
        }
        let moves: Vec<_> = head_moves(&deep, 101_000).into_iter().map(|went| (went.at, went.from)).collect();
        let id = |digit: &str| ObjectId::parse(&digit.repeat(40)).unwrap();
        assert_eq!(moves, [(300, id("c")), (300, id("b")), (200, id("a"))]);
        assert_eq!(head_moves(&deep, 0).pop().unwrap().from, ObjectId::empty_tree());
        fs::write(&record, text(&entries)).unwrap();
        assert_eq!(commits_since(&deep, 101_000), 0, "the branch is back where it was");
        fs::write(&record, "nothing of Git's\n").unwrap();
        assert_eq!(commits_since(&deep, 0), 0);
    }
}
