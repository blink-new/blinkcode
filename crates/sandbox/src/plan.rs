//! What a command may do with which place, worked out once for every system.

use std::path::{Component, Path, PathBuf};

/// In order of strength: of two rules for the same place the later one counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    Writable,
    /// Writable, but the folder itself stays where it is. Moving it away would take what is
    /// protected inside it along, and a new one could be put in its place.
    Pinned,
    ReadOnly,
    /// Not even readable.
    Hidden,
}

/// Read by programs that then run what it says, or by us to learn what may run.
const PROTECTED: &[&str] = &[".blinkcode", ".claude", ".agents", ".vscode", ".mcp.json"];

/// The same in the home folder, for a session that may write there.
const PROTECTED_AT_HOME: &[&str] = &[
    ".bash_login",
    ".bash_logout",
    ".bash_profile",
    ".bashrc",
    ".profile",
    ".zlogin",
    ".zlogout",
    ".zprofile",
    ".zshenv",
    ".zshrc",
    ".gitconfig",
    ".config/autostart",
    ".config/blinkcode",
    ".config/fish",
    ".config/git",
    ".config/systemd",
    ".local/share/blinkcode",
    #[cfg(target_os = "macos")]
    "Library/LaunchAgents",
];

/// Submodules of submodules are rare, and a folder of thousands must not hold up a command.
const DEEPEST_MODULE: usize = 4;
const MOST_MODULES: usize = 200;

#[derive(Debug, Default)]
pub struct Plan {
    /// By their real paths, the outer before the inner, so that the more exact path counts.
    pub rules: Vec<(PathBuf, Rule)>,
    /// Protected places that don't exist. The command must not make them.
    pub missing: Vec<PathBuf>,
}

pub struct Wanted<'a> {
    pub cwd: &'a Path,
    pub writable: &'a [PathBuf],
    pub hidden: &'a [PathBuf],
    /// Writable, and nobody's project.
    pub ours: &'a [PathBuf],
    pub home: Option<&'a Path>,
    /// Whether an empty folder is only ours, put there to keep a missing place from being made.
    pub is_placeholder: &'a dyn Fn(&Path) -> bool,
}

impl Plan {
    pub fn new(wanted: &Wanted<'_>) -> Result<Self, String> {
        let mut plan = Self::default();
        let absolute = |path: &PathBuf| real(&wanted.cwd.join(path));
        let cwd = real(wanted.cwd);
        // What isn't there can't be written to. The command says so itself when it tries.
        let roots: Vec<_> = wanted.writable.iter().map(absolute).filter(|root| root.exists()).collect();
        plan.rules.extend(roots.iter().map(|root| (root.clone(), Rule::Writable)));
        plan.rules.extend(wanted.ours.iter().map(|folder| (real(folder), Rule::Writable)));
        plan.rules.extend(wanted.hidden.iter().map(|place| (absolute(place), Rule::Hidden)));
        plan.sort();

        let mut guard = Guard { wanted, plan: &mut plan, strict: true };
        for root in roots.iter().filter(|root| root.is_dir()) {
            // The temporary folder isn't a project, unless the work happens right there.
            guard.strict = !is_temporary(root) || *root == cwd;
            guard.project(root)?;
        }
        if let Some(home) =
            wanted.home.map(real).filter(|home| roots.iter().any(|root| home.starts_with(root)))
        {
            guard.strict = true;
            guard.each(&home, PROTECTED_AT_HOME)?;
        }
        plan.sort();
        plan.pin();
        Ok(plan)
    }

    /// The rule that counts for a place: that of the nearest folder around it.
    pub fn rule(&self, place: &Path) -> Option<Rule> {
        self.rules.iter().rev().find(|(path, _)| place.starts_with(path)).map(|(_, rule)| *rule)
    }

    fn sort(&mut self) {
        self.rules.sort_by(|a, b| {
            (a.0.components().count(), &a.0, a.1).cmp(&(b.0.components().count(), &b.0, b.1))
        });
        self.rules.dedup_by(|later, earlier| {
            let same = later.0 == earlier.0;
            if same {
                earlier.1 = later.1;
            }
            same
        });
        self.missing.sort();
        self.missing.dedup();
    }

    /// Every folder around a protected place stays where it is.
    fn pin(&mut self) {
        let protected = self.rules.iter().filter(|(_, rule)| *rule == Rule::ReadOnly).map(|(path, _)| path);
        let around: Vec<_> = protected
            .chain(&self.missing)
            .flat_map(|place| place.ancestors().skip(1))
            .filter(|folder| matches!(self.rule(folder), Some(Rule::Writable | Rule::Pinned)))
            .map(|folder| (folder.to_owned(), Rule::Pinned))
            .collect();
        self.rules.extend(around);
        self.sort();
    }
}

