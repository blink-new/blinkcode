use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use blinkcode_api::{
    CommandError, CommandOutput, CommandRequest, CommandRunner, Confinement, RunningCommand, Stream,
};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdin, Command},
    sync::{
        Notify,
        mpsc::{self, Sender, UnboundedReceiver},
    },
    time,
};

use crate::{
    DEFAULT_FILE_LIMIT, DEFAULT_MEMORY_LIMIT, Grant, NetworkPolicy, NetworkProxy,
    capabilities::{SandboxCapabilities, detect_capabilities},
    environment::{clean_environment, shell_path},
    output::{
        CHUNK_SIZE, Capture, CaptureSummary, OutputMessage, internal_channel, output_file, process_output,
    },
    platform::{self, CommandSpec},
};

static NEXT_OUTPUT: AtomicU64 = AtomicU64::new(1);

/// Options shared by commands started by one runner.
#[derive(Debug, Clone)]
pub struct SandboxOptions {
    pub output_dir: PathBuf,
    pub memory_limit: usize,
    pub file_limit: u64,
    pub drain_timeout: Duration,
    pub grants: BTreeSet<Grant>,
    /// Domains available when a request opts into network access.
    pub network_policy: Option<NetworkPolicy>,
}

impl Default for SandboxOptions {
    fn default() -> Self {
        Self {
            output_dir: std::env::temp_dir().join("blinkcode-command-output"),
            memory_limit: DEFAULT_MEMORY_LIMIT,
            file_limit: DEFAULT_FILE_LIMIT,
            drain_timeout: Duration::from_millis(150),
            grants: BTreeSet::new(),
            network_policy: None,
        }
    }
}

/// The default command runner used by the engine.
#[derive(Debug, Clone)]
pub struct SandboxRunner {
    options: Arc<SandboxOptions>,
    capabilities: SandboxCapabilities,
}

impl SandboxRunner {
    pub fn new() -> Self {
        Self::with_options(SandboxOptions::default())
    }

    pub fn with_options(options: SandboxOptions) -> Self {
        Self { options: Arc::new(options), capabilities: detect_capabilities() }
    }

    pub fn capabilities(&self) -> &SandboxCapabilities {
        &self.capabilities
    }

    pub fn options(&self) -> &SandboxOptions {
        &self.options
    }
}

impl Default for SandboxRunner {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl CommandRunner for SandboxRunner {
    async fn start(&self, request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        SandboxCommand::start(self, request).await.map(|command| Box::new(command) as Box<dyn RunningCommand>)
    }

    fn can_confine(&self) -> bool {
        self.capabilities.can_confine
    }
}

struct CommandState {
    pid: Option<i32>,
    status: Mutex<Option<Result<i32, CommandError>>>,
    status_notify: Notify,
    output_done: Notify,
    output_finished: Mutex<bool>,
    writer: Sender<Vec<u8>>,
    summary: Arc<Mutex<Option<CaptureSummary>>>,
    output_path: PathBuf,
    sandboxed: bool,
    network_proxy: Mutex<Option<NetworkProxy>>,
}

/// A live process and its bounded output capture.
pub struct SandboxCommand {
    state: Arc<CommandState>,
    output: UnboundedReceiver<CommandOutput>,
}

impl std::fmt::Debug for SandboxCommand {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SandboxCommand")
            .field("output_path", &self.state.output_path)
            .finish_non_exhaustive()
    }
}

