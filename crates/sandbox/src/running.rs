//! A command that runs, and everything it started.

use std::{
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::process::ExitStatusExt,
    },
    process::ExitStatus,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use blinkcode_api::{CommandError, CommandOutput, LetGo, RunningCommand, Stream, Unreached};
use blinkcode_protocol::Secret;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, unix::AsyncFd},
    net::unix::pipe,
    process::Child,
    sync::{
        Notify,
        mpsc::{Receiver, Sender, channel},
    },
    task::JoinHandle,
    time::{Instant, sleep},
};

use crate::{folders::Temporary, guard::Ticket, proxy::Pass, spawn, system};

const CHUNK: usize = 64 * 1024;
const CHUNKS_WAITING: usize = 16;
/// The system ends a killed process within this time, unless it is stuck in a driver or on a
/// disk that doesn't answer.
const LONGEST_DEATH: Duration = Duration::from_secs(1);
/// Dropping can't take that long, because it holds up a thread. It takes a millisecond or two.
const LONGEST_DROP: Duration = Duration::from_millis(200);
/// Between two looks at whether something has ended, where the system doesn't tell.
pub const PAUSE: Duration = Duration::from_millis(1);

/// Our ends of what a command reads and prints.
pub struct Ends {
    output: Receiver<CommandOutput>,
    input: Input,
    detached: Arc<AtomicBool>,
    /// Those who read its pipes, and how they are told to stop and give them back.
    readers: Vec<JoinHandle<Option<pipe::Receiver>>>,
    stop_reading: Arc<Notify>,
}

enum Input {
    Pipe(pipe::Sender),
    Terminal(Arc<Terminal>),
}

impl Ends {
    /// Also gives the ends of the command: input, output and errors.
    pub fn new(terminal: Option<(u16, u16)>) -> io::Result<(Self, [OwnedFd; 3])> {
        let (sender, output) = channel(CHUNKS_WAITING);
        let detached = Arc::<AtomicBool>::default();
        if let Some((rows, columns)) = terminal {
            let (ours, theirs) = spawn::terminal(rows, columns)?;
            let ours = Arc::new(Terminal::new(ours)?);
            tokio::spawn(read_terminal(Arc::clone(&ours), sender, Arc::clone(&detached)));
            let theirs = [theirs.try_clone()?, theirs.try_clone()?, theirs];
            let (readers, stop_reading) = (Vec::new(), Arc::default());
            return Ok((
                Self { output, input: Input::Terminal(ours), detached, readers, stop_reading },
                theirs,
            ));
        }
        let (input_theirs, input) = spawn::pipe()?;
        let (out, out_theirs) = spawn::pipe()?;
        let (errors, errors_theirs) = spawn::pipe()?;
        let stop_reading = Arc::<Notify>::default();
        let mut readers = Vec::new();
        for (stream, from) in [(Stream::Out, out), (Stream::Err, errors)] {
            let from = pipe::Receiver::from_owned_fd(from)?;
            let (to, detached, stop) = (sender.clone(), Arc::clone(&detached), Arc::clone(&stop_reading));
            readers.push(tokio::spawn(read_pipe(stream, from, to, detached, stop)));
        }
        let input = Input::Pipe(pipe::Sender::from_owned_fd(input)?);
        Ok((
            Self { output, input, detached, readers, stop_reading },
            [input_theirs, out_theirs, errors_theirs],
        ))
    }
}

async fn read_pipe(
    stream: Stream,
    mut from: pipe::Receiver,
    to: Sender<CommandOutput>,
    detached: Arc<AtomicBool>,
    stop: Arc<Notify>,
) -> Option<pipe::Receiver> {
    let mut buffer = vec![0; CHUNK];
    loop {
        // Nothing is lost when this is told to stop: a read that didn't happen took nothing.
        let count = tokio::select! {
            biased;
            () = stop.notified() => return Some(from),
            count = from.read(&mut buffer) => count,
        };
        match count {
            Ok(count @ 1..) if pass_on(stream, &buffer[..count], &to, &detached).await => {}
            _ => return None,
        }
    }
}

async fn read_terminal(from: Arc<Terminal>, to: Sender<CommandOutput>, detached: Arc<AtomicBool>) {
    let mut buffer = vec![0; CHUNK];
    // Linux answers with an error when the last program that had it open is gone.
    while let Ok(count @ 1..) = from.read(&mut buffer).await {
        if !pass_on(Stream::Out, &buffer[..count], &to, &detached).await {
            break;
        }
    }
}

/// Waits for the reader when it is slow. Once nobody reads any more, a command that was let go
/// can still print; any other gets a broken pipe.
async fn pass_on(stream: Stream, bytes: &[u8], to: &Sender<CommandOutput>, detached: &AtomicBool) -> bool {
    to.send(CommandOutput { stream, bytes: bytes.to_vec() }).await.is_ok() || detached.load(Ordering::Acquire)
}

