//! Which files Git knows, read from its index without running Git or writing anything.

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

/// The commits made here since a time, in milliseconds since 1970, as Git's own record of the branch says: the
/// beginning of their numbers and their first lines, the newest first. None when the branch is back where it was, and
/// when another one was checked out since: then nobody can tell what is where.
pub(crate) fn commits_since(folder: &Path, since: u64) -> Vec<String> {
    let record = around(folder).and_then(|(_, git)| place::read_some(&git.join("logs/HEAD"), 64 << 20).ok());
    let record = record.unwrap_or_default();
    // `<from> <to> <name> <<address>> <seconds> <zone>\t<what>: <first line>`
    let entry = |line: &[u8]| {
        let line = String::from_utf8_lossy(line).into_owned();
        let (who, what) = line.split_once('\t')?;
        let seconds: u64 = who.rsplit(' ').nth(1)?.parse().ok()?;
        let mut ids = who.split(' ').map(str::to_owned);
        (seconds >= since / 1000).then_some((ids.next()?, ids.next()?, what.to_owned()))
    };
    let lines = record.split(|byte| *byte == b'\n').rev().skip_while(|line| line.is_empty());
    let entries: Vec<_> = lines.map_while(entry).collect();
    let is = |what: &str, words: &[&str]| words.iter().any(|word| what.starts_with(word));
    let is_back = entries.last().zip(entries.first()).is_some_and(|((from, ..), (_, to, _))| from == to);
    if is_back || entries.iter().any(|(.., what)| is(what, &["checkout"])) {
        return Vec::new();
    }
    let made = entries.iter().filter(|(.., what)| is(what, &["commit", "merge", "cherry-pick", "revert"]));
    let named = made.map(|(_, to, what)| {
        let first_line = what.split_once(": ").map_or("", |(_, line)| line);
        format!("{} {first_line}", to.get(..7).unwrap_or(to)).trim_end().to_owned()
    });
    named.collect()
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

    /// A commit of the same second counts: Git keeps no finer time.
    #[test]
    fn commits_are_named_from_a_time_until_the_branch_is_back() {
        let dir = tempfile::tempdir().unwrap();
        let record = dir.path().join(".git/logs/HEAD");
        fs::create_dir_all(record.parent().unwrap()).unwrap();
        assert!(commits_since(dir.path(), 0).is_empty());
        let entries = [
            ("0", "aaaaaaaaaa", 100, "commit (initial): start"),
            ("aaaaaaaaaa", "bbbbbbbbbb", 200, "commit: one: a\ttab"),
            ("bbbbbbbbbb", "cccccccccc", 300, "commit (amend): two"),
            ("cccccccccc", "aaaaaaaaaa", 400, "reset: moving to a"),
        ];
        let text = |entries: &[(&str, &str, u64, &str)]| -> String {
            let line =
                |(from, to, at, what): &(_, _, _, _)| format!("{from} {to} A B <a@b.c> {at} -0800\t{what}\n");
            entries.iter().map(line).collect()
        };
        fs::write(&record, text(&entries[..3])).unwrap();
        let deep = dir.path().join("deep/er");
        let all = ["ccccccc two", "bbbbbbb one: a\ttab", "aaaaaaa start"];
        for (since, count) in [(0, 3), (100_999, 3), (101_000, 2), (201_000, 1), (301_000, 0)] {
            assert_eq!(commits_since(&deep, since), all[..count], "since {since}");
        }
        fs::write(&record, text(&entries)).unwrap();
        assert!(commits_since(&deep, 101_000).is_empty(), "the branch is back where it was");
        let other = [entries[1], ("bbbbbbbbbb", "dddddddddd", 300, "checkout: moving from main to other")];
        fs::write(&record, text(&other)).unwrap();
        assert!(commits_since(&deep, 101_000).is_empty(), "another branch");
        fs::write(&record, "nothing of Git's\n").unwrap();
        assert!(commits_since(&deep, 0).is_empty());
    }
}
