//! Walking a project the way a developer sees it: without what the ignore files name.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

use blinkcode_api::Confinement;
use ignore::WalkBuilder;

use crate::{options::Skips, paths::real, place::Place};

/// Folders that hold a tool's own data and never an answer.
const NEVER: &[&str] = &[".git", ".hg", ".svn", ".jj"];

/// Hidden files are part of a project (`.github`, `.env.example`). Ignore files count, also
/// outside a Git repository. What the person keeps unreadable is left out in silence.
pub fn files(root: &Place, confinement: &Confinement, skips: Skips) -> WalkBuilder {
    let hidden: Vec<PathBuf> = match confinement {
        Confinement::Sandbox { unreadable, .. } => unreadable.iter().map(|path| real(path)).collect(),
        Confinement::None => Vec::new(),
    };
    let (given_root, real_root) = (root.to_path_buf(), root.real().to_owned());
    // Asked once: this goes for every file of the project.
    let (is_real, is_in_proc) =
        (given_root.as_os_str() == real_root.as_os_str(), real_root.starts_with("/proc"));
    let mut walk = WalkBuilder::new(&given_root);
    walk.hidden(false).require_git(false).filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        if entry.file_name().to_str().is_some_and(|name| NEVER.contains(&name)) {
            return false;
        }
        // Not files anybody wrote, and some of them hold the keys of running programs.
        if is_in_proc || (entry.file_name() == "proc" && entry.path() == Path::new("/proc")) {
            return false;
        }
        // Links are not followed, so below the root every path is real.
        let path = if is_real {
            Cow::Borrowed(entry.path())
        } else {
            Cow::Owned(real_root.join(entry.path().strip_prefix(&given_root).unwrap_or(entry.path())))
        };
        !hidden.iter().any(|hidden| path.starts_with(hidden)) && !skips(&path)
    });
    walk
}