struct Terminal(AsyncFd<std::fs::File>);

impl Terminal {
    fn new(fd: OwnedFd) -> io::Result<Self> {
        // SAFETY: only changes a flag of a file we own.
        unsafe {
            let flags = libc::fcntl(fd.as_raw_fd(), libc::F_GETFL);
            if flags < 0 || libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        // SAFETY: the file stays open and the same for as long as this has it.
        Ok(Self(unsafe { AsyncFd::register(fd.into())? }))
    }

    async fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            if let Ok(done) = self.0.readable().await?.try_io(|file| file.get_ref().read(buffer)) {
                return done;
            }
        }
    }

    async fn write_all(&self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            if let Ok(done) = self.0.writable().await?.try_io(|file| file.get_ref().write(bytes)) {
                bytes = &bytes[done?..];
            }
        }
        Ok(())
    }

    /// The process group that reads what is typed.
    fn in_front(&self) -> Option<i32> {
        // SAFETY: only asks for a number.
        let group = unsafe { libc::tcgetpgrp(self.0.get_ref().as_raw_fd()) };
        (group > 1).then_some(group)
    }
}

pub struct Running {
    shell: Child,
    ends: Ends,
    /// The process group the shell started in.
    group: i32,
    /// Nothing is left, so the number of the group may belong to somebody else by now.
    gone: bool,
    walls: Option<system::Walls>,
    /// The temporary folder is there as long as a command may use it.
    temporary: Option<Arc<Temporary>>,
    /// Its way through the proxy.
    pass: Option<Pass>,
    /// It ends with us as long as this is there.
    ticket: Option<Ticket>,
}

impl Running {
    pub fn new(
        shell: Child,
        ends: Ends,
        walls: Option<(system::Walls, Arc<Temporary>)>,
        pass: Option<Pass>,
        ticket: Option<Ticket>,
    ) -> Self {
        let first = shell.id().and_then(|id| i32::try_from(id).ok()).unwrap_or_default();
        let (walls, temporary) = walls.unzip();
        let group = walls.as_ref().and_then(system::Walls::group).unwrap_or(first);
        Self { shell, ends, group, gone: first == 0, walls, temporary, pass, ticket }
    }

    /// The process groups that are ours.
    fn groups(&self) -> impl Iterator<Item = i32> + use<> {
        let front = match &self.ends.input {
            Input::Terminal(terminal) => terminal.in_front().filter(|front| *front != self.group),
            Input::Pipe(_) => None,
        };
        std::iter::once(self.group).chain(front)
    }

    fn signal(&self, signal: i32) -> bool {
        let mut reached = false;
        for group in self.groups() {
            // SAFETY: a signal to groups that are ours. One of them that is owned by another user,
            // such as `sudo`, is there all the same.
            let result = unsafe { libc::kill(-group, signal) };
            reached |= result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
        }
        reached
    }

    /// Whether something in our groups still runs. A process that has ended can be reached until its
    /// parent takes note, and for an orphan that is the first process of the system. In a container
    /// that is often a program that never does.
    fn has_living(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            let has_living = || {
                let living = living_groups()?;
                Some(self.groups().any(|group| living.contains(&group)))
            };
            // One that starts another and ends could slip through a single look.
            has_living().unwrap_or(true) || has_living().unwrap_or(true)
        }
        #[cfg(not(target_os = "linux"))]
        true
    }

    /// From now on dropping it ends nothing.
    fn stay(&mut self) {
        self.ticket = None;
        self.pass.iter().for_each(Pass::end);
        self.ends.detached.store(true, Ordering::Release);
        if let Some(temporary) = &self.temporary {
            temporary.keep.store(true, Ordering::Release);
        }
    }

    fn kill(&mut self) {
        if self.is_alive() {
            self.signal(libc::SIGKILL);
            if let Some(walls) = &self.walls {
                walls.kill();
            }
        }
    }

    async fn is_gone_within(&mut self, time: Duration) -> bool {
        let (end, mut pause) = (Instant::now() + time, PAUSE);
        while self.is_alive() {
            if Instant::now() >= end {
                return false;
            }
            sleep(pause).await;
            pause = (pause * 2).min(Duration::from_millis(20));
        }
        true
    }
}

#[async_trait::async_trait]
impl RunningCommand for Running {
    fn output(&mut self) -> &mut Receiver<CommandOutput> {
        &mut self.ends.output
    }

    async fn write(&mut self, input: &[u8]) -> Result<(), CommandError> {
        let done = match &mut self.ends.input {
            Input::Pipe(pipe) => pipe.write_all(input).await,
            Input::Terminal(terminal) => terminal.write_all(input).await,
        };
        done.map_err(|error| CommandError::Io(format!("the command takes no input: {error}")))
    }

