//! Starting a program with the right files, in a session of its own.

use std::{
    ffi::{OsStr, OsString},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{fs::MetadataExt, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::Stdio,
};

use blinkcode_api::{Start as _, keeps_to_itself};
use tokio::process::{Child, Command};

/// In a sandbox the command says here that it starts. Its input, output and errors follow under
/// the next three numbers, because until then the usual ones belong to the program that builds
/// the sandbox.
pub const STATUS: i32 = 3;
/// Above the numbers a program is given, so that moving one never overwrites another.
const FIRST_OF_OURS: i32 = 64;

#[derive(Default)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub environment: Vec<(OsString, OsString)>,
    /// Where it starts.
    pub folder: PathBuf,
    /// Files the program finds under these numbers.
    pub keep: Vec<(OwnedFd, i32)>,
    /// Under which number it finds its terminal, if it should take it on as its own.
    pub terminal: Option<i32>,
    /// How it notes itself before it starts.
    pub noted: Option<crate::guard::InChild>,
    /// Namespaces to go into first, in this order.
    #[cfg(target_os = "linux")]
    pub namespaces: Vec<OwnedFd>,
}

impl Launch {
    /// Everything else we have open stays with us. A folder that somebody left open would
    /// otherwise be a way around every wall.
    pub fn start(self, stdio: [OwnedFd; 3]) -> io::Result<Child> {
        let Self { program, args, environment, folder, keep, terminal, noted, .. } = self;
        #[cfg(target_os = "linux")]
        let namespaces = self.namespaces;
        // One that has the number of another, or already its own, would be lost on the way.
        let keep = keep.into_iter().map(|(ours, theirs)| Ok((high(ours)?, theirs)));
        let keep = keep.collect::<io::Result<Vec<_>>>()?;
        close_on_exec()?;
        let [input, output, errors] = stdio;
        let mut command = std::process::Command::new(program);
        command.args(args).env_clear().envs(environment).current_dir(folder);
        command.stdin(Stdio::from(input)).stdout(Stdio::from(output)).stderr(Stdio::from(errors));
        // Before what follows, which hands some of ours over.
        keeps_to_itself(&mut command);
        // SAFETY: between fork and exec only calls that are allowed there, and no allocation.
        unsafe {
            command.pre_exec(move || {
                // Without a terminal of ours nothing can ask a question over our screen.
                check(libc::setsid())?;
                if let Some(noted) = &noted {
                    noted.write();
                }
                #[cfg(target_os = "linux")]
                for namespace in &namespaces {
                    join(namespace.as_raw_fd())?;
                }
                for (ours, theirs) in &keep {
                    check(libc::dup2(ours.as_raw_fd(), *theirs))?;
                }
                if let Some(terminal) = terminal {
                    check(libc::ioctl(terminal, libc::TIOCSCTTY as _, 0))?;
                }
                // The memory of a crashed program may hold secrets.
                let mut cores = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                check(libc::getrlimit(libc::RLIMIT_CORE, &raw mut cores))?;
                cores.rlim_cur = 0;
                check(libc::setrlimit(libc::RLIMIT_CORE, &raw const cores))
            });
        }
        #[expect(clippy::disallowed_methods, reason = "it keeps to itself but for what is handed over")]
        Command::from(command).spawn()
    }
}

/// Starts `command` once the walls are up: says so, then hands over with the real files.
pub fn entrance(sh: &str, command: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    const SCRIPT: &str = r#"printf . >&3 && exec "$0" "$@" <&4 >&5 2>&6 3>&- 4<&- 5>&- 6>&-"#;
    [sh, "-c", SCRIPT].into_iter().map(OsString::from).chain(command).collect()
}

/// Goes into a namespace. That works only for a process with one thread, as after a fork.
#[cfg(target_os = "linux")]
pub fn join(namespace: i32) -> io::Result<()> {
    // SAFETY: the call takes a number and changes only this process.
    check(unsafe { libc::setns(namespace, 0) })
}

pub fn check(result: libc::c_int) -> io::Result<()> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The end to read from and the end to write to.
pub fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (from, to) = std::io::pipe()?;
    Ok((from.into(), to.into()))
}

/// Our end of a new terminal, and the end of the command.
pub fn terminal(rows: u16, columns: u16) -> io::Result<(OwnedFd, OwnedFd)> {
    let mut size = libc::winsize { ws_row: rows.max(1), ws_col: columns.max(1), ws_xpixel: 0, ws_ypixel: 0 };
    let (mut ours, mut theirs) = (-1, -1);
    let nothing = std::ptr::null_mut();
    // SAFETY: the call fills in both numbers, and they are ours alone from then on.
    let (ours, theirs) = unsafe {
        check(libc::openpty(&raw mut ours, &raw mut theirs, nothing, nothing.cast(), &raw mut size))?;
        (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs))
    };
    set_close_on_exec(ours.as_raw_fd());
    set_close_on_exec(theirs.as_raw_fd());
    Ok((ours, theirs))
}

