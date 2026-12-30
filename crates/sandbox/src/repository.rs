use std::path::{Path, PathBuf};

use crate::plan::real;

/// The repository a linked worktree belongs to, which `git commit` in the worktree writes to.
/// To let commands commit there, add it to what they may write: its settings and hooks stay
/// protected.
///
/// A file called `.git` can claim any folder, so the repository has to name this worktree too.
pub fn repository_of(worktree: &Path) -> Option<PathBuf> {
    let file = worktree.join(".git");
    let text = file.is_file().then(|| std::fs::read_to_string(&file).ok())??;
    let entry = real(&worktree.join(text.strip_prefix("gitdir:")?.trim()));
    let back = std::fs::read_to_string(entry.join("gitdir")).ok()?;
    let all = real(&entry.join(std::fs::read_to_string(entry.join("commondir")).ok()?.trim()));
    let is_entry = entry.parent() == Some(&all.join("worktrees"));
    (is_entry && real(&entry.join(back.trim())) == real(&file)).then_some(all)
}
