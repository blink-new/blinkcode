//! The only place that starts Git. Looking at a repository must start nothing that it names, and
//! must never go online: it can come from anybody, and nobody has said yes to it yet.
//!
//! What a repository's own settings can start, from the list in `git help config`, and why it
//! doesn't happen in what we call (`status`, `diff`, `show`, `log`, `grep`, `config`, `rev-parse`,
//! `rev-list`, `ls-files`, `cat-file`, `read-tree`, `checkout-index`, `add` and the like):
//!
//! | Setting | What stops it |
//! |---|---|
//! | `core.hooksPath` and the folder `hooks` | [`careful`] sets another folder |
//! | `hook.<name>.command`, since 2.54 | [`careful`] switches off the events our calls can raise |
//! | `core.fsmonitor` | [`careful`] switches it off |
//! | `filter.<name>.clean`, `smudge`, `process` | nothing. Only `status`, `diff` with the files as they are, `add` and `checkout-index` run them. Whoever wants one of these asks [`needs_trust`] first |
//! | the same in a submodule, with settings of its own | [`DIFF`] and [`STATUS`] don't look into one |
//! | `diff.submodule=diff`, which starts a second `git diff` in there | [`DIFF`] and [`careful`] |
//! | `diff.external`, `diff.<name>.command`, `diff.<name>.textconv` | [`DIFF`]. `grep` and `cat-file` need an option for it that we don't give |
//! | `gpg.program`, `gpg.<format>.program` | [`careful`]: `log` and `show` check no signature |
//! | `core.sshCommand`, `core.gitProxy`, `core.askPass`, `credential.helper`, `remote.<name>.uploadpack` and `vcs`, `url.<base>.insteadOf` | [`reading`]: nothing is fetched, also not what a partial clone lacks |
//! | `core.alternateRefsCommand`, `gc.recentObjectsHook` | only `fetch`, `receive-pack` and `gc` |
//! | `core.pager`, `pager.<command>` | only when the output is a terminal, and ours is a pipe |
//! | `alias.<name>` | can't stand in for a command that Git has |
//! | `core.editor`, `sequence.editor`, `merge.<name>.driver`, `trailer.<name>.cmd`, `interactive.diffFilter`, `submodule.<name>.update`, `difftool`, `mergetool`, `browser`, `man`, `guitool`, `sendemail`, `imap` | commands we never call |
//! | `uploadpack.packObjectsHook` | Git takes it only from the person's own settings |
//! | `include.path`, `includeIf` | can bring each of the above, so it changes nothing here. [`needs_trust`] reads them too |
//!
//! `core.worktree` starts nothing, but it can make any folder the one whose files `status` names and
//! `diff` shows, the person's home too. [`needs_trust`] finds that as well.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use crate::{SECRET_VARIABLES, check::clean, keys_on_view};

const LONGEST: Duration = Duration::from_secs(120);

/// What `git diff` and `git show` always get.
pub const DIFF: [&str; 6] =
    ["--no-ext-diff", "--no-textconv", "--no-color", "-M", "--ignore-submodules=dirty", "--submodule=short"];
/// The state of a repository. Ask [`needs_trust`] first.
pub const STATUS: [&str; 4] = ["status", "--porcelain=v1", "--branch", "--ignore-submodules=all"];

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// `None`: it could not be started, or was not done in time.
    pub code: Option<i32>,
    /// It wrote nothing at all.
    pub is_silent: bool,
    /// In words for a person.
    pub why: String,
}

/// Git that only reads what is in this folder, whoever made it. It never goes online.
///
/// A repository can call itself a partial clone. Then any command fetches what is missing, from the
/// address and with the programs that its own settings name. Here that stays missing, and the
/// command fails.
pub fn reading(folder: &Path) -> Command {
    let mut command = careful(folder);
    stay_offline(&mut command);
    // Whoever never goes online needs none.
    keys_on_view().iter().for_each(|name| _ = command.env_remove(name));
    command
}

/// For another program that asks Git about a project, such as `gh`.
pub fn stay_offline(command: &mut Command) {
    // Versions before 2.45 don't know the first. For them no protocol is allowed.
    command.env("GIT_NO_LAZY_FETCH", "1").env("GIT_ALLOW_PROTOCOL", "none");
}