impl SandboxCommand {
    pub async fn start(runner: &SandboxRunner, request: CommandRequest) -> Result<Self, CommandError> {
        validate_request(&request)?;
        let cwd = fs::canonicalize(&request.cwd).map_err(|error| {
            CommandError::Start(format!(
                "could not resolve working directory {}: {error}",
                request.cwd.display()
            ))
        })?;
        let confinement = normalize_confinement(&request.confinement, &cwd)?;
        let shell = shell_path();
        let mut additions = clean_environment(&cwd, &request.env, request.terminal.is_some());
        let network_proxy = match &confinement {
            Confinement::Sandbox { network: true, .. } => {
                let policy = runner.options.network_policy.clone().ok_or_else(|| {
                    CommandError::Sandbox(
                        "network access needs a domain allow-list; no direct network fallback is available"
                            .into(),
                    )
                })?;
                let proxy = NetworkProxy::start(policy).await.map_err(|error| {
                    CommandError::Sandbox(format!("could not start the network proxy: {error}"))
                })?;
                additions.extend([
                    ("HTTP_PROXY".into(), proxy.address().into()),
                    ("HTTPS_PROXY".into(), proxy.address().into()),
                    ("ALL_PROXY".into(), proxy.address().into()),
                    ("NO_PROXY".into(), String::new()),
                ]);
                Some(proxy)
            }
            _ => None,
        };
        let spec = platform::command_argv(
            &shell,
            &request.command,
            &cwd,
            &confinement,
            &runner.options.grants.iter().copied().collect::<Vec<_>>(),
            &runner.capabilities,
        )
        .map_err(CommandError::Sandbox)?;
        fs::create_dir_all(&runner.options.output_dir)
            .map_err(|error| CommandError::Io(format!("could not create output directory: {error}")))?;
        let output_path = next_output_path(&runner.options.output_dir);
        let file = output_file(&output_path)?;
        let (public_tx, public_rx) = mpsc::unbounded_channel();
        let capture = Arc::new(Mutex::new(Capture::new(
            file,
            output_path.clone(),
            runner.options.file_limit,
            runner.options.memory_limit,
            public_tx,
        )));
        let summary = Arc::new(Mutex::new(None));
        let (writer, writer_rx) = mpsc::channel(16);
        let (status, pid, reader_handles, internal_rx, done_signal) = if let Some(size) = request.terminal {
            spawn_pty(&spec, &additions, size, capture.clone(), writer_rx).map_err(CommandError::Start)?
        } else {
            spawn_pipes(&spec, &additions, writer_rx).await.map_err(CommandError::Start)?
        };
        let drain_timeout = runner.options.drain_timeout;
        let state = Arc::new(CommandState {
            pid,
            status: Mutex::new(None),
            status_notify: Notify::new(),
            output_done: Notify::new(),
            output_finished: Mutex::new(false),
            writer,
            summary: summary.clone(),
            output_path,
            sandboxed: spec.sandboxed,
            network_proxy: Mutex::new(network_proxy),
        });
        let state_for_status = Arc::clone(&state);
        tokio::spawn(async move {
            let result = status.await.unwrap_or_else(|_| {
                Err(CommandError::Io("command supervisor stopped before reporting an exit".into()))
            });
            if let Ok(mut slot) = state_for_status.status.lock() {
                *slot = Some(result);
            }
            state_for_status.status_notify.notify_waiters();
        });
        let output_state = Arc::clone(&state);
        tokio::spawn(async move {
            process_output(internal_rx, done_signal, reader_handles, capture, summary, drain_timeout).await;
            if let Ok(mut finished) = output_state.output_finished.lock() {
                *finished = true;
            }
            output_state.output_done.notify_waiters();
        });
        Ok(Self { state, output: public_rx })
    }

    pub fn output_path(&self) -> &Path {
        &self.state.output_path
    }

    pub fn captured(&self) -> Option<CaptureSummary> {
        self.state.summary.lock().ok().and_then(|summary| summary.clone())
    }

    pub fn sandboxed(&self) -> bool {
        self.state.sandboxed
    }

    async fn wait_status(&self) -> Result<i32, CommandError> {
        loop {
            if let Ok(status) = self.state.status.lock()
                && let Some(result) = status.clone()
            {
                return self.classify(result);
            }
            self.state.status_notify.notified().await;
        }
    }

    fn classify(&self, result: Result<i32, CommandError>) -> Result<i32, CommandError> {
        if let Ok(code) = result {
            if self.state.sandboxed
                && code != 0
                && let Some(summary) = self.captured()
                && let Some(reason) = summary.denial
            {
                return Err(CommandError::Sandbox(format!(
                    "the sandbox refused the command: {}",
                    reason.trim()
                )));
            }
            Ok(code)
        } else {
            result
        }
    }

    async fn wait_output(&self) {
        loop {
            if self.state.output_finished.lock().is_ok_and(|finished| *finished) {
                break;
            }
            self.state.output_done.notified().await;
        }
        if let Ok(mut proxy) = self.state.network_proxy.lock() {
            proxy.take();
        }
    }
}

