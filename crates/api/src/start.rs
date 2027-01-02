//! The only place that starts programs, and how to wait for what they print.
//!
//! **Nobody gets what isn't theirs.** macOS can't open a pipe or a socket and keep it from our children in one step. A
//! program that another thread starts in between would take it along, and as long as that one lives, whoever reads from
//! the pipe waits for an end that never comes. So there each child itself gives up all but its input, output and
//! errors, right before it becomes the program. It doesn't matter then who opened something, or when. Linux and
//! Windows do it in one step.
//!
//! **Nobody waits for the end of a pipe alone.** What a program starts can go on with its output in hand. Once the
//! program itself has ended, all that it wrote is there to be read.

use std::{
    io,
    process::{ExitStatus, Output, Stdio},
    time::{Duration, Instant},
};

use tokio::io::{AsyncRead, AsyncReadExt};

/// How long the last words of what a program started may take to arrive, once it has ended itself. On Windows nobody can
/// look whether the pipe is empty, and a busy computer may take a while to hand over what the program itself wrote.
const LAST_WORDS: Duration = Duration::from_millis(if cfg!(windows) { 2_000 } else { 200 });
/// No pipe holds more at once. What goes on writing for ever would otherwise be read for ever.
#[cfg(unix)]
const WHOLE_PIPE: usize = 1 << 20;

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
    /// What others can open until the child looks, beside what is open now.
    const TO_SPARE: usize = 1024;
    /// Where no list is to be had, each number is looked at. Some shells allow any number of files, and then the system's
    /// own border is so high that every start would take long.
    const LAST: i32 = 1 << 16;

    fn give_up(fd: i32) {
        // SAFETY: only sets a flag, and is allowed between fork and exec. A number that isn't open is an error, which
        // is as good.
        unsafe {
            if fd > 2 {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
        }
    }

    // Made before the child, which may not ask for memory.
    // SAFETY: without a place for the list the system only says how large it would be.
    let now =
        unsafe { libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    let mut open = vec![NOTHING; usize::try_from(now).unwrap_or(0) / EACH + TO_SPARE];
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
                _ => (3..libc::getdtablesize().min(LAST)).for_each(give_up),
            }
            Ok(())
        });
    }
}

#[cfg(not(target_os = "macos"))]
pub fn keeps_to_itself(_: &mut std::process::Command) {}

/// What a program prints, where `command` has pipes for it, and how it ends. Dropping this ends the program only when
/// the command says so.
pub async fn output(command: &mut tokio::process::Command) -> io::Result<Output> {
    output_of(command.start()?, usize::MAX).await
}

/// The same of a program that runs already. Of more than `most` bytes the rest is read and thrown away, so that no full
/// pipe holds it up.
pub async fn output_of(mut child: tokio::process::Child, most: usize) -> io::Result<Output> {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let status = {
        let reading =
            async { tokio::join!(take(&mut out, &mut stdout, most), take(&mut err, &mut stderr, most)) };
        tokio::pin!(reading);
        let mut has_all = false;
        let status = loop {
            tokio::select! {
                status = child.wait() => break status?,
                _ = &mut reading, if !has_all => has_all = true,
            }
        };
        if !has_all {
            tokio::time::timeout(LAST_WORDS, &mut reading).await.ok();
        }
        status
    };
    #[cfg(unix)]
    {
        let out = out.and_then(|pipe| pipe.into_owned_fd().ok());
        let err = err.and_then(|pipe| pipe.into_owned_fd().ok());
        for (pipe, into) in [(out, &mut stdout), (err, &mut stderr)] {
            pipe.into_iter().for_each(|pipe| what_is_there(pipe, into, most));
        }
    }
    Ok(Output { status, stdout, stderr })
}

/// Until its end. What was read is in `into` also when nobody waits for that.
async fn take(from: &mut Option<impl AsyncRead + Unpin>, into: &mut Vec<u8>, most: usize) {
    let Some(from) = from else { return };
    // Not in the task itself: whoever waits for it would carry it along, and a stack has an end.
    let mut piece = vec![0; 8192];
    // What was read before an error is still worth showing.
    while let Ok(count @ 1..) = from.read(&mut piece).await {
        keep(&piece[..count], into, most);
    }
}

fn keep(piece: &[u8], into: &mut Vec<u8>, most: usize) {
    let room = most.saturating_sub(into.len());
    into.extend_from_slice(&piece[..piece.len().min(room)]);
}