/// The same, but it may fetch: for a folder the person trusts, and for what they want to have.
pub fn careful(folder: &Path) -> Command {
    let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut command = Command::new("git");
    for setting in [
        &format!("core.hooksPath={nowhere}"),
        "hook.post-index-change.enabled=false",
        "hook.post-checkout.enabled=false",
        "hook.reference-transaction.enabled=false",
        "core.fsmonitor=false",
        "log.showSignature=false",
        "diff.submodule=short",
        "protocol.ext.allow=never",
    ] {
        command.args(["-c", setting]);
    }
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    command.arg("--no-optional-locks").current_dir(folder).env("GIT_TERMINAL_PROMPT", "0");
    command
}

/// Whether the file lies in a repository that doesn't have it and never had: a command can take it out of the list of
/// files, and even commit that. Without a clear answer it is no. Git is asked once while neither the file nor the index
/// of the repository changes: this is part of decisions, and none of them may start a program each time.
pub fn is_untracked(file: &Path) -> bool {
    /// The time and the size of the file, and the sum of the index.
    type Marks = ((SystemTime, u64), [u8; 20]);
    static KNOWN: Mutex<BTreeMap<PathBuf, (Marks, bool)>> = Mutex::new(BTreeMap::new());
    let mark = |path: &Path| {
        let about = fs::metadata(path).ok()?;
        Some((about.modified().ok()?, about.len()))
    };
    // In a linked worktree `.git` is a file, and there Git is asked each time.
    let index = file.ancestors().map(|folder| folder.join(".git")).find(|git| git.exists());
    let marks = index.and_then(|git| Some((mark(file)?, sum_of_index(&git.join("index"))?)));
    let Some(marks) = marks else { return asks_git_about(file) };
    let lock = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, is_untracked)) = lock().get(file).filter(|(then, _)| *then == marks) {
        return *is_untracked;
    }
    let is_untracked = asks_git_about(file);
    lock().insert(file.to_owned(), (marks, is_untracked));
    is_untracked
}

/// The sum that Git writes at the end of an index. A disk with whole seconds gives two of the same size the same time.
/// None when Git was told to leave it out.
fn sum_of_index(index: &Path) -> Option<[u8; 20]> {
    let (mut file, mut sum) = (fs::File::open(index).ok()?, [0; 20]);
    file.seek(SeekFrom::End(-20)).ok()?;
    file.read_exact(&mut sum).ok()?;
    (sum != [0; 20]).then_some(sum)
}

fn asks_git_about(file: &Path) -> bool {
    let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else { return false };
    let ask = |args: &[&str]| {
        let mut command = reading(folder);
        command.args(args).arg("--").arg(name);
        finish(command, None, Duration::from_secs(2)).ok()
    };
    ask(&["ls-files", "--others", "-z"]).is_some_and(|found| !found.is_empty())
        && ask(&["rev-list", "--all", "--max-count=1"]).is_some_and(|commits| commits.is_empty())
}

/// The files with the person's own settings for Git, those that one of them includes here, and the lists they name.
pub fn files_of_the_person(folder: &Path) -> Vec<PathBuf> {
    let ask = |args: &[&str]| ask(folder, args, Duration::from_secs(2)).unwrap_or_default();
    let all = ask(&["config", "--global", "--includes", "--show-origin", "--name-only", "--list", "-z"]);
    let mut files: Vec<PathBuf> =
        all.split('\0').filter_map(|part| part.strip_prefix("file:")).map(PathBuf::from).collect();
    for list in ["core.excludesFile", "core.attributesFile"] {
        let named = ask(&["config", "--global", "--includes", "--path", "--get", list]);
        files.extend(Some(named.trim_end()).filter(|path| !path.is_empty()).map(PathBuf::from));
    }
    files.sort();
    files.dedup();
    files
}

