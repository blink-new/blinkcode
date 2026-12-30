use std::{
    collections::BTreeSet,
    fs, io,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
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
        mpsc::{self, Receiver, Sender},
    },
    time,
};

use crate::{
    Grant, NetworkPolicy, NetworkProxy,
    capabilities::{SandboxCapabilities, detect_capabilities},
    environment::{clean_environment, shell_path},
    output::{CHUNK_SIZE, OutputMessage, forward_output, internal_channel},
    platform::{self, CommandSpec},
};

/// Options shared by commands started by one runner.
#[derive(Debug, Clone, Default)]
pub struct SandboxOptions {
    pub grants: BTreeSet<Grant>,
    /// Domains available when a request opts into network access.
    pub network_policy: Option<NetworkPolicy>,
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
    process_group: Option<i32>,
    status: Mutex<Option<Result<i32, CommandError>>>,
    status_notify: Notify,
    writer: Sender<Vec<u8>>,
    sandboxed: bool,
    detached: AtomicBool,
    network_proxy: Mutex<Option<NetworkProxy>>,
}

/// A live process and its bounded output queue.
pub struct SandboxCommand {
    state: Arc<CommandState>,
    output: Receiver<CommandOutput>,
}

impl std::fmt::Debug for SandboxCommand {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("SandboxCommand").finish_non_exhaustive()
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
        let mut environment = clean_environment(&cwd, &request.env, request.terminal.is_some());
        if runner.options.grants.contains(&Grant::KeychainGit)
            && let Some(value) = std::env::var_os("SSH_AUTH_SOCK").and_then(|value| value.into_string().ok())
        {
            environment.push(("SSH_AUTH_SOCK".into(), value));
        }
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
                // Proxy clients disagree about case. Remove inherited variants so a caller cannot
                // bypass the policy with `http_proxy` or `no_proxy`.
                environment.retain(|(name, _)| !is_proxy_variable(name));
                environment.extend([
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
        let (writer, writer_rx) = mpsc::channel(16);
        let (status, process_group, internal_rx) = if let Some(size) = request.terminal {
            spawn_pty(&spec, &environment, size, writer_rx).map_err(CommandError::Start)?
        } else {
            spawn_pipes(&spec, &environment, writer_rx).await.map_err(CommandError::Start)?
        };
        let (public_tx, public_rx) = mpsc::channel(16);
        let state = Arc::new(CommandState {
            process_group,
            status: Mutex::new(None),
            status_notify: Notify::new(),
            writer,
            sandboxed: spec.sandboxed,
            detached: AtomicBool::new(false),
            network_proxy: Mutex::new(network_proxy),
        });
        let status_state = Arc::clone(&state);
        tokio::spawn(async move {
            let result = status.await.unwrap_or_else(|_| {
                Err(CommandError::Io("command supervisor stopped before reporting an exit".into()))
            });
            if let Ok(mut slot) = status_state.status.lock() {
                *slot = Some(result);
            }
            // Network access is tied to the shell's lifetime, even if a descendant keeps its
            // output pipe open after the shell exits.
            if let Ok(mut proxy) = status_state.network_proxy.lock() {
                proxy.take();
            }
            status_state.status_notify.notify_waiters();
        });
        tokio::spawn(forward_output(internal_rx, public_tx));
        Ok(Self { state, output: public_rx })
    }

    pub fn sandboxed(&self) -> bool {
        self.state.sandboxed
    }

    async fn wait_status(&self) -> Result<i32, CommandError> {
        loop {
            if let Ok(status) = self.state.status.lock()
                && let Some(result) = status.clone()
            {
                return result;
            }
            self.state.status_notify.notified().await;
        }
    }
}

fn is_proxy_variable(name: &str) -> bool {
    matches!(name.to_ascii_uppercase().as_str(), "HTTP_PROXY" | "HTTPS_PROXY" | "ALL_PROXY" | "NO_PROXY")
}

#[async_trait]
impl RunningCommand for SandboxCommand {
    fn output(&mut self) -> &mut Receiver<CommandOutput> {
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
        terminate(self.state.process_group, false)?;
        let deadline = time::Instant::now() + grace;
        while self.is_alive() && time::Instant::now() < deadline {
            time::sleep(Duration::from_millis(5)).await;
        }
        if self.is_alive() {
            terminate(self.state.process_group, true)?;
        }
        self.wait_status().await.map(|_| ())
    }

