//! A worktree that we made: what we noted about it, who works in it, what would be lost with it,
//! and how it goes.

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use serde::{Deserialize, Serialize};

use super::repository::Repository;

/// Held by everybody who works in the worktree. The system lets go of it when they are killed. It
/// lies in the folder that Git keeps for the worktree, and goes with it.
const IN_USE: &str = "blinkcode.lock";
/// One at a time makes or removes a worktree of a repository.
const ONE_AT_A_TIME: &str = "blinkcode-worktrees.lock";
/// What a folder is called while it is deleted.
const GOING: &str = ".going-";

/// What we noted when we made it. A branch and a folder are deleted by what stands here, so it lies
/// where no command can write.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Note {
    /// Git's folder for the worktree, and the worktree. Both have to be as they were.
    pub entry: PathBuf,
    pub root: PathBuf,
    pub branch: String,
    /// The commits up to here came from another place, such as a pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched: Option<String>,
    /// Ignored files that we copied along, with their size and time.
    #[serde(default)]
    pub brought: BTreeMap<String, Print>,
    /// Folders that lead into the main one.
    #[serde(default)]
    pub linked: Vec<String>,
}

/// Size and time of a file. Another one means that somebody changed it.
type Print = (u64, u64);

#[derive(Debug, Clone)]
pub struct Ours {
    pub root: PathBuf,
    pub note: Note,
    /// Git's folder for this worktree.
    entry: PathBuf,
}

/// While it lives, nobody takes the folder away.
pub struct Held(File);

impl Drop for Held {
    /// Closing the file is not enough: a program that is just being started has a copy of it for a
    /// moment, and with it the lock.
    fn drop(&mut self) {
        self.0.unlock().ok();
    }
}

/// What would be lost with the folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Work {
    /// Changed and new files without a commit, also those that Git ignores.
    pub files: Vec<String>,
    /// Commits of its branch that are nowhere else.
    pub commits: usize,
    /// Commits on no branch at all.
    pub loose: usize,
    pub has_submodules: bool,
}

impl Ours {
    /// The worktree that this folder belongs to, if we made it.
    pub fn around(repository: &Repository, folder: &Path) -> Option<Self> {
        Self::all(repository).into_iter().find(|ours| folder.starts_with(&ours.root))
    }

    /// All that we made of this repository, by name.
    pub fn all(repository: &Repository) -> Vec<Self> {
        let entries = fs::read_dir(repository.common.join("worktrees")).into_iter().flatten().flatten();
        let mut all: Vec<Self> =
            entries.filter_map(|entry| Self::read(&repository.ours.notes, &entry.path())).collect();
        all.sort_by(|a, b| a.root.cmp(&b.root));
        all
    }

    /// Those whose removal was cut off after Git had forgotten them. Our note goes last, so it is
    /// still there and names the branch.
    fn unfinished(repository: &Repository) -> Vec<Self> {
        let here = repository.common.join("worktrees");
        let notes = fs::read_dir(&repository.ours.notes).into_iter().flatten().flatten();
        let notes =
            notes.filter_map(|file| serde_json::from_slice::<Note>(&fs::read(file.path()).ok()?).ok());
        let ours = notes.filter(|note| note.entry.parent() == Some(&here) && !note.entry.exists());
        ours.map(|note| Self { root: note.root.clone(), entry: note.entry.clone(), note }).collect()
    }

    fn read(notes: &Path, entry: &Path) -> Option<Self> {
        let note: Note = serde_json::from_slice(&fs::read(place_of(notes, entry)).ok()?).ok()?;
        let root = root_in(entry)?;
        // Somebody may have made another worktree in its place.
        let is_it = note.entry == entry && note.root == root && entry.join(IN_USE).is_file();
        is_it.then(|| Self { root, note, entry: entry.into() })
    }

    /// Writes our note for a worktree that Git just made.
    pub fn begin(repository: &Repository, root: &Path, mut note: Note) -> Result<Self, String> {
        let entries = fs::read_dir(repository.common.join("worktrees")).into_iter().flatten().flatten();
        let entry = entries.map(|entry| entry.path()).find(|entry| root_in(entry).as_deref() == Some(root));
        let entry = entry.ok_or("Git made no worktree.")?;
        (note.entry, note.root) = (entry.clone(), root.to_owned());
        let ours = Self { root: root.into(), note, entry };
        open(&ours.entry.join(IN_USE)).ok_or("Git's folder for the worktree can't be written.")?;
        ours.write(repository)?;
        Ok(ours)
    }

    pub fn write(&self, repository: &Repository) -> Result<(), String> {
        let path = place_of(&repository.ours.notes, &self.entry);
        let text = serde_json::to_vec(&self.note).map_err(|error| error.to_string())?;
        let folder = fs::create_dir_all(&repository.ours.notes);
        folder
            .and_then(|()| fs::write(&path, text))
            .map_err(|error| format!("{} can't be written: {error}", path.display()))
    }

