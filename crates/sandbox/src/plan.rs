//! What a command may do with which place, worked out once for every system.

use std::{
    cell::RefCell,
    collections::HashMap,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
};

use crate::private;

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
    ".config/fish",
    ".config/git",
    ".config/systemd",
    ".local/share/blinkcode",
    #[cfg(target_os = "macos")]
    "Library/LaunchAgents",
];

/// Each of those with the folder it lies in, also where a variable has moved some of them.
pub fn at_home() -> Vec<(PathBuf, &'static str)> {
    let homes = private::homes();
    let mut all: Vec<_> =
        homes.iter().flat_map(|home| PROTECTED_AT_HOME.iter().map(|place| (home.clone(), *place))).collect();
    // Zsh looks for its own files in another folder than the home folder when it is told to.
    for (variable, usual, name) in
        [("XDG_CONFIG_HOME", ".config/", ""), ("XDG_DATA_HOME", ".local/share/", ""), ("ZDOTDIR", "", ".z")]
    {
        if let Some(folder) = private::folder(variable) {
            let places = PROTECTED_AT_HOME.iter().filter_map(|place| place.strip_prefix(usual));
            let places = places.filter(|place| place.starts_with(name));
            all.extend(places.map(|place| (folder.clone(), place)));
        }
    }
    all
}

/// What stands in the place of something that doesn't exist, where a system needs that to keep it
/// from being made. It means nothing to the programs that look there, inside or outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(target_os = "macos", allow(dead_code, reason = "Seatbelt goes by names"))]
pub enum Filler {
    /// Git leaves empty folders out.
    Folder,
    File(&'static str),
}

/// Git reads these in the folder of a repository and runs what the settings in them say, or
/// follows them to the settings of another folder. A missing one is as good as what is given
/// here: a repository whose common part is in itself, and no settings.
const GIT: &[(&str, Filler, Yes)] = &[
    ("config", Filler::File(""), Yes::Opens),
    ("config.worktree", Filler::File(""), Yes::ChangesNothing),
    ("commondir", Filler::File(".\n"), Yes::ChangesNothing),
    ("hooks", Filler::Folder, Yes::Opens),
];

/// Our own settings, in the folder for them. Who changes them changes what may run.
const SETTINGS: &str = "settings.json";
/// As good as none.
const NO_SETTINGS: &str = "{}\n";

/// Whether the caller can open a protected place by naming it. What decides where Git finds its
/// settings can't be opened: who changes that needs no other place any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Yes {
    Opens,
    ChangesNothing,
}

#[derive(Debug, Default)]
pub struct Plan {
    /// By their real paths, the outer before the inner, so that the more exact path counts.
    pub rules: Vec<(PathBuf, Rule)>,
    /// Protected places that don't exist. The command must not make them.
    pub missing: Vec<(PathBuf, Filler)>,
    /// Places in those, or in protected ones that exist, which the caller opened and which don't
    /// exist yet. The command may make these.
    pub opened: Vec<(PathBuf, Filler)>,
    /// The folders around them that don't exist yet either, the outer before the inner. The
    /// command may make them, and nothing else in them.
    pub around: Vec<PathBuf>,
}

pub struct Wanted<'a> {
    pub cwd: &'a Path,
    pub writable: &'a [PathBuf],
    /// Beats those, also where one of them names a place inside.
    pub read_only: &'a [PathBuf],
    pub hidden: &'a [PathBuf],
    /// Readable, though they lie in a hidden folder.
    pub shown: &'a [PathBuf],
    /// Writable, and nobody's project.
    pub ours: &'a [PathBuf],
    /// What [`at_home`] gives.
    pub at_home: &'a [(PathBuf, &'static str)],
    /// Folders of ours with what the sandbox relies on. They are protected as wholes, and naming
    /// one opens nothing.
    pub kept: &'a [PathBuf],
    /// Whether something is only ours, put there to keep a missing place from being made.
    pub is_placeholder: &'a dyn Fn(&Path) -> bool,
}

