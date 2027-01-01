//! Folders that a tool fills again. Git's own files say whether anybody's work can be in one: it has
//! to be ignored, or hold nothing but bytecode, and no file of it may be tracked. Git isn't started
//! for that.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use ignore::{Match, gitignore::GitignoreBuilder};
use memchr::memmem;

const MADE: [&str; 11] = [
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".venv",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".turbo",
];
const LARGEST_LIST: u64 = 1 << 20;
const LARGEST_INDEX: u64 = 1 << 26;

/// Whether this folder in `project` can be deleted without a loss. `path` is where it really is.
/// Whatever can't be read means no.
pub(crate) fn is_made_again(path: &Path, project: &Path) -> bool {
    let is_named = path.file_name().is_some_and(|name| MADE.iter().any(|made| name == *made));
    // One with a repository in it holds work of its own, such as a branch for pages in `dist`.
    if !is_named || path.join(".git").exists() || !path.is_dir() && path.exists() {
        return false;
    }
    let is_bytecode = path.ends_with("__pycache__") && holds_only_bytecode(path);
    let Some(top) = path.parent().and_then(crate::paths::repository) else { return is_bytecode };
    let Some(git) = git_folder(&top) else { return false };
    (is_bytecode
        || [false, true].iter().all(|any_case| is_ignored(path, project, &top, &git, *any_case))
        || ignores_itself(path))
        && has_no_file_of(path, &top, &git) == Some(true)
}

/// A file of this size at most. Never a pipe or a device, which would wait for ever.
fn small(path: &Path, most: u64) -> Option<Vec<u8>> {
    let about = fs::symlink_metadata(path).ok().filter(|about| about.is_file() && about.len() <= most)?;
    let mut text = Vec::with_capacity(usize::try_from(about.len()).ok()?);
    fs::File::open(path).ok()?.take(most).read_to_end(&mut text).ok()?;
    Some(text)
}

/// One line of an index.
pub(crate) struct Entry {
    pub name: String,
    /// It is a commit of another repository that belongs to this one.
    pub is_repository: bool,
}

/// What the index of a repository names, in each form that Git writes
/// (<https://git-scm.com/docs/index-format>). `None`: nobody here can tell, because it can't be read, or a part of it
/// lies in another file, or whole folders are one entry.
pub(crate) fn entries_in(git: &Path) -> Option<Vec<Entry>> {
    let file = git.join("index");
    if file.symlink_metadata().is_err() {
        // A repository without a file so far.
        return git.join("HEAD").exists().then(Vec::new);
    }
    let index = small(&file, LARGEST_INDEX)?;
    // The numbers of SHA-1, and those of SHA-256.
    [20, 32].into_iter().find_map(|length| entries_of(&index, length))
}

/// `None` as soon as anything isn't as it should be. So an index in one form is never taken for one in another.
fn entries_of(index: &[u8], length_of_id: usize) -> Option<Vec<Entry>> {
    let number = |at: usize| Some(u32::from_be_bytes(index.get(at..at + 4)?.try_into().ok()?));
    let version = number(4).filter(|version| index.starts_with(b"DIRC") && (2..=4).contains(version))?;
    let end = index.len().checked_sub(length_of_id)?;
    let mut entries = Vec::new();
    let (mut at, mut name) = (12, Vec::new());
    for _ in 0..number(8)? {
        let is_repository = match number(at + 24)? >> 12 {
            0o10 | 0o12 => false,
            0o16 => true,
            _ => return None,
        };
        let flags = index.get(at + 40 + length_of_id..at + 42 + length_of_id)?;
        let flags = u16::from_be_bytes([flags[0], flags[1]]);
        let mut start = at + 42 + length_of_id + if flags & 0x4000 == 0 { 0 } else { 2 };
        if version == 4 {
            // So many letters of the name before don't count, and the rest of them comes first in this one.
            let mut less = usize::from(index.get(start)? & 0x7f);
            while index.get(start)? & 0x80 != 0 {
                start += 1;
                less = less.checked_add(1)?.checked_mul(0x80)? | usize::from(index.get(start)? & 0x7f);
            }
            start += 1;
            name.truncate(name.len().checked_sub(less)?);
        } else {
            name.clear();
        }
        let length = memchr::memchr(0, index.get(start..end)?)?;
        name.extend_from_slice(&index[start..start + length]);
        if name.is_empty() || name.len().min(0xfff) != usize::from(flags & 0xfff) {
            return None;
        }
        entries.push(Entry { name: String::from_utf8_lossy(&name).into_owned(), is_repository });
        // Zeros fill it up to eight bytes, and there is at least one. In version 4 there is just one.
        at = if version == 4 { start + length + 1 } else { at + ((start - at + length) / 8 + 1) * 8 };
    }
    // What comes behind has a name of four letters and its size. `link` and `sdir` say that not all is in here.
    while at < end {
        let kind = index.get(at..at + 4)?;
        if kind == b"link" || kind == b"sdir" {
            return None;
        }
        at += 8 + usize::try_from(number(at + 4)?).ok()?;
    }
    (at == end).then_some(entries)
}

/// Where Git keeps its index for this folder: `.git`, or the place that a file of this name tells.
pub(crate) fn git_folder(top: &Path) -> Option<PathBuf> {
    let git = top.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    let text = String::from_utf8(small(&git, 4096)?).ok()?;
    Some(top.join(text.strip_prefix("gitdir:")?.trim()))
}