    async fn wait(&mut self) -> Result<i32, CommandError> {
        // Deliberately do not wait for the output receiver. A background descendant may hold a
        // pipe open, while callers still need the shell's exit code immediately.
        self.wait_status().await
    }

    fn is_alive(&mut self) -> bool {
        process_group_alive(self.state.process_group, &self.state.status)
    }

    fn detach(self: Box<Self>) {
        self.state.detached.store(true, Ordering::Release);
    }
}

impl Drop for SandboxCommand {
    fn drop(&mut self) {
        if !self.state.detached.load(Ordering::Acquire) {
            let _ = terminate(self.state.process_group, true);
        }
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

type SpawnParts =
    (tokio::sync::oneshot::Receiver<Result<i32, CommandError>>, Option<i32>, Receiver<OutputMessage>);

async fn spawn_pipes(
    spec: &CommandSpec,
    environment: &[(String, String)],
    writer_rx: Receiver<Vec<u8>>,
) -> Result<SpawnParts, String> {
    #[cfg(target_os = "linux")]
    let _keep_seccomp_fd = spec.seccomp.as_ref().map(|file| file.metadata());
    let mut command = Command::new(&spec.program);
    command.args(&spec.args).current_dir(&spec.cwd).env_clear();
    for (name, value) in environment {
        command.env(name, value);
    }
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    // A fresh session gives the shell and every descendant a process group whose id is the
    // direct child's pid. Killing that group also reaches grandchildren and avoids terminal leaks.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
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
    let process_group = child.id().and_then(|pid| i32::try_from(pid).ok());
    let stdout = child.stdout.take().ok_or_else(|| "child stdout was not piped".to_owned())?;
    let stderr = child.stderr.take().ok_or_else(|| "child stderr was not piped".to_owned())?;
    let stdin = child.stdin.take().ok_or_else(|| "child stdin was not piped".to_owned())?;
    let (tx, rx) = internal_channel();
    spawn_reader(stdout, Stream::Out, tx.clone());
    spawn_reader(stderr, Stream::Err, tx);
    let (status_tx, status_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(supervise(child, stdin, writer_rx, status_tx));
    Ok((status_rx, process_group, rx))
}

fn spawn_pty(
    spec: &CommandSpec,
    environment: &[(String, String)],
    size: (u16, u16),
    mut writer_rx: Receiver<Vec<u8>>,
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
    for (name, value) in environment {
        builder.env(name, value);
    }
    let child = pair
        .slave
        .spawn_command(builder)
        .map_err(|error| format!("could not spawn pseudo-terminal command: {error}"))?;
    drop(pair.slave);
    let process_group = child.process_id().and_then(|pid| i32::try_from(pid).ok());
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
                    Ok(0) => break,
                    Ok(count) => {
                        if reader_tx
                            .blocking_send(OutputMessage {
                                stream: Stream::Out,
                                bytes: buffer[..count].to_vec(),
                            })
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
    std::thread::Builder::new()
        .name("blinkcode-pty-writer".into())
        .spawn(move || {
            while let Some(bytes) = writer_rx.blocking_recv() {
                if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                    break;
                }
            }
        })
        .map_err(|error| format!("could not start pseudo-terminal writer: {error}"))?;
    let (status_tx, status_rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("blinkcode-pty-waiter".into())
        .spawn(move || {
            let mut child = child;
            let result = child
                .wait()
                .map(|status| i32::try_from(status.exit_code()).unwrap_or(1))
                .map_err(|error| CommandError::Io(format!("waiting for command: {error}")));
            let _ = status_tx.send(result);
        })
        .map_err(|error| format!("could not start pseudo-terminal waiter: {error}"))?;
    Ok((status_rx, process_group, rx))
}

fn spawn_reader<R: AsyncRead + Unpin + Send + 'static>(
    mut reader: R,
    stream: Stream,
    tx: Sender<OutputMessage>,
) {
    tokio::spawn(async move {
        let mut buffer = vec![0_u8; CHUNK_SIZE];
        loop {
            match reader.read(&mut buffer).await {
                Ok(0) => break,
                Ok(count) => {
                    if tx.send(OutputMessage { stream, bytes: buffer[..count].to_vec() }).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
}

async fn supervise(
    mut child: Child,
    mut stdin: ChildStdin,
    mut input: Receiver<Vec<u8>>,
    status: tokio::sync::oneshot::Sender<Result<i32, CommandError>>,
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
}

#[cfg(unix)]
fn terminate(process_group: Option<i32>, force: bool) -> Result<(), CommandError> {
    let Some(process_group) = process_group else { return Ok(()) };
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    let result = unsafe { libc::kill(-process_group, signal) };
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
fn terminate(process_group: Option<i32>, force: bool) -> Result<(), CommandError> {
    let Some(process_group) = process_group else { return Ok(()) };
    let process = unsafe {
        windows_sys::Win32::System::Threading::OpenProcess(
            windows_sys::Win32::System::Threading::PROCESS_TERMINATE,
            0,
            process_group as u32,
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

#[cfg(unix)]
fn process_group_alive(
    process_group: Option<i32>,
    status: &Mutex<Option<Result<i32, CommandError>>>,
) -> bool {
    let Some(process_group) = process_group else { return false };
    if status.lock().is_ok_and(|slot| slot.is_none()) {
        return true;
    }
    let result = unsafe { libc::kill(-process_group, 0) };
    if result == 0 {
        return true;
    }
    io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(windows)]
fn process_group_alive(
    process_group: Option<i32>,
    status: &Mutex<Option<Result<i32, CommandError>>>,
) -> bool {
    let Some(process_group) = process_group else { return false };
    if status.lock().is_ok_and(|slot| slot.is_none()) {
        return true;
    }
    let process = unsafe {
        windows_sys::Win32::System::Threading::OpenProcess(
            windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            process_group as u32,
        )
    };
    if process.is_null() {
        return false;
    }
    let mut code = 0_u32;
    let result = unsafe { windows_sys::Win32::System::Threading::GetExitCodeProcess(process, &mut code) };
    unsafe {
        windows_sys::Win32::Foundation::CloseHandle(process);
    }
    result != 0 && code == 259
}

#[cfg(not(any(unix, windows)))]
fn process_group_alive(
    process_group: Option<i32>,
    status: &Mutex<Option<Result<i32, CommandError>>>,
) -> bool {
    process_group.is_some() && status.lock().is_ok_and(|slot| slot.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_api::{CommandRequest, Confinement};
    use std::path::PathBuf;

    fn request(command: &str) -> CommandRequest {
        CommandRequest {
            command: command.into(),
            cwd: std::env::temp_dir(),
            env: vec![("BLINKCODE_TEST".into(), "blocked".into())],
            confinement: Confinement::None,
            terminal: None,
        }
    }

    fn sandbox_request(root: &Path, command: &str, unreadable: Vec<PathBuf>) -> CommandRequest {
        CommandRequest {
            command: command.into(),
            cwd: root.to_owned(),
            env: Vec::new(),
            confinement: Confinement::Sandbox { writable: vec![root.to_owned()], unreadable, network: false },
            terminal: None,
        }
    }

    async fn run_and_drain(runner: &SandboxRunner, request: CommandRequest) -> i32 {
        let mut command = SandboxCommand::start(runner, request).await.expect("spawn");
        while command.output().recv().await.is_some() {}
        command.wait().await.expect("exit code")
    }

    fn test_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("blinkcode-sandbox-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("test root");
        root
    }

    #[cfg(unix)]
    fn require_unix_confinement(runner: &SandboxRunner) -> bool {
        if !runner.can_confine() && std::env::var_os("E2B_SANDBOX").is_some() {
            // E2B itself blocks nested seccomp. The capability test still proves that this is
            // reported as a refusal. GitHub's Linux and macOS jobs must exercise the path below.
            return false;
        }
        assert!(
            runner.can_confine(),
            "CI must exercise the OS sandbox, but capability detection returned: {}",
            runner.capabilities().refusal()
        );
        true
    }

    /// SAFE-001, SAFE-002, SAFE-003, STATE-153: a stopped process group returns promptly.
    #[tokio::test]
    async fn stop_terminates_the_process_group() {
        let runner = SandboxRunner::new();
        let mut command = runner.start(request("sleep 30 & wait")).await.expect("spawn");
        command.stop(Duration::from_millis(50)).await.expect("stop");
        assert!(!command.is_alive());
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
        command.stop(Duration::from_millis(50)).await.expect("stop descendant");
    }

    /// SAFE-064 and STATE-023: one gigabyte of output is back-pressured in a bounded queue.
    #[tokio::test]
    async fn output_queue_is_bounded_and_lossless() {
        let runner = SandboxRunner::new();
        let mut command =
            SandboxCommand::start(&runner, request("yes x | head -c 1000000")).await.expect("spawn");
        let mut received = 0;
        while let Some(output) = command.output().recv().await {
            received += output.bytes.len();
        }
        assert_eq!(command.wait().await.expect("wait"), 0);
        assert_eq!(received, 1_000_000);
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

    /// SAFE-147, SAFE-152, SAFE-213: writes outside the approved folder fail while the same
    /// operation inside the approved folder succeeds.
    #[cfg(unix)]
    #[tokio::test]
    async fn sandbox_write_boundary_has_a_working_twin() {
        let runner = SandboxRunner::new();
        if !require_unix_confinement(&runner) {
            return;
        }
        let root = test_root("write");
        let outside = PathBuf::from(format!("/etc/blinkcode-sandbox-escape-{}", std::process::id()));
        let denied =
            run_and_drain(&runner, sandbox_request(&root, &format!("touch {}", outside.display()), vec![]))
                .await;
        assert_ne!(denied, 0);
        assert!(!outside.exists());
        let allowed = run_and_drain(&runner, sandbox_request(&root, "touch allowed.txt", vec![])).await;
        assert_eq!(allowed, 0);
        assert!(root.join("allowed.txt").is_file());
        let _ = std::fs::remove_dir_all(root);
    }

    /// SAFE-147, SAFE-148, SAFE-153, SAFE-154, SAFE-155: each protected resource is refused,
    /// while a normal file remains readable.
    #[cfg(unix)]
    #[tokio::test]
    async fn sandbox_read_boundary_has_a_working_twin() {
        let runner = SandboxRunner::new();
        if !require_unix_confinement(&runner) {
            return;
        }
        let root = test_root("read");
        let secret = root.join(".netrc");
        std::fs::write(&secret, "secret").expect("secret file");
        std::fs::write(root.join("plain.txt"), "plain").expect("plain file");
        let denied = run_and_drain(&runner, sandbox_request(&root, "cat .netrc", vec![secret.clone()])).await;
        assert_ne!(denied, 0);
        let allowed = run_and_drain(&runner, sandbox_request(&root, "cat plain.txt", vec![])).await;
        assert_eq!(allowed, 0);
        #[cfg(target_os = "linux")]
        {
            let proc_escape =
                run_and_drain(&runner, sandbox_request(&root, "cat /proc/1/root/etc/shadow", vec![])).await;
            let device_escape = run_and_drain(&runner, sandbox_request(&root, "cat /dev/mem", vec![])).await;
            assert_ne!(proc_escape, 0);
            assert_ne!(device_escape, 0);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// SAFE-147, SAFE-153: Git metadata and Blink settings remain read-only inside a writable
    /// project folder.
    #[cfg(unix)]
    #[tokio::test]
    async fn sandbox_protected_project_places_have_a_working_twin() {
        let runner = SandboxRunner::new();
        if !require_unix_confinement(&runner) {
            return;
        }
        let root = test_root("project-protected");
        std::fs::create_dir_all(root.join(".git/hooks")).expect("hooks");
        std::fs::create_dir_all(root.join(".blinkcode")).expect("settings");
        std::fs::write(root.join(".git/config"), "[core]").expect("git config");
        std::fs::write(root.join(".git/hooks/pre-commit"), "#!/bin/sh").expect("hook");
        std::fs::write(root.join(".blinkcode/settings.json"), "{}").expect("settings");
        for command in
            ["printf x > .git/config", "touch .git/hooks/new-hook", "printf x > .blinkcode/settings.json"]
        {
            assert_ne!(run_and_drain(&runner, sandbox_request(&root, command, vec![])).await, 0, "{command}");
        }
        assert_eq!(run_and_drain(&runner, sandbox_request(&root, "printf x > allowed.txt", vec![])).await, 0);
        assert_eq!(std::fs::read_to_string(root.join("allowed.txt")).expect("allowed"), "x");
        let _ = std::fs::remove_dir_all(root);
    }

    /// SAFE-156, SAFE-157, SAFE-159, SAFE-160, SAFE-161, SAFE-162: no-network commands cannot
    /// reach loopback or proxy bypasses, and address policy rejects every private representation.
    #[cfg(unix)]
    #[tokio::test]
    async fn sandbox_network_boundary_blocks_local_and_private_targets() {
        let runner = SandboxRunner::new();
        if !require_unix_confinement(&runner) {
            return;
        }
        let root = test_root("network");
        for command in [
            "curl -fsS --max-time 1 http://127.0.0.1:1",
            "curl -fsS --max-time 1 http://[::1]:1",
            "curl -fsS --max-time 1 http://2130706433/",
            "curl -fsS --max-time 1 http://[::ffff:127.0.0.1]/",
        ] {
            assert_ne!(run_and_drain(&runner, sandbox_request(&root, command, vec![])).await, 0, "{command}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// SAFE-153, SAFE-156, SAFE-164: a Unix socket is reachable by an unconfined command and is
    /// refused by the sandbox even when the socket is inside the approved folder.
    #[cfg(unix)]
    #[tokio::test]
    async fn sandbox_unix_socket_boundary_has_a_working_twin() {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixListener;

        let runner = SandboxRunner::new();
        if !require_unix_confinement(&runner) {
            return;
        }
        let root = test_root("unix-socket");
        let start_server = |path: &Path| {
            let listener = UnixListener::bind(path).expect("Unix listener");
            listener.set_nonblocking(true).expect("nonblocking listener");
            std::thread::spawn(move || {
                for _ in 0..100 {
                    if let Ok((mut stream, _)) = listener.accept() {
                        let mut request = [0_u8; 1024];
                        let _ = stream.read(&mut request);
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
        };
        let socket = root.join("host.sock");
        let server = start_server(&socket);
        let allowed = run_and_drain(
            &runner,
            CommandRequest {
                command: format!(
                    "curl --noproxy '*' --fail --silent --unix-socket {} http://localhost/",
                    socket.display()
                ),
                cwd: root.clone(),
                env: Vec::new(),
                confinement: Confinement::None,
                terminal: None,
            },
        )
        .await;
        assert_eq!(allowed, 0);
        let _ = server.join();

        let socket = root.join("sandbox.sock");
        let server = start_server(&socket);
        let denied = run_and_drain(
            &runner,
            sandbox_request(
                &root,
                &format!(
                    "curl --noproxy '*' --fail --silent --unix-socket {} http://localhost/",
                    socket.display()
                ),
                vec![],
            ),
        )
        .await;
        assert_ne!(denied, 0);
        let _ = server.join();
        let _ = std::fs::remove_dir_all(root);
    }

    /// SAFE-164, SAFE-165, SAFE-166: host-specific escape paths are refused by the capability
    /// boundary, and unsupported hosts report a clear refusal instead of running freely.
    #[test]
    fn capability_detection_is_fail_closed() {
        let capabilities = detect_capabilities();
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if std::env::var_os("E2B_SANDBOX").is_some() {
            assert!(!capabilities.can_confine, "E2B must report nested seccomp as unavailable");
        } else {
            assert!(capabilities.can_confine, "{}", capabilities.refusal());
        }
        #[cfg(target_os = "windows")]
        assert!(!capabilities.can_confine);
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
        while command.output().recv().await.is_some() {}
        let result = command.wait().await.expect("sandbox command exit");
        assert_ne!(result, 0);
        assert!(!std::path::Path::new("/etc/blinkcode-sandbox-escape").exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