    pub fn name(&self) -> String {
        self.root.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn is_gone(&self) -> bool {
        !self.root.exists()
    }

    /// The disk with all our worktrees may only be unplugged.
    pub fn may_come_back(&self) -> bool {
        self.root.parent().is_none_or(|home| !home.exists())
    }

    /// The person told Git to leave it alone.
    pub fn is_locked(&self) -> bool {
        self.entry.join("locked").exists()
    }

    /// Says that somebody works here, for as long as the answer lives.
    pub fn hold(&self) -> Option<Held> {
        let file = open(&self.entry.join(IN_USE))?;
        file.lock_shared().ok()?;
        Some(Held(file))
    }

    /// Whether nobody works here. What can't be found out counts as somebody.
    pub fn is_free(&self) -> bool {
        open(&self.entry.join(IN_USE)).is_some_and(|file| file.try_lock().is_ok())
    }

    /// Looks for everything that is only here.
    pub fn work(&self, repository: &Repository) -> Result<Work, String> {
        let programs = repository.programs();
        if !programs.is_empty() {
            let named = programs.join(", ");
            return Err(format!("looking at it would start what the repository's settings name ({named})"));
        }
        let here = |args: &[&str]| repository.git_in(&self.root, args);
        let status = here(&[
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ])?;
        let changed = status.split('\0').filter_map(|line| line.get(3..)).map(str::to_owned);
        let mut files: Vec<String> = changed.filter(|name| !self.note.linked.contains(name)).collect();
        let ignored = blinkcode_swarm::ignored_work(&self.root, |args| here(args).map(String::into_bytes))?;
        let is_new = |name: &String| self.note.brought.get(name) != print(&self.root.join(name)).as_ref();
        files.extend(self.unseen(repository)?);
        files.extend(ignored.into_iter().filter(|name| !self.note.linked.contains(name) && is_new(name)));
        let is_loose = here(&["symbolic-ref", "-q", "HEAD"]).is_err();
        let loose = if is_loose { self.only_on(repository, "HEAD")? } else { 0 };
        let commits = self.commits(repository)?;
        Ok(Work { files, commits, loose, has_submodules: self.entry.join("modules").exists() })
    }

    /// Files that Git was told not to look at (`--assume-unchanged`, `--skip-worktree`) and that
    /// are not as it has them. `git status` keeps quiet about them.
    fn unseen(&self, repository: &Repository) -> Result<Vec<String>, String> {
        let all = repository.git_in(&self.root, &["ls-files", "-v", "-s", "-z"])?;
        let is_there = |name: &str| self.root.join(name).symlink_metadata().is_ok();
        // `h 100644 <id> 0<tab>name`. A small letter or an `S` is such a file.
        let marked =
            all.split('\0').filter(|line| line.starts_with(|c: char| c.is_ascii_lowercase() || c == 'S'));
        let marked = marked.filter_map(|line| {
            let (about, name) = line.split_once('\t')?;
            Some((about.split(' ').nth(2)?, name)).filter(|(_, name)| is_there(name))
        });
        let marked: Vec<(&str, &str)> = marked.collect();
        let mut differ = Vec::new();
        for some in marked.chunks(100) {
            let names: Vec<&str> = some.iter().map(|(_, name)| *name).collect();
            let now = repository.git_in(&self.root, &[&["hash-object", "--"], &names[..]].concat())?;
            let changed = some.iter().zip(now.lines()).filter(|((id, _), now)| id != now);
            differ.extend(changed.map(|((_, name), _)| (*name).to_owned()));
        }
        Ok(differ)
    }

    /// The commits of its branch that are nowhere else.
    pub fn commits(&self, repository: &Repository) -> Result<usize, String> {
        let branch = &self.note.branch;
        if repository.has_branch(branch) {
            self.only_on(repository, &format!("refs/heads/{branch}"))
        } else {
            Ok(0)
        }
    }

    /// Commits that go away with `tip` and this worktree's branch.
    fn only_on(&self, repository: &Repository, tip: &str) -> Result<usize, String> {
        let folder = if self.is_gone() { &repository.common } else { &self.root };
        let fetched = self.note.fetched.as_ref().map(|commit| format!("^{commit}"));
        let others = format!("--exclude={}", self.note.branch);
        let mut args = vec!["rev-list", "--count", tip];
        args.extend(fetched.as_deref());
        args.extend(["--not", &others, "--branches", "--tags", "--remotes"]);
        let count = repository.git_in(folder, &args)?;
        count.parse().map_err(|_| "Git gave a count that is no number.".to_owned())
    }

    /// Takes the folder away, and its branch when `with_branch`. The caller has made sure that
    /// nobody works here and that nothing is lost without a yes.
    pub fn remove(&self, repository: &Repository, with_branch: bool) -> Result<(), String> {
        let going = self.root.with_file_name(format!("{GOING}{}-{}", self.name(), std::process::id()));
        if !self.is_gone() {
            // Moved as a whole first, so there is never half a folder that Git still knows.
            fs::rename(&self.root, &going)
                .map_err(|error| format!("{} is in use: {error}", self.root.display()))?;
        }
        let root = self.root.to_string_lossy();
        repository.git(&["worktree", "remove", "--force", &root])?;
        if with_branch && repository.has_branch(&self.note.branch) {
            repository.git(&["branch", "-q", "-D", &self.note.branch])?;
        }
        // Last of what we know, so that the next start can finish what a kill cuts off here.
        fs::remove_file(place_of(&repository.ours.notes, &self.entry)).ok();
        // Links are removed and never followed. What is left is swept up later.
        fs::remove_dir_all(&going).ok();
        // Only when it is empty.
        self.root.parent().map(fs::remove_dir);
        Ok(())
    }
}

impl Work {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    pub fn in_words(&self) -> String {
        let count = |n: usize, one: &str, more: &str| match n {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {more}")),
        };
        let parts = [
            count(self.files.len(), "file without a commit", "files without a commit"),
            count(self.commits, "commit that is nowhere else", "commits that are nowhere else"),
            count(self.loose, "commit on no branch", "commits on no branch"),
            self.has_submodules.then(|| "submodules of its own".into()),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}

/// Waits until nobody else makes or removes a worktree of this repository.
pub fn one_at_a_time(repository: &Repository) -> Result<Held, String> {
    let path = repository.common.join(ONE_AT_A_TIME);
    let file = open(&path).ok_or_else(|| format!("{} can't be written.", path.display()))?;
    file.lock().map_err(|error| format!("{} can't be locked: {error}", path.display()))?;
    Ok(Held(file))
}

/// Removes what other sessions left behind when they were killed: worktrees without any change,
/// and folders that were being deleted. Goes on to the next when something is in the way.
pub fn sweep(repository: &Repository) {
    for ours in Ours::all(repository) {
        let Some(_turn) = try_one_at_a_time(repository) else { return };
        if !ours.is_free() || ours.is_locked() || ours.is_gone() && ours.may_come_back() {
            continue;
        }
        let has_nothing = if ours.is_gone() {
            ours.commits(repository).is_ok_and(|commits| commits == 0)
        } else {
            ours.work(repository).is_ok_and(|work| work.is_none())
        };
        if has_nothing {
            // The next start tries again.
            ours.remove(repository, true).ok();
        }
    }
    for ours in Ours::unfinished(repository) {
        let Some(_turn) = try_one_at_a_time(repository) else { return };
        if ours.entry.exists() {
            continue;
        }
        let branch = &ours.note.branch;
        let has_nothing = ours.commits(repository).is_ok_and(|commits| commits == 0);
        if has_nothing
            && repository.has_branch(branch)
            && repository.git(&["branch", "-q", "-D", branch]).is_err()
        {
            continue;
        }
        fs::remove_file(place_of(&repository.ours.notes, &ours.entry)).ok();
    }
}

/// Deletes folders whose removal was cut off. The person had said yes, or nothing was in them.
pub fn sweep_folder(home: &Path) {
    for entry in fs::read_dir(home).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(GOING) {
            fs::remove_dir_all(entry.path()).ok();
        }
    }
}

fn try_one_at_a_time(repository: &Repository) -> Option<Held> {
    let file = open(&repository.common.join(ONE_AT_A_TIME))?;
    file.try_lock().is_ok().then_some(Held(file))
}

pub fn print(file: &Path) -> Option<Print> {
    let about = fs::symlink_metadata(file).ok()?;
    let time = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((about.len(), u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)))
}

/// The file of our note about a worktree: its name for whoever looks, and its place, because two
/// repositories have worktrees of the same name.
fn place_of(notes: &Path, entry: &Path) -> PathBuf {
    let name = entry.file_name().unwrap_or_default().to_string_lossy();
    let place = entry.to_string_lossy();
    // FNV-1a. It only has to spread; what stands in the file says whether it is the right one.
    let hash = place
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    notes.join(format!("{name}-{hash:016x}.json"))
}

/// Where the worktree of an entry is. Git writes the path of its `.git` file, new versions also as
/// a relative one.
fn root_in(entry: &Path) -> Option<PathBuf> {
    let file = fs::read_to_string(entry.join("gitdir")).ok()?;
    let root = entry.join(file.trim()).parent()?.to_owned();
    // A folder that is gone has only the name that Git knows.
    Some(super::plain(&root).unwrap_or(root))
}

fn open(path: &Path) -> Option<File> {
    OpenOptions::new().create(true).truncate(false).write(true).open(path).ok()
}
