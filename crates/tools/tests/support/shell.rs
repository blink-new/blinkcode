//! A real shell in a process group of its own, with pipes or a real terminal.

use std::{
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    process::Stdio,
    time::Duration,
};

use blinkcode_api::{CommandError, CommandOutput, CommandRequest, CommandRunner, RunningCommand, Stream};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
};

pub struct RealShell;

struct Group {
    child: Child,
    id: i32,
    output: UnboundedReceiver<CommandOutput>,
    input: Option<tokio::fs::File>,
    detached: bool,
}

#[async_trait::async_trait]
impl CommandRunner for RealShell {
    async fn start(&self, request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        let start = |error: std::io::Error| CommandError::Start(error.to_string());
        let mut command = Command::new("bash");
        command.arg("-c").arg(&request.command).current_dir(&request.cwd).envs(request.env);
        let (sender, output) = unbounded_channel();
        let mut from: Vec<(Stream, tokio::fs::File)> = Vec::new();
        let mut input = None;
        let file = |fd: OwnedFd| tokio::fs::File::from_std(std::fs::File::from(fd));
        if let Some((columns, rows)) = request.terminal {
            let size = libc::winsize { ws_row: rows, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 };
            let (mut ours, mut theirs) = (0, 0);
            // SAFETY: openpty fills in both numbers, and we own them from then on.
            let (ours, theirs) = unsafe {
                let size = std::ptr::from_ref(&size).cast_mut();
                let failed =
                    libc::openpty(&mut ours, &mut theirs, std::ptr::null_mut(), std::ptr::null_mut(), size);
                assert_eq!(failed, 0);
                (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs))
            };
            let copy = || theirs.try_clone().unwrap();
            command.stdin(copy()).stdout(copy()).stderr(copy());
            let terminal = theirs.as_raw_fd();
            // SAFETY: only async-signal-safe calls between fork and exec.
            unsafe {
                command.pre_exec(move || {
                    libc::setsid();
                    libc::ioctl(terminal, libc::TIOCSCTTY as _, 0);
                    Ok(())
                });
            }
            input = Some(file(ours.try_clone().unwrap()));
            from.push((Stream::Out, file(ours)));
        } else {
            // SAFETY: only an async-signal-safe call between fork and exec.
            unsafe {
                command.pre_exec(|| {
                    libc::setsid();
                    Ok(())
                });
            }
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        }
        let mut child = command.spawn().map_err(start)?;
        drop(command);
        if let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) {
            input = child.stdin.take().map(|stdin| file(stdin.into_owned_fd().unwrap()));
            from.push((Stream::Out, file(out.into_owned_fd().unwrap())));
            from.push((Stream::Err, file(err.into_owned_fd().unwrap())));
        }
        for (stream, mut file) in from {
            let sender = sender.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0; 64 * 1024];
                // A terminal answers with an error when its last user is gone.
                while let Ok(count @ 1..) = file.read(&mut buffer).await {
                    if sender.send(CommandOutput { stream, bytes: buffer[..count].to_vec() }).is_err() {
                        break;
                    }
                }
            });
        }
        let id = child.id().unwrap() as i32;
        Ok(Box::new(Group { child, id, output, input, detached: false }))
    }

    fn can_confine(&self) -> bool {
        false
    }
}

impl Group {
    fn signal(&self, signal: i32) -> bool {
        // SAFETY: a signal to a group we made.
        unsafe { libc::kill(-self.id, signal) == 0 }
    }
}

#[async_trait::async_trait]
impl RunningCommand for Group {
    fn output(&mut self) -> &mut UnboundedReceiver<CommandOutput> {
        &mut self.output
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), CommandError> {
        let input = self.input.as_mut().unwrap();
        input.write_all(bytes).await.map_err(|error| CommandError::Io(error.to_string()))?;
        input.flush().await.map_err(|error| CommandError::Io(error.to_string()))
    }

    async fn stop(&mut self, grace: Duration) -> Result<(), CommandError> {
        self.signal(libc::SIGTERM);
        let end = tokio::time::Instant::now() + grace;
        while self.is_alive() && tokio::time::Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.signal(libc::SIGKILL);
        Ok(())
    }

    async fn wait(&mut self) -> Result<i32, CommandError> {
        use std::os::unix::process::ExitStatusExt;
        let status = self.child.wait().await.map_err(|error| CommandError::Io(error.to_string()))?;
        Ok(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
    }

    fn is_alive(&mut self) -> bool {
        let _ = self.child.try_wait();
        self.signal(0)
    }

    fn detach(mut self: Box<Self>) {
        self.detached = true;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if !self.detached {
            self.signal(libc::SIGKILL);
        }
    }
}
