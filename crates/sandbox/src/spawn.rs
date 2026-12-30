//! Starting a program with the right files, in a session of its own.

use std::{
    ffi::OsString,
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::CommandExt,
    },
    path::{Path, PathBuf},
    process::Stdio,
};

use tokio::process::{Child, Command};

/// In a sandbox the command says here that it starts. Its input, output and errors follow under
/// the next three numbers, because until then the usual ones belong to the program that builds
/// the sandbox.
pub const STATUS: i32 = 3;
/// Above the numbers a program is given, so that moving one never overwrites another.
const FIRST_OF_OURS: i32 = 64;

pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub environment: Vec<(OsString, OsString)>,
    /// Files the program finds under these numbers.
    pub keep: Vec<(OwnedFd, i32)>,
    /// Under which number it finds its terminal, if it should take it on as its own.
    pub terminal: Option<i32>,
}

impl Launch {
    /// Everything else we have open stays with us. A folder that somebody left open would
    /// otherwise be a way around every wall.
    pub fn start(self, folder: &Path, stdio: [OwnedFd; 3]) -> io::Result<Child> {
        let Self { program, args, environment, keep, terminal } = self;
        close_on_exec()?;
        let [input, output, errors] = stdio;
        let mut command = std::process::Command::new(program);
        command.args(args).env_clear().envs(environment).current_dir(folder);
        command.stdin(Stdio::from(input)).stdout(Stdio::from(output)).stderr(Stdio::from(errors));
        // SAFETY: between fork and exec only calls that are allowed there, and no allocation.
        unsafe {
            command.pre_exec(move || {
                // Without a terminal of ours nothing can ask a question over our screen.
                check(libc::setsid())?;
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
        Command::from(command).spawn()
    }
}

/// Starts `command` once the walls are up: says so, then hands over with the real files.
pub fn entrance(sh: &str, command: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    const SCRIPT: &str = r#"printf . >&3 && exec "$0" "$@" <&4 >&5 2>&6 3>&- 4<&- 5>&- 6>&-"#;
    [sh, "-c", SCRIPT].into_iter().map(OsString::from).chain(command).collect()
}

fn check(result: libc::c_int) -> io::Result<()> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The end to read from and the end to write to.
pub fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (from, to) = std::io::pipe()?;
    Ok((high(from.into())?, high(to.into())?))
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
    Ok((high(ours)?, high(theirs)?))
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
fn close_on_exec() -> io::Result<()> {
    let open: Vec<i32> = std::fs::read_dir("/dev/fd")?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|fd| *fd > 2)
        .collect();
    for fd in open {
        // SAFETY: only sets a flag. The number may have been closed since, which is as good.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
    Ok(())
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
