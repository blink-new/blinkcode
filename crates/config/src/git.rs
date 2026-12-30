//! Runs Git so that nothing of a repository can run: no hooks, no file system monitor, no strange
//! protocols, no questions.

use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use crate::check::clean;

const LONGEST: Duration = Duration::from_secs(120);

/// The output of `git <args>`, or why it failed in words for a person.
pub(crate) fn run(
    folder: &Path,
    args: &[&str],
    env: &[(&str, &OsStr)],
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut command = Command::new("git");
    for setting in [
        &format!("core.hooksPath={nowhere}"),
        "core.fsmonitor=false",
        "core.autocrlf=false",
        "core.symlinks=true",
        "protocol.ext.allow=never",
        "submodule.recurse=false",
        "advice.detachedHead=false",
    ] {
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
        .current_dir(folder)
        .env("GIT_TERMINAL_PROMPT", "0")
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
