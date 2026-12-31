//! Which files Git knows, read from its index without running Git or writing anything.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::place;

/// The files Git tracks around a folder, by real path. `None` when there is no repository or
/// its index can't be read, and then nothing is claimed.
pub(crate) fn tracked(folder: &Path) -> Option<HashSet<PathBuf>> {
    let top = folder.ancestors().find(|p| p.join(".git").exists())?;
    let mut git = top.join(".git");
    if git.is_file() {
        // A worktree or submodule: a line that says where the folder is.
        let text = String::from_utf8(place::read_some(&git, 1 << 16).ok()?).ok()?;
        git = top.join(text.strip_prefix("gitdir:")?.trim());
    }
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
}