struct Guard<'a> {
    wanted: &'a Wanted<'a>,
    plan: &'a mut Plan,
    /// Whether a place that is missing or a link matters here.
    strict: bool,
}

impl Guard<'_> {
    fn project(&mut self, root: &Path) -> Result<(), String> {
        self.each(root, PROTECTED)?;
        let git = root.join(".git");
        if git.is_dir() && !git.is_symlink() && !(self.wanted.is_placeholder)(&git) {
            self.git(&git, 0)?;
        } else {
            // Without a repository there is nothing to protect in it, so there can't be one. In
            // a worktree it is a file that says where the repository is.
            self.place(root, Path::new(".git"))?;
        }
        if is_git_folder(root) { self.git(root, 0) } else { Ok(()) }
    }

    /// Git runs what these two say.
    fn git(&mut self, folder: &Path, depth: usize) -> Result<(), String> {
        self.each(folder, &["config", "hooks"])?;
        if folder.join("config.worktree").exists() {
            self.each(folder, &["config.worktree"])?;
        }
        self.modules(&folder.join("modules"), depth)
    }

    /// A submodule called `libs/a` is a repository in `modules/libs/a`.
    fn modules(&mut self, folder: &Path, depth: usize) -> Result<(), String> {
        let Ok(entries) = std::fs::read_dir(folder) else { return Ok(()) };
        for entry in entries.flatten().take(MOST_MODULES) {
            let module = entry.path();
            if depth >= DEEPEST_MODULE || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            if is_git_folder(&module) {
                self.git(&module, depth + 1)?;
            } else {
                self.modules(&module, depth + 1)?;
            }
        }
        Ok(())
    }

    fn each(&mut self, base: &Path, places: &[&str]) -> Result<(), String> {
        places.iter().try_for_each(|place| self.place(base, Path::new(place)))
    }

    /// Walks to the place without following links, since a link inside a writable folder can be
    /// replaced by something else.
    fn place(&mut self, base: &Path, place: &Path) -> Result<(), String> {
        let mut path = base.to_owned();
        for part in place {
            path.push(part);
            let Ok(about) = path.symlink_metadata() else {
                return self.missing(path);
            };
            if about.is_symlink() {
                return self.link(path);
            }
            if about.is_dir() && (self.wanted.is_placeholder)(&path) {
                return self.missing(path);
            }
        }
        self.plan.rules.push((path, Rule::ReadOnly));
        Ok(())
    }

    fn missing(&mut self, path: PathBuf) -> Result<(), String> {
        if self.strict {
            self.plan.missing.push(path);
        }
        Ok(())
    }

    fn link(&mut self, path: PathBuf) -> Result<(), String> {
        // Seatbelt goes by names, so there a link can be kept as it is. A mount can't cover one.
        if cfg!(target_os = "macos") {
            self.plan.rules.push((real(&path), Rule::ReadOnly));
            self.plan.rules.push((path, Rule::ReadOnly));
        } else if self.strict {
            return Err(format!(
                "{} is a symbolic link, which the sandbox can't keep a command from replacing. Put the \
                 folder or file itself there.",
                path.display()
            ));
        }
        Ok(())
    }
}

fn is_git_folder(folder: &Path) -> bool {
    folder.join("HEAD").is_file() && folder.join("objects").is_dir() && folder.join("refs").is_dir()
}

fn is_temporary(folder: &Path) -> bool {
    [std::env::temp_dir(), "/tmp".into(), "/var/tmp".into()].iter().any(|known| real(known) == folder)
}