impl Plan {
    pub fn new(wanted: &Wanted<'_>) -> Result<Self, String> {
        let mut plan = Self::default();
        let known = RefCell::default();
        let absolute = |path: &PathBuf| real_among(&known, &wanted.cwd.join(path));
        let cwd = real(wanted.cwd);
        // By its name, and where that leads.
        let by_name = |path: &PathBuf| match (path.parent(), path.file_name()) {
            (Some(folder), Some(name)) => real(&wanted.cwd.join(folder)).join(name),
            _ => absolute(path),
        };
        let fixed: Vec<_> =
            wanted.read_only.iter().flat_map(|path| [by_name(path), absolute(path)]).collect();
        let is_fixed = |path: &Path| fixed.iter().any(|place| path.starts_with(place));
        // What isn't there can't be written to. The command says so itself when it tries.
        let named = wanted.writable.iter().map(|path| (absolute(path), kind(path)));
        let named: Vec<_> = named.filter(|(path, _)| !is_fixed(path)).collect();
        let roots: Vec<_> = named.iter().map(|(path, _)| path.clone()).filter(|root| root.exists()).collect();
        plan.rules.extend(roots.iter().map(|root| (root.clone(), Rule::Writable)));
        plan.rules.extend(wanted.ours.iter().map(|folder| (real(folder), Rule::Writable)));
        plan.rules.extend(wanted.shown.iter().map(|place| (absolute(place), Rule::ReadOnly)));
        plan.rules.extend(wanted.hidden.iter().map(|place| (absolute(place), Rule::Hidden)));
        plan.sort();

        let mut guard = Guard {
            wanted,
            asked: &plan,
            named: &named,
            found: Self::default(),
            closed: vec![],
            strict: true,
        };
        for root in roots.iter().filter(|root| root.is_dir()) {
            // The temporary folder isn't a project, unless the work happens right there.
            guard.strict = !is_temporary(root) || *root == cwd;
            guard.project(root)?;
        }
        guard.strict = true;
        guard.homes(&roots, &cwd)?;
        for place in &fixed {
            guard.inside(&roots, place, Filler::Folder, Yes::ChangesNothing)?;
        }
        let Guard { found, closed, .. } = guard;
        plan.rules.retain(|(path, rule)| *rule != Rule::Writable || !closed.contains(path));
        // The part of a repository that belongs to a worktree is opened without being named.
        let holds = |(path, rule): &(PathBuf, Rule)| *rule != Rule::Writable || !is_fixed(path);
        plan.rules.extend(found.rules.into_iter().filter(holds));
        plan.missing = found.missing;
        plan.opened = found.opened;
        plan.around = found.around;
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
        self.opened.sort();
        self.opened.dedup();
        self.around.sort();
        self.around.dedup();
    }

    /// Every folder around a protected or a hidden place stays where it is. Somewhere else, the
    /// next command would find it without its rule.
    fn pin(&mut self) {
        let paths = |wanted: fn(Rule) -> bool| {
            self.rules.iter().filter(move |(_, rule)| wanted(*rule)).map(|(path, _)| path)
        };
        let writable: Vec<_> = paths(|rule| rule == Rule::Writable).collect();
        let around: Vec<_> = paths(|rule| matches!(rule, Rule::ReadOnly | Rule::Hidden))
            .chain(self.missing.iter().map(|(path, _)| path))
            .flat_map(|place| place.ancestors().skip(1))
            // Few of the places to hide lie in a writable folder, and asking for the rule is slow.
            .filter(|folder| writable.iter().any(|root| folder.starts_with(root)))
            .filter(|folder| matches!(self.rule(folder), Some(Rule::Writable | Rule::Pinned)))
            .filter(|folder| folder.is_dir())
            .map(|folder| (folder.to_owned(), Rule::Pinned))
            .collect();
        self.rules.extend(around);
        self.sort();
    }
}

struct Guard<'a> {
    wanted: &'a Wanted<'a>,
    /// What the caller wants. Only that can open a hidden folder: something protected in it
    /// stays hidden, however exact its path is.
    asked: &'a Plan,
    /// What the caller wants to be writable, and what to make of each that doesn't exist.
    named: &'a [(PathBuf, Filler)],
    found: Plan,
    /// Named places whose rule doesn't count: they stay closed, or are open without it.
    closed: Vec<PathBuf>,
    /// Whether a place that is missing or a link matters here.
    strict: bool,
}