    async fn stop(&mut self, grace: Duration) -> Result<(), CommandError> {
        if !self.is_alive() {
            return Ok(());
        }
        self.signal(libc::SIGTERM);
        // One that is paused sees the signal only when it goes on.
        self.signal(libc::SIGCONT);
        if self.is_gone_within(grace).await {
            return Ok(());
        }
        self.kill();
        if self.is_gone_within(LONGEST_DEATH).await {
            return Ok(());
        }
        Err(CommandError::Io("it was killed, but the system has not ended it yet".into()))
    }

    async fn wait(&mut self) -> Result<i32, CommandError> {
        let status = self.shell.wait().await;
        status.map(code).map_err(|error| CommandError::Io(format!("the command got lost: {error}")))
    }

    fn is_alive(&mut self) -> bool {
        if self.gone {
            return false;
        }
        // Asking also clears away a shell that has ended, which would count as alive otherwise.
        let shell_runs = matches!(self.shell.try_wait(), Ok(None));
        let alive = shell_runs
            || self
                .walls
                .as_ref()
                .and_then(system::Walls::is_alive)
                .unwrap_or_else(|| self.signal(0) && self.has_living());
        self.gone = !alive;
        if self.gone {
            self.pass.iter().for_each(Pass::end);
            self.ticket = None;
        }
        alive
    }

    fn detach(mut self: Box<Self>) {
        self.stay();
    }

    fn refused_hosts(&self) -> Vec<String> {
        self.pass.as_ref().map(Pass::refused).unwrap_or_default()
    }

    fn unreached_hosts(&self) -> Vec<(String, Unreached)> {
        self.pass.as_ref().map(Pass::unreached).unwrap_or_default()
    }

    fn own_secrets(&self) -> Vec<Secret> {
        self.pass.as_ref().map(Pass::secrets).unwrap_or_default()
    }

    async fn let_go(mut self: Box<Self>) -> Option<LetGo> {
        // The end of a terminal ends what runs in it.
        if matches!(self.ends.input, Input::Terminal(_)) {
            return None;
        }
        let group = u32::try_from(self.group).ok().filter(|_| self.is_alive());
        let (mut pipes, mut unread) = (Vec::new(), Vec::new());
        for mut reader in std::mem::take(&mut self.ends.readers) {
            // One permit for each, whether or not it waits right now.
            self.ends.stop_reading.notify_one();
            let pipe = loop {
                tokio::select! {
                    pipe = &mut reader => break pipe.ok().flatten(),
                    // It may wait for room.
                    Some(chunk) = self.ends.output.recv() => unread.push(chunk),
                }
            };
            pipes.extend(pipe.and_then(|pipe| pipe.into_blocking_fd().ok()));
        }
        while let Ok(chunk) = self.ends.output.try_recv() {
            unread.push(chunk);
        }
        if group.is_none() && pipes.is_empty() {
            return None;
        }
        self.stay();
        let print_to = Box::new(move |file: std::fs::File| {
            pipes.into_iter().try_for_each(|pipe| spawn::copy_on(pipe, file.try_clone()?))
        });
        Some(LetGo { group, unread, print_to })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.ends.detached.load(Ordering::Acquire) {
            return;
        }
        self.kill();
        // Whoever dropped it may want the port or the file it had.
        let end = std::time::Instant::now() + LONGEST_DROP;
        while self.is_alive() {
            let left = end.saturating_duration_since(std::time::Instant::now());
            match &self.walls {
                _ if left.is_zero() => return,
                Some(walls) => walls.pause(left),
                None => std::thread::sleep(PAUSE),
            }
        }
    }
}

/// The groups of all processes that haven't ended. `None` where the system doesn't show them all.
#[cfg(target_os = "linux")]
fn living_groups() -> Option<std::collections::HashSet<i32>> {
    let mut groups = std::collections::HashSet::new();
    // Hidden ones of other people, such as `sudo`, would seem to have ended.
    std::fs::read_to_string("/proc/1/stat").ok()?;
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        if !entry.file_name().as_encoded_bytes().iter().all(u8::is_ascii_digit) {
            continue;
        }
        // It ended while we looked.
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { continue };
        // The name in brackets can hold anything, brackets and spaces too.
        let mut fields = stat.rsplit_once(')').map_or("", |(_, rest)| rest).split_whitespace();
        let (state, group, threads) = (fields.next(), fields.nth(1), fields.nth(14));
        // One whose first thread has ended looks the same, while the others go on.
        let has_threads = threads.and_then(|threads| threads.parse::<u32>().ok()).is_none_or(|n| n > 1);
        if !matches!(state, Some("Z" | "X")) || has_threads {
            groups.extend(group.and_then(|group| group.parse::<i32>().ok()));
        }
    }
    Some(groups)
}

fn code(status: ExitStatus) -> i32 {
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or_default())
}
