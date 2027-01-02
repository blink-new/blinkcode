//! Whether the sandbox was the reason that a command failed. A model that only reads "unable to create temporary object
//! directory" looks for the mistake in the wrong place, and never learns that the same command works outside.

use std::path::{Path, PathBuf};

use blinkcode_api::Confinement;

use super::wanted;

/// What a program prints when it can't reach another computer.
const NO_WAY_OUT: [&str; 16] = [
    "Could not resolve host",
    "Couldn't resolve host",
    "Temporary failure in name resolution",
    "Network is unreachable",
    "getaddrinfo",
    "ENOTFOUND",
    "ENETUNREACH",
    "EAI_AGAIN",
    "no such host",
    "Name or service not known",
    "nodename nor servname",
    "unable to look up",
    "Failed to connect",
    "Couldn't connect to server",
    "error sending request",
    "fetch failed",
];
/// And when it can't change a file.
const NOT_WRITTEN: [&str; 7] = [
    "Read-only file system",
    "Operation not permitted",
    "Permission denied",
    "Device or resource busy",
    "EROFS",
    "EPERM",
    "EACCES",
];
/// Git says that of another repository, with other words behind it in each version, and the place stands in another line.
const OF_GIT: &str = "remote unpack failed";
const WAY_OUT: &str = "To run it outside, call it again with unconfined_reason";

/// What to say about it. `tried` is what the system knows: whether something in there wanted to reach another computer.
/// Only what is sure is called the reason, and what a log or a test prints is none.
pub(super) fn because_of_the_sandbox(
    said: &str,
    code: i32,
    tried: Option<bool>,
    cwd: &Path,
    confinement: &Confinement,
) -> Option<String> {
    let Confinement::Sandbox { writable, network, .. } = confinement else { return None };
    let what = if code == 0 { "A part of this failed" } else { "This failed" };
    // Where nobody counts, the exit code has to say that something went wrong at all.
    let wanted_out = !network && tried.unwrap_or(code != 0) && has_one(said, &NO_WAY_OUT);
    if wanted_out && (tried.is_some() || !only_to_this_computer(said)) {
        let hosts = wanted::hosts(said);
        let host = match hosts.as_slice() {
            [] => String::new(),
            hosts => format!(", and name {} in it", hosts.join(", ")),
        };
        return Some(format!("[{what} because of the sandbox, which has no network. {WAY_OUT}{host}.]"));
    }
    if let Some(place) = closed_place(said, cwd, writable) {
        let place = place.display();
        return Some(format!(
            "[{what} because of the sandbox, where a command can't write to {place}. {WAY_OUT}.]"
        ));
    }
    let is_open = |folder: &Path| writable.iter().any(|open| folder.starts_with(open));
    // With some hosts allowed nobody counts either.
    let may_be_the_network = tried.is_none() && has_one(said, &NO_WAY_OUT) && !only_to_this_computer(said);
    let is_perhaps = code != 0 && (has_one(said, &NOT_WRITTEN) || may_be_the_network);
    is_perhaps.then(|| {
        let place = match is_open(&cwd.canonicalize().unwrap_or_else(|_| cwd.to_owned())) {
            // A mount covers each of them, and who replaces one hears that it is busy.
            true if said.contains(".git/") => {
                "in the project, and there not to what .git keeps of settings and hooks,"
            }
            true => "in the project",
            false => "to the temporary folder $TMPDIR",
        };
        format!(
            "[This may be the sandbox: it allows writing only {place} and no network. If the command needs more, run it \
             again with unconfined_reason.]"
        )
    })
}

fn has_one(said: &str, signs: &[&str]) -> bool {
    signs.iter().any(|sign| said.contains(sign))
}

/// On macOS a command may reach the servers of this computer, so the sandbox has nothing to do with that failure.
fn only_to_this_computer(said: &str) -> bool {
    const HERE: [&str; 4] = ["localhost", "127.0.0.1", "[::1]", "::1"];
    let mut lines = said.lines().filter(|line| has_one(line, &NO_WAY_OUT)).peekable();
    lines.peek().is_some() && lines.all(|line| has_one(line, &HERE))
}

/// A place in these words where the person can write and the command can't.
fn closed_place(said: &str, cwd: &Path, writable: &[PathBuf]) -> Option<PathBuf> {
    /// More lines than these say nothing new.
    const MOST: usize = 40;
    let open: Vec<PathBuf> =
        writable.iter().map(|open| open.canonicalize().unwrap_or_else(|_| open.clone())).collect();
    let of_git = said.contains(OF_GIT);
    let lines = said
        .lines()
        .rev()
        .filter(|line| has_one(line, &NOT_WRITTEN) || of_git && line.trim_start().starts_with("To "));
    lines.take(MOST).flat_map(|line| places_in(line, cwd)).find_map(|place| {
        // What isn't there yet is made in the folder around it.
        let there = place.ancestors().find(|path| may_look(path) && path.symlink_metadata().is_ok())?;
        let real = there.canonicalize().ok().filter(|real| may_look(real))?;
        let is_shut = !open.iter().any(|open| real.starts_with(open));
        (is_shut && may_write(&real)).then_some(place)
    })
}

