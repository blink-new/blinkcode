//! Works out the facts: from the disk, from Git and from what the person wrote. It runs nothing
//! of the project, changes nothing and never asks the network. What it can't find out in time
//! stays out, and then nobody is told anything about it.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

use crate::{Does, File, Git, Host, Is, Made, Place, Remote, Said, Script};

/// Looking must not be noticed: one folder is counted this long at most, and so far.
const LONGEST_WALK: Duration = Duration::from_millis(60);
const MOST_FILES: u64 = 20_000;
const LONGEST_GIT: Duration = Duration::from_millis(400);
const LARGEST_SCRIPT: u64 = 256 * 1024;

/// What a session knows about its place.
#[derive(Debug, Clone)]
pub struct Look {
    pub project: PathBuf,
    pub home: Option<PathBuf>,
    /// The folders for temporary files, as they really are.
    pub temporary: Vec<PathBuf>,
    /// When the session began. What is older was there before it.
    pub began: SystemTime,
    /// The commit of that moment. The dates of commits are no use here: whoever commits writes them.
    pub head: Option<String>,
    /// The remotes of that moment.
    pub remotes: Vec<Remote>,
    /// Branches and tags of that moment.
    pub names: BTreeSet<String>,
}

impl Look {
    /// Called when the session begins, because only then can anybody see what was there before.
    pub fn new(project: impl Into<PathBuf>, home: Option<PathBuf>, temporary: Vec<PathBuf>) -> Self {
        let project = project.into();
        Self {
            head: git(&project, &["rev-parse", "--verify", "-q", "HEAD"]).map(|head| head.trim().to_owned()),
            remotes: remotes(&project),
            names: names(&project),
            began: SystemTime::now(),
            project,
            home,
            temporary,
        }
    }

    /// A file or folder that a call names. `saved`: how many files there this program can bring back.
    pub fn file(&self, path: &Path, does: Does, saved: impl Fn(&Path) -> usize) -> File {
        let place = self.place(path);
        let shown = path.display().to_string();
        let Ok(meta) = path.symlink_metadata() else {
            return File { path: shown, does, is: Is::Missing, place, ..File::default() };
        };
        let changes = does != Does::Reads;
        let (files, made) = if meta.is_dir() {
            let (files, made) = self.inside(path);
            (Some(files), made)
        } else {
            (None, self.made(&meta))
        };
        let status = if changes && place == Place::Project { self.git_status(path) } else { None };
        File {
            path: shown,
            does,
            is: if meta.is_dir() { Is::Folder } else { Is::File },
            place,
            files,
            made,
            undo: changes && files != Some(0) && saved(path) as u64 >= files.unwrap_or(1),
            unsaved: status.map_or(0, |(unsaved, _)| unsaved),
            ignored: status.is_some_and(|(_, ignored)| ignored),
            keys: false,
        }
    }

    fn place(&self, path: &Path) -> Place {
        if path.starts_with(&self.project) {
            Place::Project
        } else if self.temporary.iter().any(|folder| path.starts_with(folder)) {
            Place::Temporary
        } else if self.home.as_ref().is_some_and(|home| path.starts_with(home)) {
            Place::Home
        } else {
            Place::Elsewhere
        }
    }

    /// Whoever can't say when something was made says that it was there before.
    fn made(&self, meta: &std::fs::Metadata) -> Made {
        match meta.created() {
            Ok(created) if created >= self.began => Made::InSession,
            _ => Made::BeforeSession,
        }
    }

