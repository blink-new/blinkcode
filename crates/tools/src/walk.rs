//! Walking a project the way a developer sees it: without what the ignore files name.

use std::path::Path;

use ignore::WalkBuilder;

/// Folders that hold a tool's own data and never an answer.
const NEVER: &[&str] = &[".git", ".hg", ".svn", ".jj"];

/// Hidden files are part of a project (`.github`, `.env.example`). Ignore files count, also
/// outside a Git repository.
pub fn files(root: &Path) -> WalkBuilder {
    let mut walk = WalkBuilder::new(root);
    walk.hidden(false).require_git(false).filter_entry(|entry| {
        entry.depth() == 0 || !entry.file_name().to_str().is_some_and(|name| NEVER.contains(&name))
    });
    walk
}
