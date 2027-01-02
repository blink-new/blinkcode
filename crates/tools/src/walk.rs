//! Walking a project the way a developer sees it: without what the ignore files name.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_api::Confinement;
use blinkcode_protocol::away;
use ignore::{DirEntry, WalkBuilder};

use crate::{options::Skips, paths::real, place::Place};

/// Folders that hold a tool's own data and never an answer.
const NEVER: &[&str] = &[".git", ".hg", ".svn", ".jj"];

/// Folders that were passed by, because of [`lists_lead_away`].
#[derive(Clone, Default)]
pub struct PassedBy(Arc<Mutex<Vec<PathBuf>>>);

impl PassedBy {
    /// For the model, when there are any.
    pub fn said(&self, shown: impl Fn(&Path) -> String) -> Option<String> {
        const MOST: usize = 5;
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
        all.sort();
        all.dedup();
        let names: Vec<String> = all.iter().take(MOST).map(|folder| shown(folder)).collect();
        let more = if all.len() > MOST { format!(" and {} more", all.len() - MOST) } else { String::new() };
        (!all.is_empty()).then(|| {
            format!(
                "[not searched: {}{more}. What to ignore there is on another computer.]",
                names.join(", ")
            )
        })
    }
}

/// Whether a list of what to ignore in this folder is a link to another computer. The walk would follow it by itself.
fn lists_lead_away(folder: &Path) -> bool {
    let lists = [".ignore", ".gitignore"].map(|name| folder.join(name));
    lists.iter().any(|list| list.is_symlink() && away(list).is_some())
}

/// Keeps a walk on this computer. Where a list of the folder itself or of one around it lies somewhere else, none counts.
pub fn stay_here(walk: &mut WalkBuilder, root: &Path) {
    if root.ancestors().any(lists_lead_away) {
        walk.ignore(false).git_ignore(false).git_exclude(false).parents(false);
    }
}

/// The same for a folder on the way. Such a one is passed by.
pub fn stays_here(entry: &DirEntry) -> bool {
    !entry.file_type().is_some_and(|kind| kind.is_dir()) || !lists_lead_away(entry.path())
}

/// Hidden files are part of a project (`.github`, `.env.example`). Ignore files count, also
/// outside a Git repository. What the person keeps unreadable is left out in silence.
pub fn files(root: &Place, confinement: &Confinement, skips: Skips, passed: &PassedBy) -> WalkBuilder {
    let hidden: Vec<PathBuf> = match confinement {
        Confinement::Sandbox { unreadable, .. } => unreadable.iter().map(|path| real(path)).collect(),
        Confinement::None => Vec::new(),
    };
    let (given_root, real_root) = (root.to_path_buf(), root.real().to_owned());
    // Asked once: this goes for every file of the project.
    let (is_real, is_in_proc) =
        (given_root.as_os_str() == real_root.as_os_str(), real_root.starts_with("/proc"));
    let (passed, mut walk) = (passed.clone(), WalkBuilder::new(&given_root));
    stay_here(&mut walk, &real_root);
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
        if hidden.iter().any(|hidden| path.starts_with(hidden)) || skips(&path) {
            return false;
        }
        let stays = stays_here(entry);
        if !stays {
            passed.0.lock().unwrap_or_else(PoisonError::into_inner).push(entry.path().to_owned());
        }
        stays
    });
    walk
}