impl Guard<'_> {
    fn project(&mut self, root: &Path) -> Result<(), String> {
        for place in PROTECTED {
            self.place(root, Path::new(place), Filler::Folder, Yes::Opens)?;
        }
        let git = root.join(".git");
        if git.is_dir() && !git.is_symlink() && !(self.wanted.is_placeholder)(&git) {
            self.git(&git)?;
        } else {
            // Without a repository there is nothing to protect in it, so there can't be one. In
            // a worktree it is a file that says where the repository is.
            self.place(root, Path::new(".git"), Filler::Folder, Yes::ChangesNothing)?;
        }
        if let Some((_, entry)) = crate::repository::entry_of(root)
            && self.asked.rule(&entry) == Some(Rule::Writable)
        {
            // The part of the repository that belongs to this worktree.
            self.found.rules.push((entry.clone(), Rule::Writable));
            self.each(&entry, GIT)?;
            self.place(&entry, Path::new("gitdir"), Filler::File(""), Yes::ChangesNothing)?;
        }
        if is_git_folder(root) { self.git(root) } else { Ok(()) }
    }

    fn git(&mut self, folder: &Path) -> Result<(), String> {
        self.each(folder, GIT)?;
        // Each submodule and each worktree has settings of its own, and commands for this
        // project have no business there.
        for others in ["modules", "worktrees"] {
            let place = folder.join(others);
            if place.exists() {
                self.place(folder, Path::new(others), Filler::Folder, Yes::ChangesNothing)?;
            } else {
                self.close(&place);
            }
        }
        Ok(())
    }

    /// Each place that lies in a writable folder.
    fn homes(&mut self, roots: &[PathBuf], cwd: &Path) -> Result<(), String> {
        let known = RefCell::default();
        let mut places = Vec::new();
        for (folder, place) in self.wanted.at_home {
            // By its name, and where that leads.
            places.extend([real_among(&known, folder).join(place), folder.join(place)]);
        }
        places.extend(places.clone().iter().map(|place| real_among(&known, place)));
        places.sort();
        places.dedup();
        for place in places {
            // A folder that is itself such a place was opened on purpose.
            self.inside(roots, &place, Filler::Folder, Yes::Opens)?;
        }
        for folder in self.wanted.kept {
            let folder = real_among(&known, folder);
            if cwd.starts_with(&folder) {
                // Someone works in it, or in a project below. That has to stay possible.
                self.inside(roots, &folder.join(SETTINGS), Filler::File(NO_SETTINGS), Yes::ChangesNothing)?;
            } else {
                self.close(&folder);
                self.inside(roots, &folder, Filler::Folder, Yes::ChangesNothing)?;
            }
        }
        Ok(())
    }

    /// Protects a place if it lies in a writable folder.
    fn inside(&mut self, roots: &[PathBuf], path: &Path, filler: Filler, yes: Yes) -> Result<(), String> {
        let inside = roots.iter().filter_map(|root| Some((root, path.strip_prefix(root).ok()?)));
        let inside = inside.filter(|(_, rest)| !rest.as_os_str().is_empty());
        match inside.max_by_key(|(root, _)| root.components().count()) {
            Some((root, rest)) => self.place(root, rest, filler, yes),
            None => Ok(()),
        }
    }

    fn each(&mut self, base: &Path, places: &[(&str, Filler, Yes)]) -> Result<(), String> {
        places.iter().try_for_each(|(place, filler, yes)| self.place(base, Path::new(place), *filler, *yes))
    }

    fn close(&mut self, place: &Path) {
        let inside = self.named.iter().filter(|(named, _)| named.starts_with(place));
        self.closed.extend(inside.map(|(named, _)| named.clone()));
    }

    /// Lets the caller open this place, or some in it. `true` when nothing is left to protect.
    fn open(&mut self, place: &Path, yes: Yes) -> bool {
        if yes == Yes::ChangesNothing {
            self.close(place);
            return false;
        }
        let mut is_open = false;
        for (named, filler) in self.named.iter().filter(|(named, _)| named.starts_with(place)) {
            // Hidden wins, also when what was named is the more exact path.
            if self.is_hidden(named) {
                self.closed.push(named.clone());
            } else if named == place {
                is_open = true;
                // In a writable folder it needs no rule of its own. On Linux that would be a mount,
                // and a program that replaces the file, as Git does, can't replace a mount.
                if place.parent().is_some_and(|folder| self.rule(folder) == Some(Rule::Writable)) {
                    self.closed.push(named.clone());
                }
            } else if self.is_missing(named) {
                self.found.opened.push((named.clone(), *filler));
                let around = named.ancestors().skip(1).take_while(|folder| self.is_missing(folder));
                let around: Vec<_> = around.map(Path::to_owned).collect();
                self.found.around.extend(around);
            }
        }
        is_open
    }

    /// What counts for a place without the ones that stay closed.
    fn rule(&self, place: &Path) -> Option<Rule> {
        let counts = |(path, rule): &&(PathBuf, Rule)| {
            place.starts_with(path) && (*rule != Rule::Writable || !self.closed.contains(path))
        };
        self.asked.rules.iter().rev().find(counts).map(|(_, rule)| *rule)
    }

    fn is_hidden(&self, path: &Path) -> bool {
        self.wanted.hidden.iter().any(|hidden| path.starts_with(real(&self.wanted.cwd.join(hidden))))
    }

    fn is_missing(&self, path: &Path) -> bool {
        path.symlink_metadata().is_err() || (self.wanted.is_placeholder)(path)
    }

    /// Walks to the place without following links, since a link inside a writable folder can be
    /// replaced by something else.
    fn place(&mut self, base: &Path, place: &Path, filler: Filler, yes: Yes) -> Result<(), String> {
        if self.open(&base.join(place), yes) {
            return Ok(());
        }
        let mut path = base.to_owned();
        for part in place {
            path.push(part);
            if self.rule(&path) == Some(Rule::Hidden) {
                return Ok(());
            }
            let is_last = path == base.join(place);
            // Of a longer path the first part that is missing can't be made.
            let filler = if is_last { filler } else { Filler::Folder };
            let Ok(about) = path.symlink_metadata() else {
                return self.missing(path, filler);
            };
            if about.is_symlink() {
                return self.link(path);
            }
            if (self.wanted.is_placeholder)(&path) {
                return self.missing(path, filler);
            }
        }
        self.found.rules.push((path, Rule::ReadOnly));
        Ok(())
    }

    fn missing(&mut self, path: PathBuf, filler: Filler) -> Result<(), String> {
        if self.strict {
            self.found.missing.push((path, filler));
        }
        Ok(())
    }

    fn link(&mut self, path: PathBuf) -> Result<(), String> {
        // Seatbelt goes by names, so there a link can be kept as it is. A mount can't cover one.
        if cfg!(target_os = "macos") {
            let target = real(&path);
            if self.rule(&target) != Some(Rule::Hidden) {
                self.found.rules.push((target, Rule::ReadOnly));
            }
            self.found.rules.push((path, Rule::ReadOnly));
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

/// What a place is to be that doesn't exist yet: a folder when it is written as one, `skills/`.
fn kind(path: &Path) -> Filler {
    if path.as_os_str().as_bytes().ends_with(b"/") { Filler::Folder } else { Filler::File("") }
}

fn is_git_folder(folder: &Path) -> bool {
    folder.join("HEAD").is_file() && folder.join("objects").is_dir() && folder.join("refs").is_dir()
}

fn is_temporary(folder: &Path) -> bool {
    [std::env::temp_dir(), "/tmp".into(), "/var/tmp".into()].iter().any(|known| real(known) == folder)
}

/// Folders that were looked up before, by their names.
type Known = RefCell<HashMap<PathBuf, PathBuf>>;

/// The same as [`real`], for many paths in the same few folders. Most of the places to hide
/// don't exist, and looking up all of their folders each time took longer than anything else.
fn real_among(known: &Known, path: &Path) -> PathBuf {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return real(path) };
    match path.symlink_metadata() {
        Ok(about) if about.is_symlink() => return real(path),
        _ => {}
    }
    if let Some(found) = known.borrow().get(folder) {
        return found.join(name);
    }
    let found = real(folder);
    known.borrow_mut().insert(folder.to_owned(), found.clone());
    found.join(name)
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
            read_only: &[],
            hidden: &at(hidden),
            shown: &[],
            ours: &[],
            at_home: &[],
            kept: &[],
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
            read_only: &[],
            hidden: &[root.join("d")],
            shown: &[],
            ours: &[],
            at_home: &[],
            kept: &[],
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
        let missing = |place: &str| plan.missing.iter().any(|(path, _)| *path == root.join(place));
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

    /// What is protected in a hidden folder must not bring it back.
    #[test]
    fn only_the_caller_opens_a_hidden_folder() {
        let (_keep, root) = folder(&["p/.git/hooks", "p/.git/modules", "p/.claude"]);
        fs::write(root.join("p/.git/config"), "").unwrap();
        let hidden = plan(&root, &["p"], &["p/.git"]).unwrap();
        for place in ["p/.git/config", "p/.git/hooks", "p/.git/modules", "p/.git/x"] {
            assert_eq!(hidden.rule(&root.join(place)), Some(Rule::Hidden), "{place}");
        }
        assert!(!hidden.missing.iter().any(|(path, _)| path.starts_with(root.join("p/.git"))));
        assert_eq!(hidden.rule(&root.join("p/.claude")), Some(Rule::ReadOnly));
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
        let known = RefCell::default();
        for path in ["link/x/y", "link/x/z", "link", "a", "a/../link/x", "none/x", "."] {
            let path = root.join(path);
            assert_eq!(real_among(&known, &path), real(&path), "{}", path.display());
        }
        assert_eq!(real(Path::new("/")), Path::new("/"));
    }
}
