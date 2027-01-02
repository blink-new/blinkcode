//! Which folder is the project.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use blinkcode_protocol::{away, open_to_look};

use crate::files::canonical;

/// The project around the folder the program works in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Project {
    /// The folder the program works in.
    pub cwd: PathBuf,
    /// The root of the repository, or of this worktree. Without Git it is `cwd`.
    pub root: PathBuf,
    /// The repository's main folder. The same as `root`, except in a worktree. Trust, notes
    /// and the person's own project settings belong to this one.
    pub main: PathBuf,
}

impl Project {
    pub(crate) fn find(cwd: &Path, home: Option<&Path>) -> io::Result<Self> {
        let cwd = canonical(cwd)?;
        let home = home.and_then(|home| canonical(home).ok());
        home.iter().chain([&cwd]).for_each(|folder| open_to_look(folder));
        for folder in cwd.ancestors() {
            // A home folder under Git holds dotfiles. It is not the project of all below it.
            if Some(folder) == home.as_deref() || folder.parent().is_none() {
                break;
            }
            let git = folder.join(".git");
            // A project begins where it stands, and no link is followed to find that out.
            let Ok(meta) = git.symlink_metadata() else { continue };
            if meta.is_symlink() || meta.is_dir() && git.join("HEAD").symlink_metadata().is_ok() {
                return Ok(Self { root: folder.into(), main: folder.into(), cwd });
            }
            if meta.is_file() {
                let main = main_of_worktree(folder, &git).unwrap_or_else(|| folder.into());
                return Ok(Self { root: folder.into(), main, cwd });
            }
        }
        Ok(Self { root: cwd.clone(), main: cwd.clone(), cwd })
    }

    /// The folders from the root down to where we work, both included.
    pub fn folders(&self) -> Vec<PathBuf> {
        folders_between(&self.root, &self.cwd)
    }

    /// Whether a file, with its links followed, is part of the project.
    pub(crate) fn holds(&self, path: &Path) -> bool {
        canonical(path).is_ok_and(|path| path.starts_with(&self.root) || path.starts_with(&self.main))
    }
}

/// The folders from `root` down to `folder`. Empty when `folder` is somewhere else.
pub(crate) fn folders_between(root: &Path, folder: &Path) -> Vec<PathBuf> {
    if !folder.starts_with(root) {
        return Vec::new();
    }
    let mut folders: Vec<PathBuf> =
        folder.ancestors().take_while(|at| at.starts_with(root)).map(Into::into).collect();
    folders.reverse();
    folders
}

/// Follows a worktree's `.git` file to the main folder, and checks that the main folder knows
/// this worktree. Otherwise a downloaded folder could claim to belong to a trusted one.
fn main_of_worktree(folder: &Path, git: &Path) -> Option<PathBuf> {
    let canonical = |path: &Path| {
        let is_here = away(path).is_none();
        is_here.then(|| canonical(path).ok()).flatten()
    };
    let text = fs::read_to_string(git).ok()?;
    let entry = canonical(&folder.join(text.strip_prefix("gitdir:")?.trim()))?;
    let back = fs::read_to_string(entry.join("gitdir")).ok()?;
    if canonical(Path::new(back.trim()))? != canonical(git)? {
        return None;
    }
    let common = entry.parent().filter(|parent| parent.ends_with("worktrees"))?.parent()?;
    common.ends_with(".git").then(|| common.parent().map(Into::into)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository(folder: &Path) {
        fs::create_dir_all(folder.join(".git")).unwrap();
        fs::write(folder.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    }

    /// AGENT-475: started in a package, the root of the repository is found.
    #[test]
    fn the_root_is_found_from_below() {
        let temp = tempfile::tempdir().unwrap();
        let top = canonical(temp.path()).unwrap();
        repository(&top.join("repo"));
        fs::create_dir_all(top.join("repo/apps/web")).unwrap();
        let project = Project::find(&top.join("repo/apps/web"), None).unwrap();
        assert_eq!(project.root, top.join("repo"));
        assert_eq!(project.folders(), [top.join("repo"), top.join("repo/apps"), top.join("repo/apps/web")]);
        assert_eq!(Project::find(&top, None).unwrap().root, top);
    }

    #[test]
    fn a_home_folder_under_git_is_not_the_project() {
        let temp = tempfile::tempdir().unwrap();
        let home = canonical(temp.path()).unwrap();
        repository(&home);
        fs::create_dir(home.join("work")).unwrap();
        assert_eq!(Project::find(&home.join("work"), Some(&home)).unwrap().root, home.join("work"));
    }

    /// AGENT-285, AGENT-339: a worktree is a root of its own and belongs to its main folder,
    /// but only when the main folder says so too.
    #[test]
    fn a_worktree_belongs_to_a_main_folder_that_knows_it() {
        let temp = tempfile::tempdir().unwrap();
        let top = canonical(temp.path()).unwrap();
        let (main, tree, fake) = (top.join("main"), top.join("main/trees/a"), top.join("fake"));
        repository(&main);
        let entry = main.join(".git/worktrees/a");
        fs::create_dir_all(&entry).unwrap();
        for folder in [&tree, &fake] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join(".git"), format!("gitdir: {}\n", entry.display())).unwrap();
        }
        fs::write(entry.join("gitdir"), format!("{}\n", tree.join(".git").display())).unwrap();
        let project = Project::find(&tree, None).unwrap();
        assert_eq!((project.root, project.main), (tree, main));
        let project = Project::find(&fake, None).unwrap();
        assert_eq!((project.root, project.main), (fake.clone(), fake));
    }
}
