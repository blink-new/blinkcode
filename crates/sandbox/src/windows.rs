//! Windows: commands run in the Bash of Git for Windows, and a job object holds all they start.
//! Nothing here confines a command, so one that has to be confined is refused.

use std::{
    ffi::c_void,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use blinkcode_api::{CommandError, CommandOutput, CommandRequest, Confinement, RunningCommand, Stream};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdin, Command},
    sync::mpsc::{Receiver, Sender, channel},
    time::{Instant, sleep},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
            QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        },
        Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME},
    },
};

const CHUNK: usize = 64 * 1024;
const CHUNKS_WAITING: usize = 16;
const LONGEST_DEATH: Duration = Duration::from_secs(1);
/// What a killed command ends with on the other systems: 128 and the number of the signal.
const KILLED: u32 = 137;

pub fn run(request: &CommandRequest, why: Option<&str>) -> Result<Running, CommandError> {
    if let Confinement::Sandbox { .. } = request.confinement {
        return Err(CommandError::Sandbox(why.unwrap_or_default().into()));
    }
    if request.terminal.is_some() {
        return Err(CommandError::Start("a command can't have a terminal on Windows yet".into()));
    }
    let bash = bash().ok_or_else(|| {
        CommandError::Start(
            "commands need the Bash of Git for Windows, which isn't installed. Get it from \
             https://git-scm.com/download/win"
                .into(),
        )
    })?;
    start(&bash, request).map_err(|error| CommandError::Start(error.to_string()))
}

/// The one beside `git.exe`. `bash.exe` in `System32` is another system, WSL, with other files.
fn bash() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path)
        .filter(|folder| folder.is_absolute() && folder.join("git.exe").is_file())
        // `Git\cmd` and `Git\bin`, or `Git\mingw64\bin` from inside its own shell.
        .flat_map(|folder| folder.ancestors().skip(1).take(2).map(Path::to_owned).collect::<Vec<_>>());
    let usual = ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"].iter().filter_map(|variable| {
        let folder = PathBuf::from(std::env::var_os(variable)?);
        Some(if *variable == "LOCALAPPDATA" { folder.join("Programs/Git") } else { folder.join("Git") })
    });
    let places = found.chain(usual).flat_map(|git| ["bin/bash.exe", "usr/bin/bash.exe"].map(|b| git.join(b)));
    places.into_iter().find(|bash| bash.is_file())
}

fn start(bash: &Path, request: &CommandRequest) -> io::Result<Running> {
    let job = Job::new()?;
    let mut command = Command::new(bash);
    // The space makes sure of quotes around it, or this Bash expands a `*` in it a second time.
    command.arg("-c").arg(format!(" {}", request.command));
    command.current_dir(&request.cwd);
    command.env_clear().envs(crate::environment::environment(&request.env, &request.cwd, None));
    command.envs(blinkcode_api::only_from_path());
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // It waits until it is in the job, so nothing it starts can be outside.
    command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    let mut shell = command.spawn()?;
    let process = shell.raw_handle().ok_or_else(|| io::Error::other("it ended before it began"))?;
    let started = job.take(process.cast()).and_then(|()| resume(shell.id().unwrap_or_default()));
    if let Err(error) = started {
        // Not in the job, perhaps, so it has to be ended by itself.
        let _ = shell.start_kill();
        return Err(error);
    }
    let (sender, output) = channel(CHUNKS_WAITING);
    if let Some(out) = shell.stdout.take() {
        tokio::spawn(read(Stream::Out, out, sender.clone()));
    }
    if let Some(errors) = shell.stderr.take() {
        tokio::spawn(read(Stream::Err, errors, sender));
    }
    Ok(Running { input: shell.stdin.take(), shell, output, job })
}

async fn read(stream: Stream, mut from: impl AsyncRead + Unpin, to: Sender<CommandOutput>) {
    let mut buffer = vec![0; CHUNK];
    while let Ok(count @ 1..) = from.read(&mut buffer).await {
        // Also when nobody listens: what was let go would end at a closed pipe. Everything else ends
        // with its job, and the pipe with it.
        let _ = to.send(CommandOutput { stream, bytes: buffer[..count].to_vec() }).await;
    }
}

