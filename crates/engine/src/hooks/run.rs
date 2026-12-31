//! Runs one hook: a program with JSON on standard input, or a request to a web address.

use std::{path::Path, process::Stdio, time::Duration};

use blinkcode_net::Net;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
};

use super::{CommandLine, HookCommand};

/// More output than this is not an answer.
const MOST_OUTPUT: u64 = 1024 * 1024;
/// A hook can leave a program behind that holds its output open. This long we wait for more.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// How a hook ended.
#[derive(Debug, Default)]
pub(super) struct Done {
    pub exit_code: Option<i32>,
    pub output: String,
    pub errors: String,
    /// It could not run, or took too long.
    pub trouble: Option<String>,
    pub is_late: bool,
}

impl Done {
    pub fn failed(trouble: impl Into<String>) -> Self {
        Self { trouble: Some(trouble.into()), ..Self::default() }
    }

    fn late(trouble: String) -> Self {
        Self { is_late: true, ..Self::failed(trouble) }
    }
}

pub(super) fn too_slow(time: Duration) -> String {
    format!("it took longer than {} s and was ended", time.as_secs_f32())
}

impl CommandLine {
    fn command(&self) -> Command {
        if let Some(args) = &self.args {
            let mut command = Command::new(&self.command);
            command.args(args);
            return command;
        }
        let Some(shell) = self.shell.as_deref() else {
            return Command::from(blinkcode_api::shell_line(&self.command));
        };
        let (shell, options): (&str, &[&str]) = if shell.eq_ignore_ascii_case("powershell") {
            ("powershell", &["-NoProfile", "-NonInteractive", "-Command"])
        } else {
            (shell, &["-c"])
        };
        let mut command = Command::new(shell);
        command.args(options).arg(&self.command);
        command
    }
}

pub(super) async fn command(
    hook: &dyn HookCommand,
    cwd: &Path,
    env: Vec<(String, String)>,
    input: &str,
    time: Duration,
    folder: &Path,
) -> (Done, Vec<(String, String)>) {
    // Not in the temporary folder: commands write there too, and what it says counts outside their sandbox.
    let new = || std::fs::create_dir_all(folder).and_then(|()| tempfile::NamedTempFile::new_in(folder));
    let env_file = new().ok();
    let env_path = env_file.as_ref().map(|file| file.path().to_owned());
    let start = move |line: CommandLine| {
        let mut command = line.command();
        command.current_dir(cwd).env_clear().envs(env);
        if let Some(path) = env_path {
            command.env("CLAUDE_ENV_FILE", path);
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let child = command.spawn()?;
        Ok(Started { _group: Group(child.id()), child })
    };
    let Started { _group: group, child } = match hook.start(Box::new(start)).await {
        Ok(started) => started,
        Err(problem) => return (Done::failed(format!("it can't be started: {problem}")), Vec::new()),
    };
    let done = match tokio::time::timeout(time, talk(child, input)).await {
        Ok(done) => done,
        Err(_) => Done::late(too_slow(time)),
    };
    drop(group);
    let exports = env_file.and_then(|file| std::fs::read_to_string(file.path()).ok());
    (done, exports.map(|text| read_exports(&text)).unwrap_or_default())
}

/// A hook that runs. Dropping it ends the program and what that started.
pub struct Started {
    child: Child,
    _group: Group,
}

/// A hook and everything it started. Dropping it ends what is left.
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(group) =
            self.0.and_then(|id| i32::try_from(id).ok()).and_then(rustix::process::Pid::from_raw)
        {
            // It fails when nothing is left, which is what we want.
            rustix::process::kill_process_group(group, rustix::process::Signal::KILL).ok();
        }
    }
}

