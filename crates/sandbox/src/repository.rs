use std::{
    fs::File,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use crate::plan::real;

/// The repository a linked worktree belongs to, which `git commit` in the worktree writes to.
/// To let commands commit there, add it to what they may write: its settings and hooks stay
/// protected.
pub fn repository_of(worktree: &Path) -> Option<PathBuf> {
    entry_of(worktree).map(|(repository, _)| repository)
}

/// The repository, and the folder in it that belongs to this worktree.
///
/// A file called `.git` can claim any folder, so the repository has to name this worktree too.
pub(crate) fn entry_of(worktree: &Path) -> Option<(PathBuf, PathBuf)> {
    entry_where(worktree, &|_| true)
}

/// The same, when it lies where `is_open` says so. Nothing is read anywhere else.
pub(crate) fn entry_where(worktree: &Path, is_open: &dyn Fn(&Path) -> bool) -> Option<(PathBuf, PathBuf)> {
    let file = worktree.join(".git");
    let text = read(&file)?;
    let entry = real(&worktree.join(text.strip_prefix("gitdir:")?.trim()));
    if !is_open(&entry) {
        return None;
    }
    let back = read(&entry.join("gitdir"))?;
    let all = real(&entry.join(read(&entry.join("commondir"))?.trim()));
    let is_entry = entry.parent() == Some(&all.join("worktrees"));
    (is_entry && real(&entry.join(back.trim())) == real(&file)).then_some((all, entry))
}

/// Each of these files holds one path. A command can have made them, and one that waits for a writer would hold us
/// up for ever.
fn read(path: &Path) -> Option<String> {
    let file = File::options().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
    file.metadata().ok().filter(std::fs::Metadata::is_file)?;
    let mut text = String::new();
    file.take(64 * 1024).read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    /// A command can make every file on this way.
    #[test]
    fn nobody_waits_for_a_file_that_is_a_pipe() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let entry = folder.join("all/worktrees/x");
        std::fs::create_dir_all(&entry).unwrap();
        std::fs::write(folder.join(".git"), format!("gitdir: {}\n", entry.display())).unwrap();
        std::fs::write(entry.join("commondir"), "../..\n").unwrap();
        std::fs::write(entry.join("gitdir"), folder.join(".git").to_str().unwrap()).unwrap();
        assert_eq!(entry_of(&folder), Some((folder.join("all"), entry.clone())));
        assert_eq!(entry_where(&folder, &|place| !place.starts_with(folder.join("all"))), None);

        std::fs::remove_file(entry.join("gitdir")).unwrap();
        let pipe = std::ffi::CString::new(entry.join("gitdir").to_str().unwrap()).unwrap();
        // SAFETY: the name ends with a zero byte.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        assert_eq!(entry_of(&folder), None);
    }
}
