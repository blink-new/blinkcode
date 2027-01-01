//! The person's repository, as far as worktrees need it.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_config::{Config, git};

/// Settings with which a repository makes Git start a program or reach a server while files are
/// checked out or looked at.
const STARTS_PROGRAMS: &str = r"^(filter\..*\.(clean|smudge|process)|core\.(sshcommand|gitproxy|askpass)|credential\..*|remote\..*\.(uploadpack|vcs|promisor)|extensions\.partialclone)$";

/// A worktree with pointers in place of the large files would be of no use.
fn whole_files() -> (&'static str, &'static OsStr) {
    ("GIT_LFS_SKIP_SMUDGE", OsStr::new("0"))
}

#[derive(Debug, Clone)]
pub struct Repository {
    pub ours: Known,
    /// Where Git keeps what all worktrees share: `.git` of the main folder, or the bare repository.
    pub common: PathBuf,
    /// The root of the files we stand in. A bare repository has none.
    pub root: Option<PathBuf>,
    /// The main folder, when it has files.
    pub main: Option<PathBuf>,
    /// What the person set, and our runner sets otherwise for its other users.
    own: Vec<String>,
}

/// What the program knows from elsewhere.
#[derive(Debug, Clone)]
pub struct Known {
    /// Our notes about worktrees, in a folder that no command can reach.
    pub notes: PathBuf,
    /// The person said yes to this folder, so what its settings name may run.
    pub trusted: bool,
}

impl Known {
    pub fn of(config: &Config) -> Self {
        Self { notes: config.paths().data.join("worktrees"), trusted: config.trust().trusted }
    }
}

impl Repository {
    /// `None` when the folder belongs to no repository.
    pub fn find(cwd: &Path, ours: Known) -> Result<Option<Self>, String> {
        let ask = |args: &[&str]| run(cwd, &[&["rev-parse", "--path-format=absolute"], args].concat());
        let common = match ask(&["--git-common-dir"]) {
            // The same words for the same place, however somebody came here.
            Ok(common) => super::plain(Path::new(&common)).unwrap_or_else(|| common.into()),
            Err(why) if why.starts_with("Git is needed") => return Err(why),
            Err(why) if cwd.ancestors().any(|folder| folder.join(".git").exists()) => return Err(why),
            Err(_) => return Ok(None),
        };
        let root = ask(&["--show-toplevel"]).ok().map(PathBuf::from);
        let main = main_of(&common).or_else(|| {
            root.clone().filter(|_| ask(&["--git-dir"]).is_ok_and(|own| Path::new(&own) == common))
        });
        let own =
            ["core.autocrlf", "core.symlinks"].iter().filter_map(|name| own_setting(cwd, name)).collect();
        Ok(Some(Self { ours, common, root, main, own }))
    }

    /// Git in the repository itself, where no folder can be pulled away from under it.
    pub fn git(&self, args: &[&str]) -> Result<String, String> {
        self.git_in(&self.common, args)
    }

    pub fn git_in(&self, folder: &Path, args: &[&str]) -> Result<String, String> {
        run(folder, &self.with_own(args))
    }

    /// For what the remote has: a branch, a pull request, or the files that a partial clone left there.
    /// Only after [`Self::programs`] found nothing to ask about.
    pub fn git_online(&self, folder: &Path, args: &[&str]) -> Result<String, String> {
        git::run_online(folder, &self.with_own(args), &[whole_files()]).map(|printed| text(&printed))
    }

    fn with_own<'a>(&'a self, args: &[&'a str]) -> Vec<&'a str> {
        self.own.iter().flat_map(|setting| ["-c", setting]).chain(args.iter().copied()).collect()
    }

    /// The commit a name stands for.
    pub fn commit(&self, folder: &Path, name: &str) -> Option<String> {
        self.git_in(folder, &["rev-parse", "--verify", "-q", &format!("{name}^{{commit}}")]).ok()
    }

    pub fn has_branch(&self, branch: &str) -> bool {
        self.commit(&self.common, &format!("refs/heads/{branch}")).is_some()
    }

    /// Settings that came with the folder and would start a program of its choice, unless the
    /// person trusts it.
    pub fn programs(&self) -> Vec<String> {
        if self.ours.trusted {
            return Vec::new();
        }
        let found = self.git(&["config", "--show-scope", "--name-only", "--get-regexp", STARTS_PROGRAMS]);
        let found = found.unwrap_or_default();
        let ours = found.lines().filter_map(|line| line.split_once('\t'));
        ours.filter(|(scope, _)| matches!(*scope, "local" | "worktree"))
            .map(|(_, name)| name.into())
            .collect()
    }

    /// The folder in which the worktrees of this project live.
    pub fn home(&self, chosen: Option<&Path>) -> Result<PathBuf, String> {
        // The folder that gives the name: the main one, or that around a hidden bare repository.
        let named = match &self.main {
            Some(main) => main.clone(),
            None if is_hidden(&self.common) => {
                self.common.parent().map_or_else(|| self.common.clone(), Path::to_owned)
            }
            None => self.common.clone(),
        };
        let name =
            named.file_name().map_or_else(|| "project".into(), |name| name.to_string_lossy().into_owned());
        let name = name.trim_end_matches(".git").to_owned();
        // Beside a submodule would be inside the repository around it.
        let around = self.main.as_ref().and_then(|main| {
            run(main, &["rev-parse", "--path-format=absolute", "--show-superproject-working-tree"]).ok()
        });
        if let Some(around) = around.filter(|around| !around.is_empty())
            && let Some(around) = Self::find(Path::new(&around), self.ours.clone())?
        {
            return Ok(around.home(chosen)?.join(format!("{name}-worktrees")));
        }
        Ok(match chosen {
            Some(chosen) => chosen.join(name),
            None => named.with_file_name(format!("{name}-worktrees")),
        })
    }
}

/// Runs Git and gives what it printed, without the end of the line.
fn run(folder: &Path, args: &[&str]) -> Result<String, String> {
    let mut env: Vec<(&str, &OsStr)> = SECRET_VARIABLES.iter().map(|name| (*name, OsStr::new(""))).collect();
    env.push(whole_files());
    git::run(folder, args, &env, None).map(|printed| text(&printed))
}

fn text(printed: &[u8]) -> String {
    String::from_utf8_lossy(printed).trim_end_matches(['\n', '\r']).to_owned()
}

/// `name=value` as the files of the person have it. Our runner names its own on the command line,
/// and those come last in the list.
fn own_setting(cwd: &Path, name: &str) -> Option<String> {
    let all = run(cwd, &["config", "--show-origin", "--get-all", name]).ok()?;
    let mut from_files = all.lines().filter(|line| !line.starts_with("command line:"));
    from_files.next_back()?.split_once('\t').map(|(_, value)| format!("{name}={value}"))
}

/// The main folder as the repository itself knows it.
fn main_of(common: &Path) -> Option<PathBuf> {
    // A submodule's repository lies inside the one around it, and names its folder.
    if let Ok(named) = run(common, &["config", "--local", "--get", "core.worktree"]) {
        return std::fs::canonicalize(common.join(named)).ok();
    }
    // A bare repository can be called `.git` too, with nothing but worktrees beside it.
    let folder = common.parent().filter(|_| common.ends_with(".git"))?;
    (run(folder, &["rev-parse", "--is-inside-work-tree"]).as_deref() == Ok("true")).then(|| folder.into())
}

fn is_hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'))
}
