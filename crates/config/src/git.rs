//! The only place that starts Git. Nothing of a repository can run: no hooks, no monitor of the file
//! system, no strange protocols, no questions. And where Git only reads, it never goes online.

use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use crate::{SECRET_VARIABLES, check::clean};

const LONGEST: Duration = Duration::from_secs(120);

/// Git that only reads what is in this folder, whoever made it. Every look at a project goes
/// through here.
///
/// A repository can call itself a partial clone. Then any command fetches what is missing, from the
/// address and with the programs that its own settings name (`uploadpack`, `core.sshCommand`).
/// What is missing stays missing here, and the command fails.
///
/// `git status`, and `git diff` with the files as they are, also run the filters a repository
/// names. Whoever asks for one of these looks for them first.
pub fn reading(folder: &Path) -> Command {
    let mut command = careful(folder);
    stay_offline(&mut command);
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
        "core.fsmonitor=false",
        "log.showSignature=false",
        "protocol.ext.allow=never",
    ] {
        command.args(["-c", setting]);
    }
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    command
        .arg("--no-optional-locks")
        .current_dir(folder)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    command
}

/// The output of `git <args>` in a folder of ours, or why it failed in words for a person. It may
/// fetch.
pub fn run(
    folder: &Path,
    args: &[&str],
    env: &[(&str, &OsStr)],
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    output(careful(folder), args, env, input)
}

/// The same for a project: it only reads, see [`reading`].
pub fn read(
    folder: &Path,
    args: &[&str],
    env: &[(&str, &OsStr)],
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    output(reading(folder), args, env, input)
}

/// Files come out as they are stored, whatever the person has set for their own work.
fn output(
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
    let started = command
        .args(args)
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .envs(env.iter().copied())
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match started {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err("Git is needed for this, and it was not found.".into());
        }
        Err(error) => return Err(error.to_string()),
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
            Ok(None) if start.elapsed() > LONGEST => {
                // It may have ended by itself in between.
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Git took longer than {} seconds and was stopped.", LONGEST.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(error) => return Err(error.to_string()),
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
    Err(format!("Git could not do it: {why}"))
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use std::{fs, path::PathBuf};

    use super::*;

    fn plain(folder: &Path, args: &[&str]) -> bool {
        let me = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
        let mut git = Command::new("git");
        git.args(me).args(args).current_dir(folder).env("GIT_CONFIG_GLOBAL", "/dev/null");
        git.stdout(Stdio::null()).stderr(Stdio::null()).stdin(Stdio::null()).status().unwrap().success()
    }

    /// A repository that calls itself a partial clone and lacks a file of its last commit. Whoever
    /// fetches that starts a program that its settings name, and that leaves `ran` behind.
    fn trap(folder: &Path, address: &str, program: &str) -> PathBuf {
        let ran = folder.join("ran");
        let starts = format!("touch '{}'; false", ran.display());
        assert!(plain(folder, &["init", "-q"]));
        fs::write(folder.join("a.txt"), "api.example.com").unwrap();
        assert!(plain(folder, &["add", "a.txt"]) && plain(folder, &["commit", "-qm", "one"]));
        for (name, value) in [
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
            ("remote.origin.promisor", "true"),
            ("remote.origin.url", address),
            (program, starts.as_str()),
        ] {
            assert!(plain(folder, &["config", name, value]));
        }
        let blob = String::from_utf8(run(folder, &["rev-parse", "HEAD:a.txt"], &[], None).unwrap()).unwrap();
        let (start, rest) = blob.trim().split_at(2);
        fs::remove_file(folder.join(".git/objects").join(start).join(rest)).unwrap();
        ran
    }

    /// Looking at a folder starts nothing that it names, also when Git misses something in it.
    #[test]
    fn a_partial_clone_starts_no_program_of_its_own() {
        for (address, program) in
            [("/nowhere", "remote.origin.uploadpack"), ("ssh://nowhere.example/x", "core.sshCommand")]
        {
            let folder = tempfile::tempdir().unwrap();
            let ran = trap(folder.path(), address, program);
            let look = ["grep", "-e", "example", "HEAD"];
            assert!(read(folder.path(), &look, &[], None).is_err(), "it is missing");
            assert!(!ran.exists(), "{program} was started");
            // Each of the two holds alone, because older versions know only the second.
            for (name, value) in [("GIT_NO_LAZY_FETCH", "1"), ("GIT_ALLOW_PROTOCOL", "none")] {
                let mut git = careful(folder.path());
                let done =
                    git.args(look).env(name, value).stdout(Stdio::null()).stderr(Stdio::null()).status();
                assert!(
                    !done.unwrap().success() && !ran.exists(),
                    "{program} was started in spite of {name}"
                );
            }
            // Without that care it is: else this test would prove nothing.
            plain(folder.path(), &look);
            assert!(ran.exists(), "this Git doesn't fetch by itself, so the test shows nothing");
        }
    }

    /// Whoever starts Git in some other way starts what a stranger's repository names.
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
