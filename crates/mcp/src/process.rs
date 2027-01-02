//! A server that is a program on this machine, with everything it starts.

use std::{
    collections::VecDeque,
    io,
    process::Stdio,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_api::keeps_to_itself;
use blinkcode_config::Cleared;
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    process::{ChildStdin, ChildStdout, Command},
    task::JoinHandle,
};

use crate::{
    Launch, text,
    variables::{ReadyLaunch, Variables},
    wire::Flow,
};

/// Between closing its input and asking it to stop, and between asking and forcing.
const GRACE: Duration = Duration::from_millis(500);

/// For a server whose entry in the files is no longer the one that was read here.
pub(crate) const CHANGED: &str = "its settings have changed since they were read. Reload the servers";

const LAST_WORDS: Duration = Duration::from_millis(200);

/// Lines of error output kept, and characters of each.
const KEPT_LINES: usize = 20;
const KEPT_WIDTH: usize = 500;

/// A running server. Dropping it ends its whole process group at once.
#[derive(Debug)]
pub(crate) struct Process {
    child: Box<dyn ChildWrapper>,
    output: LastOutput,
    reading: JoinHandle<()>,
}

impl Process {
    /// The one way to start a server: what `cleared` holds, with its variables filled in.
    /// `launch` is what was shown and approved here.
    pub(crate) async fn start(
        cleared: Cleared,
        launch: &Launch,
        variables: &Variables,
    ) -> Result<(Self, ChildStdout, ChildStdin), String> {
        let started = cleared.start(async |program| {
            if !launch.is(&program) {
                return Err(CHANGED.to_owned());
            }
            if program.has_own_folder {
                own_folder(&program.folder).map_err(|error| {
                    format!("its folder {} can't be made: {error}", program.folder.display())
                })?;
            }
            let ready = variables.launch(launch, &program.folder, program.away_from.as_deref())?;
            Self::spawn(&ready).map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => {
                    format!("Couldn't find {:?}. Check that it's installed and on PATH.", ready.command)
                }
                _ => format!("{:?} could not be started: {error}", ready.command),
            })
        });
        started.await.map_err(|error| error.to_string())
    }

    /// Start it as the leader of a group of its own, without a shell in between: an argument is
    /// never read as syntax.
    fn spawn(launch: &ReadyLaunch) -> io::Result<(Self, ChildStdout, ChildStdin)> {
        let mut command = Command::new(program(launch)?);
        command
            .args(&launch.args)
            .env_clear()
            .envs(&launch.env)
            .envs(blinkcode_api::only_from_path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = &launch.cwd {
            command.current_dir(cwd);
        }
        keeps_to_itself(command.as_std_mut());
        let mut command = CommandWrap::from(command);
        command.wrap(KillOnDrop);
        #[cfg(unix)]
        command.wrap(process_wrap::tokio::ProcessGroup::leader());
        #[cfg(windows)]
        command.wrap(process_wrap::tokio::JobObject);
        #[expect(clippy::disallowed_methods, reason = "the library starts it, and it keeps to itself")]
        let mut child = command.spawn()?;
        let missing = || io::Error::other("a pipe to it is missing");
        let stdin = child.stdin().take().ok_or_else(missing)?;
        let stdout = child.stdout().take().ok_or_else(missing)?;
        let stderr = child.stderr().take().ok_or_else(missing)?;
        let output = LastOutput::default();
        let reading = tokio::spawn(output.clone().read(stderr));
        Ok((Self { child, output, reading }, stdout, stdin))
    }

    pub(crate) fn output(&self) -> &LastOutput {
        &self.output
    }

    /// How it ended, when it ended by itself.
    pub(crate) async fn ending(&mut self) -> Option<String> {
        let status = tokio::time::timeout(GRACE, self.child.wait()).await.ok()?.ok()?;
        // Its last words are the best explanation. What it started may keep the pipe open.
        if !self.reading.is_finished() {
            tokio::time::timeout(LAST_WORDS, &mut self.reading).await.ok();
        }
        Some(match status.code() {
            Some(code) => format!("Server exited with code {code}"),
            None => format!("Server stopped ({status})"),
        })
    }

    /// End it and everything it started. Its input must be closed already, which is how a
    /// server is told to stop; one that doesn't listen is asked, then forced. Takes a second.
    pub(crate) async fn stop(mut self) {
        if tokio::time::timeout(GRACE, self.child.wait()).await.is_err() {
            #[cfg(unix)]
            {
                const SIGTERM: i32 = 15;
                // Fails only when nothing is left to ask.
                self.child.signal(SIGTERM).ok();
                tokio::time::timeout(GRACE, self.child.wait()).await.ok();
            }
        }
        // Also when the server itself is gone: what it started may have stayed behind.
        self.end_group();
        tokio::time::timeout(GRACE, self.child.wait()).await.ok();
    }

    fn end_group(&mut self) {
        // Fails only when nothing is left to end.
        self.child.start_kill().ok();
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.end_group();
    }
}

