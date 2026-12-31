use std::{
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    time::Duration,
};

/// The process namespace of one command. When its first process ends, the system ends all others,
/// also those that went into a session of their own.
#[derive(Debug)]
pub struct Space {
    /// Means this very process, also when its number is used again.
    first: OwnedFd,
    /// Also the number of the process group the command starts in.
    pub group: i32,
}

impl Space {
    pub fn open(pid: i32) -> io::Result<Self> {
        // SAFETY: the new number is ours alone.
        let first = unsafe {
            let fd = super::check(libc::syscall(libc::SYS_pidfd_open, pid, 0))?;
            OwnedFd::from_raw_fd(fd as i32)
        };
        Ok(Self { first, group: pid })
    }

    pub fn is_alive(&self) -> bool {
        self.is_alive_after(Duration::ZERO)
    }

    /// Comes back as soon as it has ended, and at the latest after this time.
    pub fn is_alive_after(&self, longest: Duration) -> bool {
        let mut poll = libc::pollfd { fd: self.first.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let longest = i32::try_from(longest.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one entry, which outlives the call.
        unsafe { libc::poll(&raw mut poll, 1, longest) == 0 }
    }

    pub fn kill(&self) {
        // SAFETY: a signal to a process we hold on to. One that has ended is no error.
        unsafe {
            let nothing = std::ptr::null::<libc::siginfo_t>();
            libc::syscall(libc::SYS_pidfd_send_signal, self.first.as_raw_fd(), libc::SIGKILL, nothing, 0);
        }
    }
}
