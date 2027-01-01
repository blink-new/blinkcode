//! A line as a person writes it, in the shell of their system.

use std::process::Command;

/// A variable for everything that is started for somebody. `cmd` looks for a program in the folder it starts in
/// before `PATH`, so what lies there under the right name would run in its place. With this it doesn't, and newer
/// versions of Node go by it too. Nothing on other systems, where no shell does that.
pub fn only_from_path() -> Option<(&'static str, &'static str)> {
    cfg!(windows).then_some(("NoDefaultCurrentDirectoryInExePath", "1"))
}

/// `sh`, and `cmd` on Windows. `cmd` doesn't know the usual way to escape quotes, so the line is
/// handed over as it is written, or `"C:\My tools\x.exe" "a b"` would arrive broken.
pub fn shell_line(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("cmd");
        command.raw_arg(format!("/D /S /C \"{line}\"")).envs(only_from_path());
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

    /// What lies in the folder isn't the program of that name, unless the line says where it is.
    #[cfg(windows)]
    #[test]
    fn a_name_is_looked_for_in_path_alone() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("made-up-4711.cmd"), "@echo planted\r\n").unwrap();
        let prints = |line: &str| {
            let out = shell_line(line).current_dir(folder.path()).output().unwrap();
            String::from_utf8_lossy(&out.stdout).contains("planted")
        };
        assert!(!prints("made-up-4711") && !prints("cmd /C made-up-4711"));
        assert!(prints(r".\made-up-4711.cmd"));
    }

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
