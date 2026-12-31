//! A line as a person writes it, in the shell of their system.

use std::process::Command;

/// `sh`, and `cmd` on Windows. `cmd` doesn't know the usual way to escape quotes, so the line is
/// handed over as it is written, or `"C:\My tools\x.exe" "a b"` would arrive broken.
pub fn shell_line(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("cmd");
        command.raw_arg(format!("/D /S /C \"{line}\""));
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = Command::new("sh");
        command.args(["-c", line]);
        command
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    /// A path with a space, an argument with one, and quotes in the middle of the line.
    #[test]
    fn quotes_arrive_as_they_are_written() {
        let folder = std::env::temp_dir().join(format!("blinkcode shell {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (name, text) =
            if cfg!(windows) { ("say it.cmd", "@echo [%~1]\r\n") } else { ("say it", "echo \"[$1]\"\n") };
        let file = folder.join(name);
        std::fs::write(&file, text).unwrap();
        let start = if cfg!(windows) { "" } else { "sh " };
        let line = format!("{start}\"{}\" \"a b\"", file.display());
        for (line, expected) in [(line.as_str(), "[a b]"), (&format!("cd . && {line}"), "[a b]")] {
            let done = shell_line(line).output().unwrap();
            let said = String::from_utf8_lossy(&done.stdout);
            assert_eq!(said.trim(), expected, "{line}: {}", String::from_utf8_lossy(&done.stderr));
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