async fn talk(mut child: Child, input: &str) -> Done {
    let stdin = child.stdin.take();
    let (mut output, mut errors) = (Vec::new(), Vec::new());
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let write = async {
        if let Some(mut stdin) = stdin {
            // A hook that doesn't read its input is fine.
            stdin.write_all(input.as_bytes()).await.ok();
        }
    };
    let status = {
        let reading = async { tokio::join!(take(out, &mut output), take(err, &mut errors)) };
        tokio::pin!(reading);
        let mut read_all = false;
        let waiting = async { tokio::join!(write, child.wait()).1 };
        tokio::pin!(waiting);
        let status = loop {
            tokio::select! {
                status = &mut waiting => break status,
                _ = &mut reading, if !read_all => read_all = true,
            }
        };
        if !read_all {
            tokio::time::timeout(LAST_WORDS, &mut reading).await.ok();
        }
        status
    };
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    match status {
        Ok(status) => {
            Done { exit_code: status.code(), output: text(output), errors: text(errors), ..Done::default() }
        }
        Err(error) => Done::failed(error.to_string()),
    }
}

async fn take(from: Option<impl AsyncRead + Unpin>, into: &mut Vec<u8>) {
    let Some(mut from) = from else { return };
    (&mut from).take(MOST_OUTPUT).read_to_end(into).await.ok();
    // The rest is read and thrown away, or the hook would hang on a full pipe.
    tokio::io::copy(&mut from, &mut tokio::io::sink()).await.ok();
}

pub(super) async fn http(
    net: &Net,
    url: &str,
    headers: &[(String, String)],
    input: &str,
    time: Duration,
) -> Done {
    let ask = async {
        let client = net.client(url).await.map_err(|error| error.to_string())?;
        let mut request = client.post(url).header("content-type", "application/json").body(input.to_owned());
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let answer = request.send().await.map_err(|error| net.explain(url, &error).to_string())?;
        let status = answer.status();
        let body = answer.text().await.map_err(|error| net.explain(url, &error).to_string())?;
        if status.is_success() {
            Ok(body)
        } else {
            Err(format!("it answered with status {}", status.as_u16()))
        }
    };
    match tokio::time::timeout(time, ask).await {
        Ok(Ok(output)) => Done { exit_code: Some(0), output, ..Done::default() },
        Ok(Err(trouble)) => Done::failed(trouble),
        Err(_) => Done::late(format!("it did not answer within {} s", time.as_secs_f32())),
    }
}

/// Reads `export NAME=value` lines, as a shell would write them.
fn read_exports(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (name, value) = line.strip_prefix("export ").unwrap_or(line).split_once('=')?;
            let name = name.trim();
            let sound = !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            sound.then(|| (name.to_owned(), unquote(value.trim())))
        })
        .collect()
}

fn unquote(value: &str) -> String {
    for quote in ['"', '\''] {
        if let Some(inner) = value.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote)) {
            return if quote == '"' {
                inner.replace("\\\"", "\"").replace("\\\\", "\\")
            } else {
                inner.into()
            };
        }
    }
    value.to_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    /// CC-625
    #[test]
    fn exports_are_read_as_a_shell_writes_them() {
        let text =
            "export A=1\nB='two words'\n# note\nexport C=\"say \\\"hi\\\"\"\n1X=no\nexport PATH=/x:$PATH\n";
        let expected = [("A", "1"), ("B", "two words"), ("C", "say \"hi\""), ("PATH", "/x:$PATH")];
        assert_eq!(read_exports(text), expected.map(|(name, value)| (name.to_owned(), value.to_owned())));
    }

    /// The folder of a plugin can have a space in its path, on Windows too, where `cmd` reads quotes in
    /// its own way.
    #[tokio::test]
    async fn quotes_in_a_line_arrive_as_they_are_written() {
        let folder = tempfile::Builder::new().prefix("my hooks").tempdir().unwrap();
        let (name, text, start) = if cfg!(windows) {
            ("say it.cmd", "@echo [%~1]\r\n", "")
        } else {
            ("say it.sh", "echo \"[$1]\"\n", "sh ")
        };
        let script = folder.path().join(name);
        std::fs::write(&script, text).unwrap();
        let line = format!("{start}\"{}\" \"a b\"", script.display());
        let done = CommandLine { command: line, ..CommandLine::default() }.command().output().await.unwrap();
        let said = String::from_utf8_lossy(&done.stdout);
        assert_eq!(said.trim(), "[a b]", "{}", String::from_utf8_lossy(&done.stderr));
    }
}