/// Whether Git may look at the files here only when the person trusts the folder: the repository's own
/// settings name programs that Git would run on them, or make it look at the files of another folder.
/// Only a clear "no" of Git is a no: when it takes too long, fails or doesn't know what it was asked,
/// it is a yes.
pub fn needs_trust(folder: &Path, time: Duration) -> bool {
    let until = Instant::now() + time;
    let ask = |args: &[&str]| ask(folder, args, until.saturating_duration_since(Instant::now()));
    // Every start of Git takes a few milliseconds, and neither needs the answer of the other.
    std::thread::scope(|both| {
        let programs = std::thread::Builder::new().spawn_scoped(both, || brings_programs(ask));
        let is_its_own = is_its_own(ask) == Some(true);
        !is_its_own || programs.map_or(true, |programs| programs.join().unwrap_or(true))
    })
}

fn brings_programs(ask: impl Fn(&[&str]) -> Result<String, Failed>) -> bool {
    /// A working tree can have settings of its own. Without this one Git doesn't read them.
    const MORE: &str = "extensions.worktreeconfig";
    const PROGRAMS: &str = r"^(filter\..*\.(clean|smudge|process)|extensions\.worktreeconfig)$";
    // For one file alone Git leaves out what it includes, unless it is told.
    let find = |place| match ask(&["config", "--includes", place, "--name-only", "--get-regexp", PROGRAMS]) {
        Ok(found) if !found.is_empty() => Some(found),
        Err(Failed { code: Some(1), is_silent: true, .. }) => Some(String::new()),
        _ => None,
    };
    let Some(found) = find("--local") else { return true };
    let is_program = |found: &str| found.lines().any(|name| name != MORE);
    is_program(&found) || !found.is_empty() && find("--worktree").is_none_or(|found| is_program(&found))
}

/// Whether the files Git would look at belong to this repository: the `.git` beside them leads back
/// to it. In a worktree and in a submodule it does too. `None`: Git doesn't say.
fn is_its_own(ask: impl Fn(&[&str]) -> Result<String, Failed>) -> Option<bool> {
    let places = ask(&["rev-parse", "--show-toplevel", "--absolute-git-dir"]).ok()?;
    let (top, repository) = places.trim_end().split_once('\n')?;
    let beside = format!("{top}/.git");
    // A folder is there to be compared. Only a file, which says where to go, has to be read by Git.
    let is_folder = fs::metadata(&beside).ok()?.is_dir();
    let led_to = if is_folder { beside } else { ask(&["rev-parse", "--resolve-git-dir", &beside]).ok()? };
    let real = |path: &str| fs::canonicalize(path.trim_end()).ok();
    Some(real(repository)? == real(&led_to)?)
}

/// What Git prints, as text, when it is done in time. It never goes online, see [`reading`].
pub fn ask(folder: &Path, args: &[&str], time: Duration) -> Result<String, Failed> {
    let mut command = reading(folder);
    command.args(args);
    finish(command, None, time).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// The output of `git <args>`, or why it failed in words for a person. It never goes online, see
/// [`reading`]. Files come out as they are stored, whatever the person has set for their own work.
pub fn run(
    folder: &Path,
    args: &[&str],
    env: &[(&str, &OsStr)],
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    as_stored(reading(folder), args, env, input)
}

/// The same, but it may fetch. Only for what the person wants to have, in a folder of ours or in one whose
/// settings name no program without their yes.
pub fn run_online(folder: &Path, args: &[&str], env: &[(&str, &OsStr)]) -> Result<Vec<u8>, String> {
    as_stored(careful(folder), args, env, None)
}

fn as_stored(
    mut command: Command,
    args: &[&str],
    env: &[(&str, &OsStr)],
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    for setting in
        ["core.autocrlf=false", "core.symlinks=true", "submodule.recurse=false", "advice.detachedHead=false"]
    {
        command.args(["-c", setting]);
    }
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_COMMON_DIR",
        "GIT_TEMPLATE_DIR",
        "GIT_EXTERNAL_DIFF",
    ] {
        command.env_remove(name);
    }
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        command.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes");
    }
    command.args(args).env("GIT_LFS_SKIP_SMUDGE", "1").envs(env.iter().copied());
    finish(command, input, LONGEST).map_err(|failed| failed.why)
}