#[async_trait]
impl RunningCommand for SandboxCommand {
    fn detach(self: Box<Self>) {
        std::mem::forget(*self);
    }

    fn output(&mut self) -> &mut UnboundedReceiver<CommandOutput> {
        &mut self.output
    }

    async fn write(&mut self, input: &[u8]) -> Result<(), CommandError> {
        self.state
            .writer
            .send(input.to_vec())
            .await
            .map_err(|_| CommandError::Io("command stdin is closed".into()))
    }

    async fn stop(&mut self, grace: Duration) -> Result<(), CommandError> {
        terminate(self.state.pid, false)?;
        if time::timeout(grace, self.wait_status()).await.is_err() {
            terminate(self.state.pid, true)?;
        }
        let result = self.wait_status().await;
        self.wait_output().await;
        result.map(|_| ())
    }

    async fn wait(&mut self) -> Result<i32, CommandError> {
        let result = self.wait_status().await;
        self.wait_output().await;
        result
    }
}

impl Drop for SandboxCommand {
    fn drop(&mut self) {
        let _ = terminate(self.state.pid, true);
    }
}

fn validate_request(request: &CommandRequest) -> Result<(), CommandError> {
    if request.command.as_bytes().contains(&0) {
        return Err(CommandError::Start("a command cannot contain a NUL byte".into()));
    }
    if request.cwd.as_os_str().is_empty() || !request.cwd.is_dir() {
        return Err(CommandError::Start(format!(
            "working directory does not exist: {}",
            request.cwd.display()
        )));
    }
    for (name, value) in &request.env {
        if name.as_bytes().contains(&0) || value.as_bytes().contains(&0) {
            return Err(CommandError::Start("environment names and values cannot contain NUL bytes".into()));
        }
    }
    Ok(())
}

fn normalize_confinement(confinement: &Confinement, cwd: &Path) -> Result<Confinement, CommandError> {
    match confinement {
        Confinement::None => Ok(Confinement::None),
        Confinement::Sandbox { writable, unreadable, network } => {
            let resolve = |path: &Path| {
                let path = if path.is_absolute() { path.to_owned() } else { cwd.join(path) };
                fs::canonicalize(&path).map_err(|error| {
                    CommandError::Sandbox(format!(
                        "sandbox path {} cannot be resolved: {error}",
                        path.display()
                    ))
                })
            };
            let writable = writable.iter().map(|path| resolve(path)).collect::<Result<Vec<_>, _>>()?;
            let unreadable = unreadable.iter().map(|path| resolve(path)).collect::<Result<Vec<_>, _>>()?;
            Ok(Confinement::Sandbox { writable, unreadable, network: *network })
        }
    }
}

fn next_output_path(directory: &Path) -> PathBuf {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let id = NEXT_OUTPUT.fetch_add(1, Ordering::Relaxed);
    directory.join(format!("command-{now}-{id}.log"))
}

type SpawnParts = (
    tokio::sync::oneshot::Receiver<Result<i32, CommandError>>,
    Option<i32>,
    Vec<tokio::task::JoinHandle<()>>,
    tokio::sync::mpsc::Receiver<OutputMessage>,
    tokio::sync::oneshot::Receiver<()>,
);

async fn spawn_pipes(
    spec: &CommandSpec,
    env: &[(String, String)],
    writer_rx: mpsc::Receiver<Vec<u8>>,
) -> Result<SpawnParts, String> {
    #[cfg(target_os = "linux")]
    let _keep_seccomp_fd = spec.seccomp.as_ref().map(|file| file.metadata());
    let mut command = Command::new(&spec.program);
    command.args(&spec.args).current_dir(&spec.cwd).env_clear();
    for (name, value) in env {
        command.env(name, value);
    }
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| {
            if libc::setpgid(0, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x00000200);
    }
    let mut child =
        command.spawn().map_err(|error| format!("could not spawn {}: {error}", spec.program.display()))?;
    let pid = child.id().map(|pid| pid as i32);
    let stdout = child.stdout.take().ok_or_else(|| "child stdout was not piped".to_owned())?;
    let stderr = child.stderr.take().ok_or_else(|| "child stderr was not piped".to_owned())?;
    let stdin = child.stdin.take().ok_or_else(|| "child stdin was not piped".to_owned())?;
    let (tx, rx) = internal_channel();
    let readers =
        vec![spawn_reader(stdout, Stream::Out, tx.clone()), spawn_reader(stderr, Stream::Err, tx.clone())];
    drop(tx);
    let (status_tx, status_rx) = tokio::sync::oneshot::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(supervise(child, stdin, writer_rx, status_tx, done_tx));
    Ok((status_rx, pid, readers, rx, done_rx))
}