    /// How many files a folder has, and since when. A folder too large to look through was
    /// there before, as far as anybody can tell.
    fn inside(&self, folder: &Path) -> (u64, Made) {
        let (started, mut files, mut old, mut new) = (Instant::now(), 0, false, false);
        let mut open = vec![folder.to_owned()];
        while let Some(next) = open.pop() {
            let Ok(entries) = next.read_dir() else { continue };
            for entry in entries.flatten() {
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    open.push(entry.path());
                    continue;
                }
                files += 1;
                if self.made(&meta) == Made::InSession {
                    new = true
                } else {
                    old = true
                }
                if files >= MOST_FILES || started.elapsed() > LONGEST_WALK {
                    return (files, if new { Made::Both } else { Made::BeforeSession });
                }
            }
        }
        let made = match (old, new) {
            (true, true) => Made::Both,
            (true, false) => Made::BeforeSession,
            (false, true) => Made::InSession,
            (false, false) => folder.symlink_metadata().map_or(Made::BeforeSession, |meta| self.made(&meta)),
        };
        (files, made)
    }

    /// How many files here have changes that no commit holds, and whether Git ignores the place.
    fn git_status(&self, path: &Path) -> Option<(u64, bool)> {
        let path = path.to_str()?;
        let arguments = ["--porcelain=v1", "-z", "--ignored", "--untracked-files=all", "--", path];
        let status = git_status(&self.project, &arguments)?;
        let mut unsaved = 0;
        let mut ignored = false;
        for entry in status.split('\0').filter(|entry| entry.len() > 3) {
            if entry.starts_with("!!") { ignored = true } else { unsaved += 1 }
        }
        Some((unsaved, ignored && unsaved == 0))
    }

    /// A host, with who named it before the agent did. One in a paste may be somebody else's.
    pub fn host(&self, name: &str, person: &[Said], trusted: &[String]) -> Host {
        let bare = name.trim_end_matches('.').to_lowercase();
        let local = is_local(&bare);
        let says = |text: &String| names_host(&text.to_lowercase(), &bare);
        let by_remote =
            || self.remotes.iter().any(|remote| names_host(&remote.address.to_lowercase(), &bare));
        let project = if local {
            None
        } else if by_remote() {
            Some(".git/config".to_owned())
        } else {
            self.file_that_names(&bare)
        };
        let (person, trusted) = (person.iter().any(|said| says(&said.typed)), trusted.iter().any(says));
        Host { name: bare.clone(), local, person, trusted, project }
    }

    /// A file that named a host when the session began. What the agent wrote or committed since
    /// says nothing about the project.
    fn file_that_names(&self, host: &str) -> Option<String> {
        let commit = self.head.as_deref()?;
        let found = git(&self.project, &["grep", "-IF", "--max-count=20", "-e", host, commit])?;
        found.lines().find_map(|line| {
            let (file, text) = line.strip_prefix(commit)?.strip_prefix(':')?.split_once(':')?;
            names_host(&text.to_lowercase(), host).then(|| file.to_owned())
        })
    }

    /// The state of the repository, or `None` outside one.
    pub fn git(&self) -> Option<Git> {
        let status = git_status(&self.project, &["--porcelain=v1", "--branch"])?;
        let mut lines = status.lines();
        let head = lines.next()?.strip_prefix("## ")?;
        let branch = head.split("...").next()?.split(' ').next()?;
        let branch = (!head.starts_with("HEAD (no branch)") && !head.starts_with("No commits"))
            .then(|| branch.to_owned());
        let unpushed = git(&self.project, &["rev-list", "--count", "HEAD", "--not", "--remotes"]);
        let main = git(&self.project, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
            .and_then(|name| Some(name.trim().split_once('/')?.1.to_owned()))
            .or_else(|| {
                ["main", "master"].into_iter().find(|name| self.names.contains(*name)).map(str::to_owned)
            });
        let remotes = remotes(&self.project).into_iter().map(|remote| {
            let new =
                !self.remotes.iter().any(|old| old.name == remote.name && old.address == remote.address);
            Remote { new, ..remote }
        });
        Some(Git {
            branch,
            main,
            remotes: remotes.collect(),
            made: names(&self.project).difference(&self.names).cloned().collect(),
            unsaved: lines.count() as u64,
            unpushed: unpushed.and_then(|count| count.trim().parse().ok()),
        })
    }

    /// What a script says. `None` when there is none, or it is no text; then nobody can tell what
    /// runs, and whoever asked has to say so.
    pub fn script(&self, path: &Path) -> Option<Script> {
        let meta = path.metadata().ok().filter(|meta| meta.is_file() && meta.len() <= LARGEST_SCRIPT)?;
        let text = String::from_utf8(std::fs::read(path).ok()?).ok()?;
        let changed = meta.modified().is_ok_and(|modified| modified >= self.began);
        let made = match self.made(&meta) {
            Made::BeforeSession if changed => Made::Both,
            made => made,
        };
        let shown = path.strip_prefix(&self.project).unwrap_or(path);
        Some(Script { path: shown.display().to_string(), made, text })
    }
}