/// The nearest list decides, and in it the last line that fits. In an ignored folder all is ignored.
/// `any_case`: capital letters make no difference, as on most Macs. Nobody here knows what holds for
/// this disk, so it has to be ignored both ways.
fn is_ignored(path: &Path, project: &Path, top: &Path, git: &Path, any_case: bool) -> bool {
    let Ok(inside) = path.strip_prefix(top) else { return false };
    let lists = |folder: &Path| {
        let own = (folder.join(".gitignore"), folder.to_owned());
        let of_all = (folder == top).then(|| (git.join("info/exclude"), top.to_owned()));
        [Some(own), of_all].into_iter().flatten()
    };
    let mut at = top.to_owned();
    for name in inside.components() {
        at.push(name);
        let found =
            at.ancestors().skip(1).take_while(|folder| folder.starts_with(top)).flat_map(lists).find_map(
                |(list, root)| {
                    let text = String::from_utf8(small(&list, LARGEST_LIST)?).ok()?;
                    let mut rules = GitignoreBuilder::new(root);
                    let _ = rules.case_insensitive(any_case);
                    for line in text.lines() {
                        let _ = rules.add_line(None, line);
                    }
                    match rules.build().ok()?.matched(&at, true) {
                        Match::None => None,
                        Match::Ignore(_) => Some(true),
                        Match::Whitelist(_) => Some(false),
                    }
                },
            );
        if found == Some(true) {
            // Where the whole project is ignored, that says nothing about this folder.
            return !project.starts_with(&at);
        }
    }
    false
}

/// `*` in a list of its own, as pytest, mypy, Ruff and uv write it.
fn ignores_itself(path: &Path) -> bool {
    let text = small(&path.join(".gitignore"), 4096).and_then(|text| String::from_utf8(text).ok());
    text.is_some_and(|text| {
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
        lines.next() == Some("*") && lines.next().is_none()
    })
}

/// Python writes these again from the files beside the folder.
fn holds_only_bytecode(path: &Path) -> bool {
    const MOST: usize = 10_000;
    let Ok(files) = fs::read_dir(path) else { return !path.exists() };
    files.take(MOST + 1).enumerate().all(|(index, file)| {
        file.is_ok_and(|file| {
            let is_file = file.file_type().is_ok_and(|kind| kind.is_file());
            index < MOST && is_file && file.path().extension().is_some_and(|end| end == "pyc")
        })
    })
}

/// Whether the index names no file below this folder. `None`: it can't be told.
fn has_no_file_of(path: &Path, top: &Path, git: &Path) -> Option<bool> {
    List::read(git).has_none(path, top, true)
}

/// The files that a repository has, as its index names them.
enum List {
    /// A repository without a file so far.
    Empty,
    /// It can't be read, or not by us.
    Unclear,
    /// The index, and the same in small letters.
    Is(Vec<u8>, Vec<u8>),
}

impl List {
    fn read(git: &Path) -> Self {
        let index = git.join("index");
        if !index.exists() {
            return if git.join("HEAD").exists() { Self::Empty } else { Self::Unclear };
        }
        let Some(index) = small(&index, LARGEST_INDEX) else { return Self::Unclear };
        let Some(version) = index.get(4..8).and_then(|four| four.try_into().ok()).map(u32::from_be_bytes)
        else {
            return Self::Unclear;
        };
        // In version 4 names are shortened. The parts `link` and `sdir`, each with its size behind it,
        // say that files are in another index, or whole folders one entry.
        let is_plain = index.starts_with(b"DIRC") && (2..=3).contains(&version);
        let is_split = memmem::find_iter(&index, b"link").any(|at| {
            let size =
                index.get(at + 4..at + 8).and_then(|size| size.try_into().ok()).map(u32::from_be_bytes);
            size.is_some_and(|size| size >= 20 && size as usize <= index.len() - at)
        });
        if !is_plain || is_split || memmem::find(&index, b"sdir\0\0\0\0").is_some() {
            return Self::Unclear;
        }
        let small_letters = index.to_ascii_lowercase();
        Self::Is(index, small_letters)
    }

    /// Whether it names no file below this folder, or none of this very name. `None`: it can't be told.
    fn has_none(&self, path: &Path, top: &Path, is_folder: bool) -> Option<bool> {
        let (index, small_letters) = match self {
            Self::Empty => return Some(true),
            Self::Unclear => return None,
            Self::Is(index, small_letters) => (index, small_letters),
        };
        let names: Vec<_> =
            path.strip_prefix(top).ok()?.iter().map(|name| name.to_str()).collect::<Option<_>>()?;
        // The index can spell a name in another way than the disk: `é` as one letter or as two, and on a
        // disk that takes both for the same, `Docs` for `docs`.
        let end = if is_folder { "/" } else { "\0" };
        let wanted = format!("{}{end}", names.join("/")).to_ascii_lowercase();
        if !wanted.is_ascii() {
            return None;
        }
        // Before a name stand two bytes with its length, and in version 3 perhaps two more.
        let begins = |at: usize| {
            let length = index[at..].iter().position(|byte| *byte == 0).unwrap_or_default().min(0xfff);
            [at.checked_sub(2), at.checked_sub(4)].into_iter().flatten().any(|flags| {
                usize::from(u16::from_be_bytes([index[flags], index[flags + 1]]) & 0xfff) == length
            })
        };
        Some(!memmem::find_iter(small_letters, wanted.as_bytes()).any(begins))
    }
}