/// Starts a small program that writes whatever comes out of a pipe into a file, from where we stopped, for
/// as long as anybody has the other end, also when we have ended. It gets these two and nothing else we have
/// open, no variables and no arguments, so there is nothing a command could make it do.
pub fn copy_on(from: OwnedFd, to: std::fs::File) -> io::Result<()> {
    close_on_exec()?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut last = io::Error::new(io::ErrorKind::NotFound, "there is no `cat`");
    for program in cats(&path, std::env::current_dir().ok().as_deref()) {
        let mut command = std::process::Command::new(program);
        command.stdin(from.try_clone()?).stdout(to.try_clone()?).stderr(Stdio::null());
        command.env_clear().current_dir("/");
        // SAFETY: the call is allowed between fork and exec. With a session of its own, no signal that is
        // meant for us or for the command reaches it.
        unsafe {
            command.pre_exec(|| check(libc::setsid()));
        }
        match command.start() {
            Ok(_) => return Ok(()),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// It runs outside the sandbox. So from `PATH`, which NixOS needs, comes only one that belongs to the system:
/// a project can have a folder of programs there, and the agent can write to it.
fn cats(path: &OsStr, cwd: Option<&Path>) -> Vec<PathBuf> {
    let is_of_the_system = |program: &PathBuf| {
        let Ok(real) = program.canonicalize() else { return false };
        let Ok(about) = real.metadata() else { return false };
        about.uid() == 0 && about.mode() & 0o022 == 0 && !cwd.is_some_and(|cwd| real.starts_with(cwd))
    };
    let named = std::env::split_paths(path).filter(|folder| folder.is_absolute());
    let named = named.map(|folder| folder.join("cat")).filter(is_of_the_system);
    let usual = ["/bin/cat", "/usr/bin/cat"].map(PathBuf::from).into_iter().filter(|cat| cat.is_file());
    usual.chain(named).collect()
}

fn high(fd: OwnedFd) -> io::Result<OwnedFd> {
    // SAFETY: the new number is ours alone.
    unsafe {
        let new = libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, FIRST_OF_OURS);
        check(new)?;
        Ok(OwnedFd::from_raw_fd(new))
    }
}

/// Marks what a library, or the program that started us, left open for our children.
pub fn close_on_exec() -> io::Result<()> {
    let open: Vec<i32> = std::fs::read_dir("/dev/fd")?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|fd| *fd > 2)
        .collect();
    open.into_iter().for_each(set_close_on_exec);
    Ok(())
}

fn set_close_on_exec(fd: i32) {
    // SAFETY: only sets a flag. The number may have been closed since, which is as good.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
            libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
}

#[cfg(target_os = "macos")]
pub fn name_of_terminal(terminal: &OwnedFd) -> io::Result<PathBuf> {
    let mut name = [0; 128];
    // SAFETY: the buffer is as long as we say, and ends with a zero byte when the call succeeds.
    let name = unsafe {
        let result = libc::ttyname_r(terminal.as_raw_fd(), name.as_mut_ptr(), name.len());
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        std::ffi::CStr::from_ptr(name.as_ptr())
    };
    Ok(PathBuf::from(name.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Seek, Write},
        os::unix::fs::PermissionsExt,
    };

    /// What writes on for a command is started outside the sandbox, so it is never one of the project.
    #[test]
    fn only_a_cat_of_the_system_writes_on() {
        let project = tempfile::tempdir().unwrap();
        let project = project.path().canonicalize().unwrap();
        let planted = project.join("cat");
        std::fs::write(&planted, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o755)).unwrap();
        let usual = cats(OsStr::new(""), None);
        assert!(!usual.is_empty());
        let path = std::env::join_paths([&project, Path::new("bin"), Path::new("/bin")]).unwrap();
        let found = cats(&path, Some(&project));
        assert_eq!(found, [&*usual, &["/bin/cat".into()]].concat());
    }

    /// Which numbers are free depends on who started us, so any may be any other's target.
    #[tokio::test]
    async fn files_arrive_whatever_their_numbers_were() {
        let text = |text: &str| {
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(text.as_bytes()).unwrap();
            file.rewind().unwrap();
            OwnedFd::from(file)
        };
        let (a, b, c) = (text("a"), text("b"), text("c"));
        let (at, bt, ct) = (a.as_raw_fd(), b.as_raw_fd(), c.as_raw_fd());
        let nothing = || OwnedFd::from(std::fs::File::open("/dev/null").unwrap());
        let (mut said, output) = std::io::pipe().unwrap();
        let launch = Launch {
            program: "/bin/bash".into(),
            args: ["-c".into(), format!("cat <&{bt} <&{at}; cat <&{at}; cat <&{bt}; cat <&{ct}").into()]
                .into(),
            environment: vec![("PATH".into(), "/usr/bin:/bin".into())],
            folder: "/".into(),
            // The first two change places, and the third stays where it is.
            keep: vec![(a, bt), (b, at), (c, ct)],
            ..Launch::default()
        };
        let mut child = launch.start([nothing(), output.into(), nothing()]).unwrap();
        assert!(child.wait().await.unwrap().success());
        let mut all = String::new();
        said.read_to_string(&mut all).unwrap();
        assert_eq!(all, "bac");
    }
}
