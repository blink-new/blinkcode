//! What Git ignores, and what a copy of the project needs of it. A swarm asks for its workers, and
//! the program for a worktree of the person.

use std::{collections::BTreeSet, fs, io, path::Path};

use crate::{copying, home::split};

/// Folders that are never part of anybody's work, also in a project that forgot to ignore them.
pub(crate) const NEVER_WORK: [&str; 5] =
    ["__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", "node_modules"];
/// Ignored folders that programs fill again by themselves. Not worth a word when they are missing.
const MADE_AGAIN: [&str; 8] = ["target", ".next", ".turbo", ".gradle", ".cache", "coverage", "dist", "build"];
/// Ignored folders without which nothing runs. They are copied along; where the disk can share
/// the space, that costs almost nothing.
const DEPENDENCIES: [&str; 6] = ["node_modules", ".venv", "venv", "vendor", "Pods", "bower_components"];
/// Files that the system leaves everywhere.
const NOBODYS: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];
/// A list in the project of ignored files that copies need, in the form of `.gitignore`.
const INCLUDE: &str = ".worktreeinclude";

type Outcome<T> = Result<T, String>;

/// What comes along into a copy although Git ignores it, and what doesn't.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Along {
    /// Files, and folders with a `/` at the end, from the root of the project.
    pub names: Vec<String>,
    /// What stays behind, and why.
    pub left_out: Vec<String>,
}

impl Along {
    /// `git` runs Git in the project.
    pub fn find(project: &Path, git: impl Fn(&[&str]) -> Outcome<Vec<u8>>) -> Outcome<Self> {
        let ignored = git(&["ls-files", "-o", "-i", "--exclude-standard", "--directory", "-z"])?;
        let include = project.join(INCLUDE);
        let listed = if include.is_file() {
            git(&["ls-files", "-o", "-i", &format!("--exclude-from={INCLUDE}"), "-z"])?
        } else {
            Vec::new()
        };
        let mut left_out = Vec::new();
        let mut along: BTreeSet<String> = names(&listed).collect();
        for name in names(&ignored) {
            let last = last_of(&name);
            if DEPENDENCIES.contains(&last) {
                along.insert(name);
                continue;
            }
            if fills_itself(last) {
                continue;
            }
            // Git gives a folder in which everything is ignored as one name.
            let (inside, has_more) =
                if name.ends_with('/') { look_inside(project, &name) } else { (vec![], true) };
            along.extend(inside);
            let is_part = |known: &String| *known == name || name.ends_with('/') && known.starts_with(&name);
            if has_more && !names(&listed).any(|known| is_part(&known)) {
                left_out.push(format!("{name}: ignored by Git"));
            }
        }
        Ok(Self { names: along.into_iter().collect(), left_out })
    }
}

/// Copies one of the names into another folder. What is there already stays as it is.
pub fn bring(project: &Path, name: &str, to: &Path) -> io::Result<()> {
    copying::copy(&project.join(name), &to.join(name))
}

/// Ignored files that somebody wanted: neither dependencies nor what programs fill by themselves.
/// They are nowhere else, so whoever deletes the folder has to know them.
pub fn ignored_work(project: &Path, git: impl Fn(&[&str]) -> Outcome<Vec<u8>>) -> Outcome<Vec<String>> {
    let ignored = git(&["ls-files", "-o", "-i", "--exclude-standard", "--directory", "-z"])?;
    let mut found = Vec::new();
    let mut open: Vec<String> = names(&ignored).collect();
    while let Some(name) = open.pop() {
        if is_nobodys_work(&name) {
            continue;
        }
        if !name.ends_with('/') {
            found.push(name);
            continue;
        }
        for entry in fs::read_dir(project.join(&name)).into_iter().flatten().flatten() {
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            let last = entry.file_name().to_string_lossy().into_owned();
            open.push(format!("{name}{last}{}", if is_folder { "/" } else { "" }));
        }
    }
    found.sort();
    Ok(found)
}

/// Folders of dependencies inside an ignored folder, and whether it holds anything else.
fn look_inside(project: &Path, name: &str) -> (Vec<String>, bool) {
    let (mut found, mut has_more) = (Vec::new(), false);
    let mut open = vec![name.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(project.join(&folder)).into_iter().flatten().flatten() {
            let last = entry.file_name().to_string_lossy().into_owned();
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                has_more = true;
            } else if DEPENDENCIES.contains(&last.as_str()) {
                found.push(format!("{folder}{last}/"));
            } else if !fills_itself(&last) {
                open.push(format!("{folder}{last}/"));
            }
        }
    }
    (found, has_more)
}

fn fills_itself(folder: &str) -> bool {
    NEVER_WORK.contains(&folder) || MADE_AGAIN.contains(&folder)
}

/// Dependencies, what programs fill by themselves, and what the system leaves everywhere.
pub(crate) fn is_nobodys_work(name: &str) -> bool {
    let last = last_of(name);
    DEPENDENCIES.contains(&last) || fills_itself(last) || NOBODYS.contains(&last)
}

fn last_of(name: &str) -> &str {
    name.trim_end_matches('/').rsplit('/').next().unwrap_or_default()
}

pub(crate) fn names(list: &[u8]) -> impl Iterator<Item = String> {
    split(list).filter_map(|name| std::str::from_utf8(name).ok()).map(str::to_owned)
}