pub struct Running {
    shell: Child,
    input: Option<ChildStdin>,
    output: Receiver<CommandOutput>,
    /// Closing it ends everything in it.
    job: Job,
}

#[async_trait::async_trait]
impl RunningCommand for Running {
    fn output(&mut self) -> &mut Receiver<CommandOutput> {
        &mut self.output
    }

    async fn write(&mut self, input: &[u8]) -> Result<(), CommandError> {
        let closed = || CommandError::Io("the command takes no input".into());
        self.input.as_mut().ok_or_else(closed)?.write_all(input).await.map_err(|_| closed())
    }

    /// Windows has no way to ask such a program to end, so there is no grace to give.
    async fn stop(&mut self, _grace: Duration) -> Result<(), CommandError> {
        self.job.kill();
        let end = Instant::now() + LONGEST_DEATH;
        while self.is_alive() {
            if Instant::now() >= end {
                return Err(CommandError::Io("it was killed, but the system has not ended it yet".into()));
            }
            sleep(Duration::from_millis(5)).await;
        }
        Ok(())
    }

    async fn wait(&mut self) -> Result<i32, CommandError> {
        let status = self.shell.wait().await;
        status
            .map(|status| status.code().unwrap_or(-1))
            .map_err(|error| CommandError::Io(format!("the command got lost: {error}")))
    }

    fn is_alive(&mut self) -> bool {
        self.job.count() != 0
    }

    fn detach(self: Box<Self>) {
        // Whatever was printed until now is lost, and later output goes nowhere.
        self.job.let_go();
    }
}

struct Job(OwnedHandle);

impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: no name and no attributes, and the handle is ours alone.
        let job = unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            Self(OwnedHandle::from_raw_handle(job))
        };
        job.limit(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
        Ok(job)
    }

    fn handle(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    fn limit(&self, flags: u32) -> io::Result<()> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = flags;
        let size = size_of_val(&limits) as u32;
        let limits = (&raw const limits).cast::<c_void>();
        // SAFETY: the struct belongs to this kind of information, and is as long as we say.
        check(unsafe {
            SetInformationJobObject(self.handle(), JobObjectExtendedLimitInformation, limits, size)
        })
    }

    fn take(&self, process: HANDLE) -> io::Result<()> {
        // SAFETY: both handles are open.
        check(unsafe { AssignProcessToJobObject(self.handle(), process) })
    }

    fn kill(&self) {
        // SAFETY: the handle is open. A job without processes is no error.
        unsafe { TerminateJobObject(self.handle(), KILLED) };
    }

    /// How many processes are left. When that can't be told, one counts as left.
    fn count(&self) -> u32 {
        let mut facts = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let size = size_of_val(&facts) as u32;
        // SAFETY: the struct belongs to this kind of information, and is as long as we say.
        let known = unsafe {
            let into = (&raw mut facts).cast::<c_void>();
            let kind = JobObjectBasicAccountingInformation;
            QueryInformationJobObject(self.handle(), kind, into, size, std::ptr::null_mut())
        };
        if known == 0 { 1 } else { facts.ActiveProcesses }
    }

    fn let_go(&self) {
        // If this fails they end with the job, and there is nobody left to tell.
        let _ = self.limit(0);
    }
}

/// Lets a process begin that was started suspended. It has one thread by now.
fn resume(process: u32) -> io::Result<()> {
    // SAFETY: the snapshot and the thread are closed when they go, and the entry says its size.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if all == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let all = OwnedHandle::from_raw_handle(all);
        let mut entry =
            THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..THREADENTRY32::default() };
        let mut more = Thread32First(all.as_raw_handle(), &raw mut entry);
        while more != 0 {
            if entry.th32OwnerProcessID == process {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if thread.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let thread = OwnedHandle::from_raw_handle(thread);
                let before = ResumeThread(thread.as_raw_handle());
                return if before == u32::MAX { Err(io::Error::last_os_error()) } else { Ok(()) };
            }
            more = Thread32Next(all.as_raw_handle(), &raw mut entry);
        }
    }
    Err(io::Error::other("its first thread was not found"))
}

fn check(done: i32) -> io::Result<()> {
    if done == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