/// Without waiting. A program that has ended wrote nothing that isn't there by now, so nothing of it is lost, however
/// busy the computer is.
#[cfg(unix)]
fn what_is_there(pipe: std::os::fd::OwnedFd, into: &mut Vec<u8>, most: usize) {
    use std::io::Read as _;

    if rustix::io::ioctl_fionbio(&pipe, true).is_err() {
        return;
    }
    let (mut pipe, mut piece, mut read) = (std::fs::File::from(pipe), vec![0; 8192], 0);
    while read < WHOLE_PIPE {
        match pipe.read(&mut piece) {
            Ok(count @ 1..) => {
                read += count;
                keep(&piece[..count], into, most);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            _ => return,
        }
    }
}

/// The same for a thread that may wait. `None`: it took longer than `time`, and was ended.
pub fn output_within(
    command: &mut std::process::Command,
    input: Option<Vec<u8>>,
    time: Duration,
) -> io::Result<Option<Output>> {
    use std::io::Write as _;

    command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.start()?;
    let started = Instant::now();
    // All pipes are served while it runs, so that a full one can't hold it up.
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input) {
        // When it ends early, its own message says why.
        std::thread::spawn(move || pipe.write_all(&input).ok());
    }
    let mut pipes = Pipes::of(&mut child)?;
    let status = loop {
        pipes.wait(Duration::from_millis(2));
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > time {
            // It may have ended by itself in between.
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
    };
    Ok(Some(pipes.end(status)))
}

/// What comes out of a program, and what of it has arrived.
#[cfg(unix)]
struct Pipes([(Option<std::fs::File>, Vec<u8>); 2]);

#[cfg(unix)]
impl Pipes {
    fn of(child: &mut std::process::Child) -> io::Result<Self> {
        let out = child.stdout.take().map(std::os::fd::OwnedFd::from);
        let err = child.stderr.take().map(std::os::fd::OwnedFd::from);
        for pipe in [&out, &err].into_iter().flatten() {
            rustix::io::ioctl_fionbio(pipe, true)?;
        }
        Ok(Self([out, err].map(|pipe| (pipe.map(Into::into), Vec::new()))))
    }

    /// Reads what is there. When nothing is, it waits for something, or this long.
    fn wait(&mut self, time: Duration) {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};

        let open = self.0.iter().filter_map(|(pipe, _)| pipe.as_ref());
        let mut open: Vec<PollFd<'_>> = open.map(|pipe| PollFd::new(pipe, PollFlags::IN)).collect();
        if open.is_empty() {
            // It has closed both, and can go on for long.
            return std::thread::sleep(time);
        }
        // An error is no end: the next look finds out.
        let _ = poll(&mut open, Timespec::try_from(time).ok().as_ref());
        self.read();
    }

    fn read(&mut self) {
        use std::io::Read as _;

        let mut piece = vec![0; 1 << 16];
        for (pipe, text) in &mut self.0 {
            let mut read = 0;
            while let Some(from) = pipe.as_mut().filter(|_| read < WHOLE_PIPE) {
                match from.read(&mut piece) {
                    Ok(count @ 1..) => {
                        read += count;
                        text.extend_from_slice(&piece[..count]);
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    // Its end, or an error. What was read before is still worth showing.
                    _ => *pipe = None,
                }
            }
        }
    }

    /// Once the program has ended.
    fn end(mut self, status: ExitStatus) -> Output {
        let until = Instant::now() + LAST_WORDS;
        // All that it wrote itself is there already. Only what it started can have more to say.
        self.read();
        while self.0.iter().any(|(pipe, _)| pipe.is_some()) && Instant::now() < until {
            self.wait(Duration::from_millis(10));
        }
        let [(_, stdout), (_, stderr)] = self.0;
        Output { status, stdout, stderr }
    }
}

/// Each pipe has a thread, because Windows can't wait for several.
#[cfg(windows)]
struct Pipes([Option<Reader>; 2]);

#[cfg(windows)]
struct Reader {
    text: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    thread: std::thread::JoinHandle<()>,
}

#[cfg(windows)]
impl Reader {
    fn new(mut pipe: impl io::Read + Send + 'static) -> Self {
        let text = std::sync::Arc::<std::sync::Mutex<Vec<u8>>>::default();
        let to = std::sync::Arc::clone(&text);
        let thread = std::thread::spawn(move || {
            let mut piece = vec![0; 1 << 16];
            while let Ok(count @ 1..) = pipe.read(&mut piece) {
                to.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .extend_from_slice(&piece[..count]);
            }
        });
        Self { text, thread }
    }

    fn so_far(&self) -> std::sync::MutexGuard<'_, Vec<u8>> {
        self.text.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(windows)]
impl Pipes {
    fn of(child: &mut std::process::Child) -> io::Result<Self> {
        Ok(Self([child.stdout.take().map(Reader::new), child.stderr.take().map(Reader::new)]))
    }

    fn wait(&mut self, time: Duration) {
        std::thread::sleep(time);
    }

    fn end(self, status: ExitStatus) -> Output {
        let [stdout, stderr] = self.0.map(|reader| {
            let Some(reader) = reader else { return Vec::new() };
            let (mut known, mut since) = (0, Instant::now());
            while !reader.thread.is_finished() && since.elapsed() < LAST_WORDS {
                std::thread::sleep(Duration::from_millis(2));
                let now = reader.so_far().len();
                if now != known {
                    (known, since) = (now, Instant::now());
                }
            }
            let mut text = reader.so_far();
            std::mem::take(&mut *text)
        });
        Output { status, stdout, stderr }
    }
}
