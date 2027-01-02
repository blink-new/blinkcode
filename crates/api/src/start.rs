//! The only place that starts programs.
//!
//! **Nobody gets what isn't theirs.** macOS can't open a pipe or a socket and keep it from our children in one step. A
//! program that another thread starts in between would take it along, and as long as that one lives, whoever reads from
//! the pipe waits for an end that never comes. So there each child itself gives up all but its input, output and
//! errors, right before it becomes the program. It doesn't matter then who opened something, or when. Linux and
//! Windows do it in one step.

use std::io;

/// Starts a program. The ways of the standard library and of tokio past this are forbidden by Clippy.
pub trait Start {
    type Child;

    fn start(&mut self) -> io::Result<Self::Child>;
}

impl Start for std::process::Command {
    type Child = std::process::Child;

    #[expect(clippy::disallowed_methods, reason = "this is the place")]
    fn start(&mut self) -> io::Result<Self::Child> {
        keeps_to_itself(self);
        self.spawn()
    }
}

impl Start for tokio::process::Command {
    type Child = tokio::process::Child;

    #[expect(clippy::disallowed_methods, reason = "this is the place")]
    fn start(&mut self) -> io::Result<Self::Child> {
        keeps_to_itself(self.as_std_mut());
        self.spawn()
    }
}

/// For a program that a library starts for us: it will have its input, output and errors, and nothing else of ours.
/// What is to be handed over under another number has to come after this.
#[cfg(target_os = "macos")]
pub fn keeps_to_itself(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt as _;

    const NOTHING: libc::proc_fdinfo = libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 };
    const EACH: usize = size_of::<libc::proc_fdinfo>();
    /// Made before the child, which may not ask for memory. Who has more open is looked through number by number.
    const USUAL: usize = 1024;

    fn give_up(fd: i32) {
        // SAFETY: only sets a flag, and is allowed between fork and exec. A number that isn't open is an error, which
        // is as good.
        unsafe {
            if fd > 2 {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
        }
    }

    let mut open = vec![NOTHING; USUAL];
    // SAFETY: both calls go straight to the system, and nothing here allocates or takes a lock.
    unsafe {
        command.pre_exec(move || {
            let room = open.len() * EACH;
            let size = libc::proc_pidinfo(
                libc::getpid(),
                libc::PROC_PIDLISTFDS,
                0,
                open.as_mut_ptr().cast(),
                libc::c_int::try_from(room).unwrap_or(libc::c_int::MAX),
            );
            match usize::try_from(size) {
                Ok(size @ 1..) if size < room => {
                    open.iter().take(size / EACH).for_each(|one| give_up(one.proc_fd));
                }
                _ => (3..libc::getdtablesize()).for_each(give_up),
            }
            Ok(())
        });
    }
}

#[cfg(not(target_os = "macos"))]
pub fn keeps_to_itself(_: &mut std::process::Command) {}