/// Without a `package.json` in it, `npx` would take the packages and the `.npmrc` of the next folder above that
/// has one.
fn own_folder(folder: &std::path::Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let file = folder.join("package.json");
    if file.exists() { Ok(()) } else { std::fs::write(file, "{ \"private\": true }\n") }
}

#[cfg(unix)]
fn program(launch: &ReadyLaunch) -> io::Result<&str> {
    Ok(&launch.command)
}

/// `npx` is a script called `npx.cmd` there, which only a search by extension finds.
#[cfg(windows)]
fn program(launch: &ReadyLaunch) -> io::Result<std::path::PathBuf> {
    let path = launch.env.iter().find(|(name, _)| name.eq_ignore_ascii_case("PATH")).map(|(_, value)| value);
    let cwd = launch.cwd.clone().unwrap_or_default();
    which::which_in(&launch.command, path, cwd)
        .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "program not found"))
}

/// The last lines a server wrote to its error output, however much it writes.
#[derive(Debug, Clone, Default)]
pub(crate) struct LastOutput(Arc<Mutex<VecDeque<String>>>);

impl LastOutput {
    pub(crate) fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).iter().cloned().collect()
    }

    fn keep(&self, line: &mut Vec<u8>) {
        let shown = text::one_line(&String::from_utf8_lossy(line), KEPT_WIDTH);
        line.clear();
        if shown.is_empty() {
            return;
        }
        let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() == KEPT_LINES {
            lines.pop_front();
        }
        lines.push_back(shown);
    }

    async fn read(self, stream: impl AsyncRead + Unpin) {
        let mut stream = BufReader::with_capacity(64 * 1024, stream);
        let mut flow = Flow::new();
        let mut line = Vec::new();
        while let Ok(available) = stream.fill_buf().await
            && !available.is_empty()
        {
            let taken = available.len();
            for piece in available.split_inclusive(|byte| *byte == b'\n') {
                let room = (4 * KEPT_WIDTH).saturating_sub(line.len());
                line.extend_from_slice(&piece[..piece.len().min(room)]);
                if piece.ends_with(b"\n") {
                    self.keep(&mut line);
                }
            }
            stream.consume(taken);
            flow.took(taken);
            flow.wait().await;
        }
        self.keep(&mut line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SAFE-173
    #[tokio::test]
    async fn only_the_last_lines_of_a_long_output_are_kept() {
        let mut text = "x".repeat(3_000_000);
        for line in 0..1000 {
            text.push_str(&format!("\nline {line}"));
        }
        let output = LastOutput::default();
        output.clone().read(text.as_bytes()).await;
        let lines = output.lines();
        assert_eq!(lines.len(), KEPT_LINES);
        assert_eq!(lines.last().unwrap(), "line 999");
    }
}