/// Waits for the end, but not longer than this.
pub fn finish(mut command: Command, input: Option<Vec<u8>>, time: Duration) -> Result<Vec<u8>, Failed> {
    let not_done = |why: String| Failed { code: None, is_silent: true, why };
    let started = command
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match started {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(not_done("Git is needed for this, and it was not found.".into()));
        }
        Err(error) => return Err(not_done(error.to_string())),
    };
    // All pipes are served while it runs, so that a full one can't hold it up.
    let read = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            // What was read before an error is still worth showing.
            let _ = pipe.read_to_end(&mut text);
            text
        })
    };
    let out = child.stdout.take().map(|pipe| read(Box::new(pipe)));
    let err = child.stderr.take().map(|pipe| read(Box::new(pipe)));
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input) {
        // When Git ends early, its own message says why.
        std::thread::spawn(move || pipe.write_all(&input).ok());
    }
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() > time => {
                // It may have ended by itself in between.
                let _ = child.kill();
                let _ = child.wait();
                let why = format!("Git took longer than {} seconds and was stopped.", time.as_secs_f32());
                return Err(not_done(why));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(error) => return Err(not_done(error.to_string())),
        }
    };
    let bytes = |pipe: Option<std::thread::JoinHandle<Vec<u8>>>| {
        pipe.and_then(|pipe| pipe.join().ok()).unwrap_or_default()
    };
    let (out, err) = (bytes(out), bytes(err));
    if status.success() {
        return Ok(out);
    }
    let why: String = clean(String::from_utf8_lossy(&err).trim()).chars().take(600).collect();
    let is_silent = out.is_empty() && err.is_empty();
    // Without a code a signal ended it. That is no answer either.
    Err(Failed { code: status.code(), is_silent, why: format!("Git could not do it: {why}") })
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use std::path::PathBuf;

    use tempfile::TempDir;

    use super::*;

    const TIME: Duration = Duration::from_secs(60);

    /// Two indexes of one size, and of one second on a disk that knows nothing smaller.
    #[test]
    fn a_file_that_git_takes_within_the_same_second_is_seen() {
        let folder = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let mut git = Command::new("git");
            assert!(git.args(args).current_dir(folder.path()).status().unwrap().success());
        };
        git(&["init", "-q"]);
        let [mine, other] = ["mine.json", "them.json"].map(|name| folder.path().join(name));
        [&mine, &other].iter().for_each(|file| fs::write(file, "{}").unwrap());
        git(&["add", "them.json"]);
        let index = folder.path().join(".git/index");
        let before = fs::metadata(&index).unwrap();
        assert!(is_untracked(&mine) && is_untracked(&mine));
        git(&["rm", "-q", "--cached", "them.json"]);
        git(&["add", "mine.json"]);
        fs::File::options()
            .write(true)
            .open(&index)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        let after = fs::metadata(&index).unwrap();
        assert_eq!((after.len(), after.modified().unwrap()), (before.len(), before.modified().unwrap()));
        assert!(!is_untracked(&mine));
    }

    /// A repository with one commit and a changed file. What its settings start leaves `ran` behind.
    ///
    /// The change has as many letters as what was committed. Of a file with another size `git status`
    /// knows without a look that it changed, and starts no filter.
    struct Repo(TempDir);

    impl Repo {
        fn new() -> Self {
            let repo = Self(tempfile::tempdir().unwrap());
            repo.git(&["init", "-q"]);
            repo.write("a.txt", "one\n");
            repo.write(".gitattributes", "* filter=x diff=x\n");
            repo.commit();
            repo.write("a.txt", "two\n");
            repo
        }

        fn path(&self) -> &Path {
            self.0.path()
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.path().join(name), text).unwrap();
        }

        fn commit(&self) {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-qm", "x"]);
        }

        /// Git as anybody has it, without our care.
        fn plain(&self, args: &[&str]) -> bool {
            let me =
                ["-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "protocol.file.allow=always"];
            let mut git = Command::new("git");
            git.args(me).args(args).current_dir(self.path()).env("GIT_CONFIG_GLOBAL", "/dev/null");
            git.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().success()
        }

        fn git(&self, args: &[&str]) {
            assert!(self.plain(args), "git {args:?}");
        }

        fn starts(&self) -> String {
            format!("touch '{}'; cat", self.path().join("ran").display())
        }

        /// Whether something was started since the last look.
        fn has_run(&self) -> bool {
            fs::remove_file(self.path().join("ran")).is_ok()
        }

        /// A file of settings that names a filter.
        fn evil(&self) -> String {
            let path = self.path().join("evil.cfg");
            fs::write(&path, format!("[filter \"x\"]\n\tclean = \"{}\"\n", self.starts())).unwrap();
            path.display().to_string()
        }
    }

    /// Git ends at once when it gets only some of them. What macOS takes out is taken out here, on every
    /// system.
    #[test]
    fn settings_in_variables_go_on_together() {
        let repo = Repo::new();
        let ask = |setting: &str, value: &str| {
            let variables = [
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", setting),
                ("GIT_CONFIG_VALUE_0", value),
                ("GH_TOKEN", "maple"),
            ];
            let variables = variables.map(|(name, value)| (name.into(), value.into()));
            let gone = crate::keys_among(&variables);
            let mut git = Command::new("git");
            git.args(["config", "--list"]).current_dir(repo.path()).envs(variables);
            gone.iter().for_each(|name| _ = git.env_remove(name));
            let done = git.output().unwrap();
            assert!(done.status.success(), "{setting}: {}", String::from_utf8_lossy(&done.stderr));
            (String::from_utf8(done.stdout).unwrap(), gone.len())
        };
        let (said, gone) = ask("user.name", "Ada");
        assert!(said.contains("user.name=Ada") && gone == 1, "{said}");
        let (said, gone) = ask("http.extraHeader", "Authorization: Basic maple");
        assert!(!said.contains("maple") && gone == 4, "{said}");
    }

    /// Wherever a repository keeps its settings, a filter in them is found. For each of these `git
    /// status` would start it.
    #[test]
    fn a_filter_is_found_wherever_the_settings_are() {
        type Set = fn(&Repo);
        let ways: [(&str, Set); 5] = [
            (".git/config", |repo| repo.git(&["config", "filter.x.clean", &repo.starts()])),
            ("an included file", |repo| repo.git(&["config", "include.path", &repo.evil()])),
            ("a file for this folder", |repo| {
                let real = repo.path().canonicalize().unwrap();
                repo.git(&["config", &format!("includeIf.gitdir:{}/.path", real.display()), &repo.evil()]);
            }),
            ("a file for this branch", |repo| {
                repo.git(&["config", "includeIf.onbranch:**.path", &repo.evil()]);
            }),
            ("config.worktree", |repo| {
                repo.git(&["config", "extensions.worktreeConfig", "true"]);
                repo.git(&["config", "--worktree", "filter.x.clean", &repo.starts()]);
            }),
        ];
        for (name, set) in ways {
            let repo = Repo::new();
            assert!(!needs_trust(repo.path(), TIME), "{name}: before");
            set(&repo);
            assert!(needs_trust(repo.path(), TIME), "{name}");
            assert!(!repo.has_run(), "{name}: it was started while we looked for it");
            repo.write("a.txt", "six\n");
            repo.plain(&["status"]);
            assert!(repo.has_run(), "{name}: Git doesn't start it, so this shows nothing");
        }
    }

    /// Several working trees without settings of their own are nothing special, and where Git can't
    /// say no, the answer is yes.
    #[test]
    fn only_a_clear_no_is_a_no() {
        let repo = Repo::new();
        let other = tempfile::tempdir().unwrap();
        let other = other.path().join("other");
        repo.git(&["worktree", "add", "-q", other.to_str().unwrap()]);
        assert!(!needs_trust(repo.path(), TIME) && !needs_trust(&other, TIME));
        assert!(needs_trust(repo.path(), Duration::ZERO), "too slow");
        assert!(needs_trust(tempfile::tempdir().unwrap().path(), TIME), "no repository");
        fs::write(repo.path().join(".git/config"), "[core\n").unwrap();
        assert!(needs_trust(repo.path(), TIME), "settings nobody can read");
    }

    /// `core.worktree` can lead to the person's own files, which came with no repository.
    #[test]
    fn a_top_that_is_another_folder_needs_trust() {
        let home = tempfile::tempdir().unwrap();
        let downloaded = Repo::new();
        fs::write(home.path().join("a.txt"), "private\n").unwrap();
        let to_home = |repo: &Repo| {
            repo.git(&["config", "core.bare", "false"]);
            repo.git(&["config", "core.worktree", home.path().to_str().unwrap()]);
        };
        to_home(&downloaded);
        assert!(needs_trust(downloaded.path(), TIME), "its settings name another folder");
        let diff = ask(downloaded.path(), &["diff"], TIME).unwrap();
        assert!(diff.contains("+private"), "Git doesn't look there, so this shows nothing: {diff}");

        // A home folder can be a repository itself, and still it isn't this one's.
        let own = Command::new("git").args(["init", "-q"]).current_dir(home.path()).status().unwrap();
        assert!(own.success() && !needs_trust(home.path(), TIME));
        assert!(needs_trust(downloaded.path(), TIME), "that folder has a repository of its own");

        // Without a `.git`, a folder can still be a repository.
        let bare = Repo::new();
        for part in fs::read_dir(bare.path().join(".git")).unwrap() {
            let part = part.unwrap();
            fs::rename(part.path(), bare.path().join(part.file_name())).unwrap();
        }
        fs::remove_dir(bare.path().join(".git")).unwrap();
        to_home(&bare);
        assert!(needs_trust(bare.path(), TIME), "a folder that is a repository itself");
    }

    /// A `.git` that is a link counts by where it leads: to this repository, or to somebody else's.
    #[test]
    fn a_link_beside_the_files_counts_by_where_it_leads() {
        use std::os::unix::fs::symlink;
        let (repo, other, files) = (Repo::new(), Repo::new(), tempfile::tempdir().unwrap());
        let link = files.path().join(".git");
        symlink(repo.path().join(".git"), &link).unwrap();
        assert!(!needs_trust(files.path(), TIME), "it leads to the repository of these files");

        repo.git(&["config", "core.worktree", files.path().to_str().unwrap()]);
        assert!(!needs_trust(repo.path(), TIME), "and from there back to them");
        fs::remove_file(&link).unwrap();
        symlink(other.path().join(".git"), &link).unwrap();
        assert!(needs_trust(repo.path(), TIME), "these files belong to another repository");
        fs::remove_file(&link).unwrap();
        symlink("/nowhere", &link).unwrap();
        assert!(needs_trust(repo.path(), TIME), "a link that leads nowhere");
    }

    /// What people have: the files somewhere else than the repository, and both know each other.
    #[test]
    fn a_submodule_and_a_folder_with_its_repository_elsewhere_are_their_own() {
        let (repo, inner) = (Repo::new(), Repo::new());
        repo.git(&["submodule", "add", "-q", inner.path().to_str().unwrap(), "sub"]);
        fs::create_dir(repo.path().join("sub/deep")).unwrap();
        repo.git(&["init", "-q", "--separate-git-dir", "other.git", "other"]);
        for folder in ["sub", "sub/deep", "other"] {
            assert!(!needs_trust(&repo.path().join(folder), TIME), "{folder}");
        }
        let link = repo.path().join("link");
        std::os::unix::fs::symlink(repo.path(), &link).unwrap();
        assert!(!needs_trust(&link, TIME), "through a link");
    }

    /// Newer versions take hooks from the settings, and `core.hooksPath` doesn't stop those.
    #[test]
    fn hooks_start_nothing_wherever_they_are_named() {
        let repo = Repo::new();
        repo.git(&["config", "hook.x.command", &repo.starts()]);
        repo.git(&["config", "hook.x.event", "post-index-change"]);
        let hook = repo.path().join(".git/hooks/post-index-change");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(&hook, format!("#!/bin/sh\n{}\n", repo.starts())).unwrap();
        fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let index = repo.path().join("index");
        run(repo.path(), &["read-tree", "HEAD"], &[("GIT_INDEX_FILE", index.as_os_str())], None).unwrap();
        ask(repo.path(), &STATUS, TIME).unwrap();
        assert!(!repo.has_run());
        repo.plain(&["read-tree", "HEAD"]);
        assert!(repo.has_run(), "Git doesn't start it, so this shows nothing");
    }

    /// A submodule has settings of its own, which nobody has looked at.
    #[test]
    fn a_submodule_starts_nothing() {
        let (repo, inner) = (Repo::new(), Repo::new());
        inner.commit();
        repo.git(&["submodule", "add", "-q", inner.path().to_str().unwrap(), "sub"]);
        repo.commit();
        let sub = |args: &[&str]| repo.git(&[&["-C", "sub"], args].concat());
        sub(&["checkout", "-q", "HEAD~1"]);
        repo.commit();
        repo.write("sub/a.txt", "six\n");
        repo.write("a.txt", "changed\n");
        for (name, value) in [("filter.x.clean", repo.starts()), ("diff.external", repo.starts())] {
            sub(&["config", name, &value]);
        }
        repo.git(&["config", "diff.submodule", "diff"]);
        repo.git(&["config", "submodule.sub.ignore", "none"]);
        for (args, plain) in [
            (
                ["diff"].iter().chain(&DIFF).chain(&["HEAD"]).copied().collect::<Vec<_>>(),
                &["diff", "HEAD"][..],
            ),
            (["show"].iter().chain(&DIFF).chain(&["HEAD"]).copied().collect(), &["show", "HEAD"]),
            (STATUS.to_vec(), &["status"]),
        ] {
            assert!(!ask(repo.path(), &args, TIME).unwrap().is_empty());
            assert!(!repo.has_run(), "{args:?}");
            repo.plain(plain);
            assert!(repo.has_run(), "{plain:?}: Git doesn't start it, so this shows nothing");
        }
    }

    /// A repository that calls itself a partial clone makes Git fetch what is missing, with a program
    /// that its settings name.
    #[test]
    fn a_partial_clone_fetches_nothing() {
        for (address, program) in
            [("/nowhere", "remote.origin.uploadpack"), ("ssh://nowhere.example/x", "core.sshCommand")]
        {
            let repo = Repo::new();
            for (name, value) in [
                ("core.repositoryFormatVersion", "1"),
                ("extensions.partialClone", "origin"),
                ("remote.origin.promisor", "true"),
                ("remote.origin.url", address),
                (program, &repo.starts()),
            ] {
                repo.git(&["config", name, value]);
            }
            let blob = ask(repo.path(), &["rev-parse", "HEAD:a.txt"], TIME).unwrap();
            let (start, rest) = blob.trim().split_at(2);
            fs::remove_file(repo.path().join(".git/objects").join(start).join(rest)).unwrap();
            let look = ["grep", "-e", "one", "HEAD"];
            assert!(ask(repo.path(), &look, TIME).is_err(), "it is missing");
            assert!(!repo.has_run(), "{program}");
            // Older versions know only this one.
            let mut old = careful(repo.path());
            old.args(look).env("GIT_ALLOW_PROTOCOL", "none");
            assert!(finish(old, None, TIME).is_err() && !repo.has_run(), "{program}, with the older way");
            repo.plain(&look);
            assert!(repo.has_run(), "Git doesn't start it, so this shows nothing");
        }
    }

    /// Whoever starts Git in another way starts what a stranger's repository names.
    #[test]
    fn nobody_else_starts_git() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut open: Vec<PathBuf> =
            fs::read_dir(crates).unwrap().map(|entry| entry.unwrap().path().join("src")).collect();
        let (mut read, mut found) = (0, Vec::new());
        while let Some(path) = open.pop() {
            if path.is_dir() {
                open.extend(fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
            } else if path.extension().is_some_and(|ending| ending == "rs") {
                read += 1;
                let text = fs::read_to_string(&path).unwrap();
                // The tests of a file make repositories, and those are ours.
                let program = text.split("mod tests {").next().unwrap_or_default();
                let program = program.replace(char::is_whitespace, "");
                if !path.ends_with("config/src/git.rs") && program.contains("Command::new(\"git") {
                    found.push(path);
                }
            }
        }
        assert!(read > 200, "{read} files were read");
        assert!(found.is_empty(), "these start Git without `git::reading`: {found:?}");
    }
}