/// The paths in a line: whole ones, and what stands in quotes, as in `touch: cannot touch '../x': Read-only file system`.
fn places_in(line: &str, cwd: &Path) -> Vec<PathBuf> {
    const QUOTES: [char; 6] = ['\'', '"', '`', '‘', '’', '“'];
    let trimmed =
        |word: &str| word.trim_end_matches([':', ',', '.', ';', ')', '”']).trim_start_matches('(').to_owned();
    let quoted = line.split(QUOTES).skip(1).step_by(2).map(str::to_owned);
    let whole = line
        .split([' ', '\t', '\'', '"', '`', '=', '(', ')'])
        .map(trimmed)
        .filter(|word| word.starts_with('/'));
    // `mkdir: /x/y: Operation not permitted`, where a name may have blanks.
    let between = line.split(": ").map(trimmed).filter(|word| word.starts_with('/'));
    // Where Git pushes to.
    let of_git = line.trim_start().strip_prefix("To ").map(str::to_owned).into_iter();
    let all =
        of_git.chain(quoted).chain(between).chain(whole).filter(|word| !word.is_empty() && word.len() < 1024);
    all.map(|word| cwd.join(word)).filter(|place| !place.as_os_str().is_empty()).collect()
}

/// A program can print any path, and to look below one of these is to go to another computer.
fn may_look(path: &Path) -> bool {
    !["/net", "/afs"].iter().any(|gate| path.starts_with(gate))
}

#[cfg(unix)]
fn may_write(place: &Path) -> bool {
    rustix::fs::access(place, rustix::fs::Access::WRITE_OK).is_ok()
}

#[cfg(not(unix))]
fn may_write(_: &Path) -> bool {
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn held(writable: &[&Path]) -> Confinement {
        Confinement::Sandbox {
            writable: writable.iter().map(|path| path.to_path_buf()).collect(),
            unreadable: vec![],
            read_only: vec![],
            readable: vec![],
            without_variables: vec![],
            unix_sockets: vec![],
            network: false,
            only_hosts: None,
        }
    }

    /// What the system counted decides, and the words only say what it was about.
    #[test]
    fn the_network_is_the_reason_when_something_wanted_out() {
        let folder = tempfile::tempdir().unwrap();
        let sandbox = held(&[folder.path()]);
        let says =
            |said: &str, code, tried| because_of_the_sandbox(said, code, tried, folder.path(), &sandbox);
        let sure =
            |said: Option<String>| said.is_some_and(|said| said.contains("failed because of the sandbox"));
        let push = "fatal: unable to access 'https://github.com/a/b/': Could not resolve host: github.com\n";
        let told = says(push, 128, Some(true)).unwrap();
        assert!(
            told.ends_with("call it again with unconfined_reason, and name github.com in it.]"),
            "{told}"
        );
        for said in [
            push,
            "fatal: unable to access 'http://git.example.com:8418/a/': Failed to connect to git.example.com port 8418 \
             after 0 ms: Couldn't connect to server\n",
            "ssh: Could not resolve hostname github.com: Temporary failure in name resolution\n",
            "TypeError: fetch failed\n",
        ] {
            assert!(sure(says(said, 1, Some(true))), "{said}");
            // `git push | tail -3` ends well.
            assert!(says(said, 0, Some(true)).unwrap().starts_with("[A part of this failed"), "{said}");
            // A log that says so, or a server of this computer that isn't there.
            assert_eq!(says(said, 1, Some(false)), None, "{said}");
            assert_eq!(says(said, 0, Some(false)), None, "{said}");
            // Nobody counts: the exit code has to speak for it.
            assert!(sure(says(said, 1, None)), "{said}");
            assert_eq!(says(said, 0, None), None, "{said}");
        }
        assert_eq!(says("2 tests failed\n", 1, Some(true)), None, "it failed for something else");
        let here = "curl: (7) Failed to connect to localhost port 9 after 0 ms: Couldn't connect to server\n";
        assert!(!sure(says(here, 7, None)), "a command on a Mac may reach it");
        assert_eq!(because_of_the_sandbox(push, 128, Some(true), folder.path(), &Confinement::None), None);
        let Confinement::Sandbox { writable, .. } = held(&[folder.path()]) else { unreachable!() };
        let some_hosts = Confinement::Sandbox {
            writable,
            unreadable: vec![],
            read_only: vec![],
            readable: vec![],
            without_variables: vec![],
            unix_sockets: vec![],
            network: true,
            only_hosts: None,
        };
        let told = because_of_the_sandbox(push, 128, None, folder.path(), &some_hosts).unwrap();
        assert!(told.starts_with("[This may be the sandbox"), "{told}");
    }

    #[test]
    fn a_place_is_the_reason_when_only_the_command_cannot_write_there() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let (project, far) = (root.join("project"), root.join("far r.git"));
        for folder in [&project, &far] {
            std::fs::create_dir(folder).unwrap();
        }
        let sandbox = held(&[&project]);
        let says = |said: &str, code| because_of_the_sandbox(said, code, Some(false), &project, &sandbox);
        let far = far.display();
        for said in [
            format!(
                "error: {OF_GIT}: unable to create temporary object directory\nTo {far}\n ! [remote rejected] main\n"
            ),
            format!(
                "error: {OF_GIT}: unable to start object transaction\nTo {far}\n ! [remote rejected] main\n"
            ),
            format!("touch: cannot touch '{far}/new/x': Read-only file system\n"),
            format!("mkdir: {far}/x: Operation not permitted\n"),
            "sh: 1: cannot create '../far r.git/x': Read-only file system\n".to_owned(),
            format!("Error: EROFS: read-only file system, open '{far}/x'\n"),
        ] {
            let told = says(&said, 1).unwrap();
            assert!(
                told.contains("failed because of the sandbox") && told.contains("far r.git"),
                "{said}{told}"
            );
        }
        // Nobody may write there, or the command may.
        for said in [
            "touch: cannot touch '/proc/x': Permission denied\n".to_owned(),
            format!("rm: cannot remove '{}/a': Operation not permitted\n", project.display()),
            "make: Permission denied\n".to_owned(),
        ] {
            assert!(says(&said, 1).unwrap().starts_with("[This may be the sandbox"), "{said}");
            assert_eq!(says(&said, 0), None, "{said}");
        }
        assert_eq!(says("2 tests failed\n", 1), None);
    }
}