/// Whether a text names a host, and not only a longer name that ends or begins like it.
fn names_host(text: &str, host: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '-';
    !host.is_empty()
        && text.match_indices(host).any(|(at, found)| {
            let before = text[..at].chars().next_back();
            let after = text[at + found.len()..].chars().next();
            let goes_on = text[at + found.len()..].starts_with('.')
                && text[at + found.len() + 1..].chars().next().is_some_and(is_part);
            !before.is_some_and(|c| is_part(c) || c == '.') && !after.is_some_and(is_part) && !goes_on
        })
}

fn is_local(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']);
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_unspecified(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Err(_) => false,
    }
}

fn remotes(project: &Path) -> Vec<Remote> {
    let listed =
        git(project, &["config", "--get-regexp", r"^remote\..*\.(url|pushurl)$"]).unwrap_or_default();
    let mut remotes: Vec<Remote> = Vec::new();
    for line in listed.lines() {
        let Some((key, address)) = line.split_once(' ') else { continue };
        let Some((name, kind)) = key.strip_prefix("remote.").and_then(|key| key.rsplit_once('.')) else {
            continue;
        };
        match remotes.iter_mut().find(|remote| remote.name == name) {
            // A push goes to the push address, whatever the other one says.
            Some(remote) if kind == "pushurl" => remote.address = address.to_owned(),
            Some(_) => {}
            None => remotes.push(Remote { name: name.into(), address: address.into(), ..Remote::default() }),
        }
    }
    remotes
}

/// The branches and tags of this copy.
fn names(project: &Path) -> BTreeSet<String> {
    let arguments = ["for-each-ref", "--format=%(refname:short)", "refs/heads", "refs/tags"];
    git(project, &arguments).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// `git status` reads files through the filters that the settings name. Those of the repository
/// itself are taken out, so a file may count as changed that isn't. Never the other way round.
fn git_status(folder: &Path, arguments: &[&str]) -> Option<String> {
    let listed = ["config", "--show-scope", "--name-only", "--get-regexp", r"^filter\..*\.(clean|process)$"];
    let listed = git(folder, &listed).unwrap_or_default();
    let mut without: Vec<String> = vec!["--no-optional-locks".into()];
    for line in listed.lines() {
        let (scope, key) = line.split_once('\t')?;
        if !matches!(scope, "local" | "worktree") {
            continue;
        }
        let name = key.strip_prefix("filter.")?.rsplit_once('.')?.0;
        // Such a name can't be taken out this way, so the files aren't looked at.
        if name.contains('=') {
            return None;
        }
        for setting in ["clean=", "process=", "required=false"] {
            without.extend(["-c".into(), format!("filter.{name}.{setting}")]);
        }
    }
    let status = ["status", "--ignore-submodules=all"];
    let all: Vec<&str> =
        without.iter().map(String::as_str).chain(status).chain(arguments.iter().copied()).collect();
    git(folder, &all)
}

/// What `git` prints, unless it fails or takes too long. The settings of a repository can name
/// programs to run, and none of them may.
fn git(folder: &Path, arguments: &[&str]) -> Option<String> {
    debug_assert_ne!(arguments.first(), Some(&"status"), "it runs filters, see `git_status`");
    let nowhere = if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" };
    let mut child = Command::new("git")
        .args(["-c", "core.fsmonitor=false", "-c", nowhere, "--no-optional-locks", "--literal-pathspecs"])
        .args(arguments)
        .current_dir(folder)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?;
    // Read beside the waiting, so that a full pipe can't hold Git up.
    let reads = std::thread::spawn(move || {
        let mut text = Vec::new();
        std::io::Read::read_to_end(&mut pipe, &mut text).ok().map(|_| text)
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait().ok()? {
            Some(status) => break status,
            None if started.elapsed() > LONGEST_GIT => {
                child.kill().ok()?;
                child.wait().ok()?;
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    };
    let text = reads.join().ok()??;
    status.success().then(|| String::from_utf8_lossy(&text).into_owned())
}