fn spawn_pty(
    spec: &CommandSpec,
    env: &[(String, String)],
    size: (u16, u16),
    _capture: Arc<Mutex<Capture>>,
    mut writer_rx: mpsc::Receiver<Vec<u8>>,
) -> Result<SpawnParts, String> {
    #[cfg(target_os = "linux")]
    let _keep_seccomp_fd = spec.seccomp.as_ref().map(|file| file.metadata());
    let pty = native_pty_system();
    let pair = pty
        .openpty(PtySize { rows: size.0.max(1), cols: size.1.max(1), pixel_width: 0, pixel_height: 0 })
        .map_err(|error| format!("could not open pseudo-terminal: {error}"))?;
    let mut builder = CommandBuilder::new(&spec.program);
    builder.args(&spec.args);
    builder.cwd(&spec.cwd);
    builder.env_clear();
    for (name, value) in env {
        builder.env(name, value);
    }
    let child = pair
        .slave
        .spawn_command(builder)
        .map_err(|error| format!("could not spawn pseudo-terminal command: {error}"))?;
    drop(pair.slave);
    let pid = child.process_id().and_then(|pid| i32::try_from(pid).ok());
    let mut reader =
        pair.master.try_clone_reader().map_err(|error| format!("could not read pseudo-terminal: {error}"))?;
    let mut writer =
        pair.master.take_writer().map_err(|error| format!("could not write pseudo-terminal: {error}"))?;
    let (tx, rx) = internal_channel();
    let reader_tx = tx.clone();
    std::thread::Builder::new()
        .name("blinkcode-pty-reader".into())
        .spawn(move || {
            let mut buffer = vec![0_u8; CHUNK_SIZE];
            loop {
                match std::io::Read::read(&mut reader, &mut buffer) {
                    Ok(0) => {
                        let _ = reader_tx.blocking_send(OutputMessage::Eof(Stream::Out));
                        break;
                    }
                    Ok(count) => {
                        if reader_tx
                            .blocking_send(OutputMessage::Chunk(Stream::Out, buffer[..count].to_vec()))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .map_err(|error| format!("could not start pseudo-terminal reader: {error}"))?;
    drop(tx);
    let (status_tx, status_rx) = tokio::sync::oneshot::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("blinkcode-pty-writer".into())
        .spawn(move || {
            while let Some(bytes) = writer_rx.blocking_recv() {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
                if writer.flush().is_err() {
                    break;
                }
            }
        })
        .map_err(|error| format!("could not start pseudo-terminal writer: {error}"))?;
    std::thread::Builder::new()
        .name("blinkcode-pty-waiter".into())
        .spawn(move || {
            let mut child = child;
            let result = child
                .wait()
                .map(|status| i32::try_from(status.exit_code()).unwrap_or(1))
                .map_err(|error| CommandError::Io(format!("waiting for command: {error}")));
            let _ = status_tx.send(result);
            let _ = done_tx.send(());
        })
        .map_err(|error| format!("could not start pseudo-terminal waiter: {error}"))?;
    Ok((status_rx, pid, Vec::new(), rx, done_rx))
}

fn spawn_reader<R: AsyncRead + Unpin + Send + 'static>(
    mut reader: R,
    stream: Stream,
    tx: Sender<OutputMessage>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut buffer = vec![0_u8; CHUNK_SIZE];
        loop {
            match reader.read(&mut buffer).await {
                Ok(0) => {
                    let _ = tx.send(OutputMessage::Eof(stream)).await;
                    break;
                }
                Ok(count) => {
                    if tx.send(OutputMessage::Chunk(stream, buffer[..count].to_vec())).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    })
}

async fn supervise(
    mut child: Child,
    mut stdin: ChildStdin,
    mut input: mpsc::Receiver<Vec<u8>>,
    status: tokio::sync::oneshot::Sender<Result<i32, CommandError>>,
    done: tokio::sync::oneshot::Sender<()>,
) {
    let exit = loop {
        tokio::select! {
            result = child.wait() => break result.map(platform::exit_code).map_err(|error| CommandError::Io(format!("waiting for command: {error}"))),
            bytes = input.recv() => match bytes {
                Some(bytes) => { if let Err(error) = stdin.write_all(&bytes).await { break Err(CommandError::Io(format!("writing command input: {error}"))); } }
                None => { /* Keep stdin open until the process exits. */ }
            },
        }
    };
    drop(stdin);
    let _ = status.send(exit);
    let _ = done.send(());
}

#[cfg(unix)]
fn terminate(pid: Option<i32>, force: bool) -> Result<(), CommandError> {
    let Some(pid) = pid else {
        return Ok(());
    };
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    let result = unsafe { libc::kill(-pid, signal) };
    if result == -1 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        return Err(CommandError::Io(format!("could not stop command process group: {error}")));
    }
    Ok(())
}

#[cfg(windows)]
fn terminate(pid: Option<i32>, force: bool) -> Result<(), CommandError> {
    let Some(pid) = pid else {
        return Ok(());
    };
    let process = unsafe {
        windows_sys::Win32::System::Threading::OpenProcess(
            windows_sys::Win32::System::Threading::PROCESS_TERMINATE,
            0,
            pid as u32,
        )
    };
    if process.is_null() {
        return Ok(());
    }
    let result = unsafe {
        windows_sys::Win32::System::Threading::TerminateProcess(process, if force { 1 } else { 15 })
    };
    unsafe {
        windows_sys::Win32::Foundation::CloseHandle(process);
    }
    if result == 0 {
        return Err(CommandError::Io("could not stop the command process".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_api::{CommandRequest, Confinement};

    fn request(command: &str) -> CommandRequest {
        CommandRequest {
            command: command.into(),
            cwd: std::env::temp_dir(),
            env: vec![("BLINKCODE_TEST".into(), "blocked".into())],
            confinement: Confinement::None,
            terminal: None,
        }
    }

    /// SAFE-001, SAFE-002, SAFE-003, STATE-153: a stopped process group returns promptly.
    #[tokio::test]
    async fn stop_terminates_the_process_group() {
        let runner = SandboxRunner::new();
        let mut command = runner.start(request("sleep 30 & wait")).await.expect("spawn");
        command.stop(Duration::from_millis(50)).await.expect("stop");
    }

    /// SAFE-006, SAFE-007 and STATE-153: a pipe held by a background descendant does not hold wait.
    #[tokio::test]
    async fn wait_does_not_follow_a_background_pipe_holder() {
        let runner = SandboxRunner::new();
        let mut command =
            SandboxCommand::start(&runner, request("sleep 2 & printf done")).await.expect("spawn");
        let started = tokio::time::Instant::now();
        assert_eq!(command.wait().await.expect("shell exit"), 0);
        assert!(started.elapsed() < Duration::from_millis(700));
    }

    /// SAFE-064 and STATE-023: one gigabyte of output never becomes a gigabyte in the receiver.
    #[tokio::test]
    async fn output_capture_has_a_memory_bound() {
        let options = SandboxOptions { memory_limit: 64 * 1024, ..SandboxOptions::default() };
        let runner = SandboxRunner::with_options(options);
        let mut command =
            SandboxCommand::start(&runner, request("yes x | head -c 1000000")).await.expect("spawn");
        let mut received = 0;
        while let Some(output) = command.output().recv().await {
            received += output.bytes.len();
        }
        command.wait().await.expect("wait");
        let summary = command.captured().expect("capture summary");
        assert!(summary.memory <= 64 * 1024);
        assert!(received <= 64 * 1024);
    }

    /// SAFE-008, SAFE-009: a command that needs a terminal receives input through the PTY.
    #[tokio::test]
    async fn pty_accepts_input_and_returns_output() {
        let runner = SandboxRunner::new();
        let mut command = SandboxCommand::start(
            &runner,
            CommandRequest {
                command: "read value; printf 'hello %s' \"$value\"".into(),
                cwd: std::env::temp_dir(),
                env: Vec::new(),
                confinement: Confinement::None,
                terminal: Some((24, 80)),
            },
        )
        .await
        .expect("spawn PTY command");
        command.write(b"world\n").await.expect("write PTY input");
        let mut output = Vec::new();
        while let Some(chunk) = command.output().recv().await {
            output.extend_from_slice(&chunk.bytes);
        }
        assert_eq!(command.wait().await.expect("PTY exit"), 0);
        assert!(String::from_utf8_lossy(&output).contains("hello world"));
    }

    /// STATE-023: the complete stream is written to a size-limited file while memory stays small.
    #[tokio::test]
    async fn output_file_is_limited_and_reported() {
        let root = std::env::temp_dir().join(format!("blinkcode-output-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("output root");
        let options = SandboxOptions {
            output_dir: root.clone(),
            memory_limit: 1024,
            file_limit: 4096,
            ..SandboxOptions::default()
        };
        let runner = SandboxRunner::with_options(options);
        let mut command =
            SandboxCommand::start(&runner, request("yes x | head -c 10000")).await.expect("spawn");
        while command.output().recv().await.is_some() {}
        command.wait().await.expect("exit");
        let summary = command.captured().expect("summary");
        assert_eq!(summary.total, 10_000);
        assert!(summary.file_truncated);
        assert_eq!(std::fs::metadata(&summary.path).expect("output file").len(), 4096);
        let _ = std::fs::remove_dir_all(root);
    }

    /// SAFE-016: NUL bytes are rejected before a shell is spawned.
    #[tokio::test]
    async fn nul_command_is_rejected() {
        let runner = SandboxRunner::new();
        let error = match SandboxCommand::start(&runner, request("printf a\0b")).await {
            Ok(_) => panic!("NUL must fail"),
            Err(error) => error,
        };
        assert!(matches!(error, CommandError::Start(_)));
    }

    /// SAFE-147, SAFE-150, SAFE-151, SAFE-153, SAFE-154, SAFE-155, SAFE-156 and SAFE-162:
    /// a sandbox either enforces the boundary or gives a clear refusal before spawn.
    #[tokio::test]
    async fn sandbox_refuses_or_blocks_escape_attempts() {
        let runner = SandboxRunner::new();
        if !runner.can_confine() {
            let error = match runner
                .start(CommandRequest {
                    command: "printf refused".into(),
                    cwd: std::env::temp_dir(),
                    env: Vec::new(),
                    confinement: Confinement::Sandbox {
                        writable: vec![std::env::temp_dir()],
                        unreadable: Vec::new(),
                        network: false,
                    },
                    terminal: None,
                })
                .await
            {
                Ok(_) => panic!("sandbox requests fail closed when capabilities are absent"),
                Err(error) => error,
            };
            assert!(matches!(error, CommandError::Sandbox(_)));
            return;
        }
        let root = std::env::temp_dir().join(format!("blinkcode-sandbox-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("test root");
        let request = CommandRequest {
            command: "set -e; touch /etc/blinkcode-sandbox-escape; curl -fsS http://127.0.0.1:1".into(),
            cwd: root.clone(),
            env: Vec::new(),
            confinement: Confinement::Sandbox {
                writable: vec![root.clone()],
                unreadable: vec![std::path::PathBuf::from("/etc/shadow")],
                network: false,
            },
            terminal: None,
        };
        let mut command = SandboxCommand::start(&runner, request).await.expect("sandbox spawn");
        let mut output = Vec::new();
        while let Some(chunk) = command.output().recv().await {
            output.extend_from_slice(&chunk.bytes);
        }
        let result = command.wait().await;
        assert!(
            matches!(result, Err(CommandError::Sandbox(_))),
            "result was {result:?}, output={:?}",
            String::from_utf8_lossy(&output)
        );
        assert!(!std::path::Path::new("/etc/blinkcode-sandbox-escape").exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
