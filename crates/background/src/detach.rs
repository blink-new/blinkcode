//! Starting a program that goes on when the terminal is gone.

use std::{
    ffi::OsString,
    fs::OpenOptions,
    io::{self, Write},
    os::{
        fd::AsRawFd,
        unix::{fs::OpenOptionsExt, process::CommandExt},
    },
    path::Path,
    process::{Child, Command, Stdio},
};

/// Starts `program` in a session of the system of its own, so that neither a closed terminal nor
/// Ctrl+C reaches it. `first` is all it reads: what it has to know, and must not stand in its
/// arguments, where every program on this computer can read it. What it says comes through pipes
/// until it calls [`let_go`].
pub fn start(program: &Path, arguments: &[OsString], first: &[u8]) -> io::Result<Child> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // SAFETY: `setsid` may be called between fork and exec, and nothing else happens there.
    unsafe {
        command.pre_exec(|| if libc::setsid() == -1 { Err(io::Error::last_os_error()) } else { Ok(()) });
    }
    let mut child = command.spawn()?;
    if let Some(mut pipe) = child.stdin.take() {
        match pipe.write_all(first) {
            // It ended before it read. How, its exit code says.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
            other => other?,
        }
    }
    Ok(child)
}

/// The end of what whoever started us should hear. From now on output goes to the end of `log`,
/// which only this person can read.
pub fn let_go(log: &Path) -> io::Result<()> {
    let nothing = OpenOptions::new().read(true).open("/dev/null")?;
    let log = OpenOptions::new().append(true).create(true).mode(0o600).open(log)?;
    for (from, to) in [(&nothing, 0), (&log, 1), (&log, 2)] {
        // SAFETY: both are open, and nothing else owns the three standard ones.
        if unsafe { libc::dup2(from.as_raw_fd(), to) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