/// The path without links and dots. Of a path that isn't there, as far as it is.
pub fn real(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    for known in path.ancestors() {
        if let Ok(mut real) = known.canonicalize() {
            real.extend(rest.iter().rev());
            return real;
        }
        match known.components().next_back() {
            Some(part @ (Component::Normal(_) | Component::ParentDir)) => rest.push(part.as_os_str()),
            _ => break,
        }
    }
    path.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn plan(root: &Path, writable: &[&str], hidden: &[&str]) -> Result<Plan, String> {
        let at = |names: &[&str]| names.iter().map(|name| root.join(name)).collect::<Vec<_>>();
        Plan::new(&Wanted {
            cwd: root,
            writable: &at(writable),
            hidden: &at(hidden),
            ours: &[],
            home: None,
            is_placeholder: &|_| false,
        })
    }

    fn folder(dirs: &[&str]) -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        dirs.iter().for_each(|dir| fs::create_dir_all(root.join(dir)).unwrap());
        (folder, root)
    }

    #[test]
    fn the_more_exact_path_counts() {
        let (_keep, root) = folder(&["a/b/c", "d"]);
        let plan = plan(&root, &["a", "a/b/c"], &["a/b", "d", "none"]).unwrap();
        let rule = |place: &str| plan.rule(&root.join(place));
        assert!(rule("a/x") <= Some(Rule::Pinned) && rule("a/x").is_some());
        assert_eq!(rule("a/b/x"), Some(Rule::Hidden));
        assert!(rule("a/b/c/x") <= Some(Rule::Pinned) && rule("a/b/c/x").is_some());
        assert_eq!(rule("d/x"), Some(Rule::Hidden));
        assert_eq!(rule("none"), Some(Rule::Hidden));
        assert_eq!(rule("other"), None);
        let both = super::Plan::new(&Wanted {
            cwd: &root,
            writable: &[root.join("d")],
            hidden: &[root.join("d")],
            ours: &[],
            home: None,
            is_placeholder: &|_| false,
        });
        assert_eq!(both.unwrap().rule(&root.join("d/x")), Some(Rule::Hidden), "a refusal wins a tie");
    }

    #[test]
    fn places_that_run_something_are_protected_there_or_not() {
        let (_keep, root) = folder(&["p/.git/hooks", "p/.claude", "q"]);
        fs::write(root.join("p/.git/config"), "").unwrap();
        let plan = plan(&root, &["p", "q"], &[]).unwrap();
        let rule = |place: &str| plan.rule(&root.join(place));
        for place in ["p/.git/config", "p/.git/hooks/pre-commit", "p/.claude/settings.json"] {
            assert_eq!(rule(place), Some(Rule::ReadOnly), "{place}");
        }
        assert_eq!(rule("p/.git"), Some(Rule::Pinned));
        assert_eq!(rule("p/.git/index"), Some(Rule::Pinned));
        let missing = |place: &str| plan.missing.contains(&root.join(place));
        assert!(missing("p/.mcp.json") && missing("p/.vscode") && missing("q/.git") && missing("q/.claude"));
        assert!(!missing("p/.claude") && !missing("p/.git"));
    }

    /// A folder between a writable one and a protected place must not become writable by being
    /// kept in its place.
    #[test]
    fn keeping_a_folder_in_place_opens_nothing() {
        let (_keep, root) = folder(&["p/.claude/worktrees/w"]);
        let plan = plan(&root, &["p", "p/.claude/worktrees/w"], &[]).unwrap();
        assert_eq!(plan.rule(&root.join("p/.claude/worktrees/x")), Some(Rule::ReadOnly));
        assert_eq!(plan.rule(&root.join("p/.claude/worktrees/w/x")), Some(Rule::Pinned));
    }

    #[test]
    fn repositories_inside_a_repository_are_protected_too() {
        let (_keep, root) = folder(&[".git/hooks"]);
        for module in ["a", "libs/b", "a/modules/c"] {
            let module = root.join(".git/modules").join(module);
            ["objects", "refs", "hooks"].iter().for_each(|dir| fs::create_dir_all(module.join(dir)).unwrap());
            fs::write(module.join("HEAD"), "").unwrap();
            fs::write(module.join("config"), "").unwrap();
        }
        let plan = plan(&root, &["."], &[]).unwrap();
        for module in ["a", "libs/b", "a/modules/c"] {
            let config = root.join(".git/modules").join(module).join("config");
            assert_eq!(plan.rule(&config), Some(Rule::ReadOnly), "{module}");
        }
    }

    #[test]
    fn a_link_in_the_place_of_a_protected_folder() {
        let (_keep, root) = folder(&["p", "elsewhere"]);
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("p/.claude")).unwrap();
        let plan = plan(&root, &["p"], &[]);
        if cfg!(target_os = "macos") {
            assert_eq!(plan.unwrap().rule(&root.join("elsewhere/x")), Some(Rule::ReadOnly));
        } else {
            assert!(plan.unwrap_err().contains(".claude is a symbolic link"));
        }
    }

    #[test]
    fn real_paths_of_things_that_are_not_there() {
        let (_keep, root) = folder(&["a"]);
        std::os::unix::fs::symlink(root.join("a"), root.join("link")).unwrap();
        assert_eq!(real(&root.join("link/x/y")), root.join("a/x/y"));
        assert_eq!(real(Path::new("/")), Path::new("/"));
    }
}
