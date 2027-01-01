//! A line as a person writes it, in the shell of their system, and a line written for Claude Code, in the shell it has
//! there.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Command,
};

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

/// What runs a line of a hook or of the status line. They are written for Claude Code too, so they get the shell that
/// it gives them: `sh`, and on Windows the Bash of Git, or PowerShell where that isn't installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptShell {
    /// It reads a line as `sh` does.
    Posix(PathBuf),
    PowerShell(PathBuf),
    /// Nobody said for which shell the line is, and there is no Bash.
    InsteadOfBash(PathBuf),
    /// The line is for Bash, and there is none.
    NoBash,
}

/// For a line that says nothing about its shell.
impl Default for ScriptShell {
    fn default() -> Self {
        Self::of(None)
    }
}

impl ScriptShell {
    /// `asked` is what stands beside the line: `bash`, `powershell`, or nothing.
    pub fn of(asked: Option<&str>) -> Self {
        let bash = || if cfg!(windows) { git_bash() } else { None };
        Self::among(asked, cfg!(windows), bash, || powershell(&|name| std::env::var_os(name)))
    }

    fn among(
        asked: Option<&str>,
        is_windows: bool,
        bash: impl FnOnce() -> Option<PathBuf>,
        powershell: impl FnOnce() -> PathBuf,
    ) -> Self {
        match asked {
            Some(name) if name.eq_ignore_ascii_case("powershell") => Self::PowerShell(powershell()),
            // By its name alone Windows starts the `bash.exe` of WSL.
            Some("bash" | "sh") if is_windows => bash().map_or(Self::NoBash, Self::Posix),
            Some(name) => Self::Posix(name.into()),
            None if is_windows => bash().map_or_else(|| Self::InsteadOfBash(powershell()), Self::Posix),
            None => Self::Posix("sh".into()),
        }
    }

    pub fn is_powershell(&self) -> bool {
        matches!(self, Self::PowerShell(_) | Self::InsteadOfBash(_))
    }

    /// A line for Bash can't work here, and nobody said that it is for another shell.
    pub fn lacks_bash(&self) -> bool {
        matches!(self, Self::InsteadOfBash(_) | Self::NoBash)
    }

    /// The program with the line.
    pub fn command(&self, line: &str) -> io::Result<Command> {
        let mut command = match self {
            Self::Posix(shell) => {
                let mut command = Command::new(shell);
                command.arg("-c").arg(whole(line));
                command
            }
            // It ends well, so a guard would seem to have said yes.
            Self::InsteadOfBash(_) if is_only_text(line) => {
                return Err(io::Error::other("PowerShell prints a line in quotes and starts nothing"));
            }
            Self::PowerShell(shell) | Self::InsteadOfBash(shell) => {
                let mut command = Command::new(shell);
                // As Claude Code starts it. Without the policy it reads no script on most computers.
                command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"]);
                command.arg(for_powershell(line));
                command
            }
            Self::NoBash => return Err(io::Error::other("it is for Bash, and there is none")),
        };
        command.envs(only_from_path());
        Ok(command)
    }
}

/// `"$HOME/guard.sh"` is a program in `sh`, and only a text in PowerShell.
fn is_only_text(line: &str) -> bool {
    let line = line.trim();
    let quote = line.chars().next().filter(|first| matches!(first, '"' | '\''));
    quote.is_some_and(|quote| line.len() > 1 && line[1..].find(quote) == Some(line.len() - 2))
}

/// `${CLAUDE_PROJECT_DIR}` is how a line names its folders in every shell, and in PowerShell a variable of the
/// environment has another form. And PowerShell ends with 1 whatever the last program of a line ended with, so the 2
/// that says no has to be handed on.
fn for_powershell(line: &str) -> String {
    let mut line = line.to_owned();
    for maker in ["CLAUDE", "BLINKCODE"] {
        for place in ["PROJECT_DIR", "PLUGIN_ROOT", "PLUGIN_DATA"] {
            let name = format!("{maker}_{place}");
            line = line.replace(&format!("${{{name}}}"), &format!("${{env:{name}}}"));
        }
    }
    line + "\nif (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }"
}

/// Where to get it stands with it.
pub const NO_BASH: &str =
    "the Bash of Git for Windows isn't installed. Get it from https://git-scm.com/download/win";

/// A line as the Bash of Git gets it whole: the space makes sure of quotes around it, or this Bash expands a `*` in it
/// a second time.
pub fn whole(line: &str) -> String {
    if cfg!(windows) { format!(" {line}") } else { line.to_owned() }
}

/// The Bash of Git for Windows. `bash.exe` in `System32` is another system, WSL, with other files.
pub fn git_bash() -> Option<PathBuf> {
    bash_among(&|name| std::env::var_os(name), &|path| path.is_file())
}

/// The one that is named, as for Claude Code, or the one beside `git.exe`. The name counts only from the environment
/// that Blink Code was started with: a project could name a program of its own.
fn bash_among(
    variable: &dyn Fn(&str) -> Option<OsString>,
    is_file: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let is_shell = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_ascii_lowercase();
        path.is_absolute() && ["bash.exe", "sh.exe", "bash", "sh"].iter().any(|shell| name == *shell)
    };
    let named = variable("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from).filter(is_shell);
    let path = variable("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path)
        .filter(|folder| folder.is_absolute() && is_file(&folder.join("git.exe")))
        // `Git\cmd` and `Git\bin`, or `Git\mingw64\bin` from inside its own shell.
        .flat_map(|folder| folder.ancestors().skip(1).take(2).map(Path::to_owned).collect::<Vec<_>>());
    let usual = ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"].iter().filter_map(|name| {
        let folder = PathBuf::from(variable(name)?);
        Some(if *name == "LOCALAPPDATA" { folder.join("Programs/Git") } else { folder.join("Git") })
    });
    let places =
        found.chain(usual).flat_map(|git| ["bin/bash.exe", "usr/bin/bash.exe"].map(|bash| git.join(bash)));
    named.into_iter().chain(places).find(|bash| is_file(bash))
}

/// PowerShell 7 where it is, and otherwise the one that comes with Windows.
fn powershell(variable: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    let (new, old) = if cfg!(windows) { ("pwsh.exe", "powershell.exe") } else { ("pwsh", "powershell") };
    let path = variable("PATH").unwrap_or_default();
    let found =
        std::env::split_paths(&path).filter(|folder| folder.is_absolute()).map(|folder| folder.join(new));
    found.into_iter().find(|program| program.is_file()).unwrap_or_else(|| old.into())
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
        // The Bash of Git takes one `/` for a path.
        for (shell, line, is_there) in [
            (None, "cmd //C made-up-4711", false),
            (None, r"cmd //C '.\made-up-4711.cmd'", true),
            (Some("powershell"), "cmd /C made-up-4711", false),
            (Some("powershell"), r"cmd /C .\made-up-4711.cmd", true),
        ] {
            let mut command = ScriptShell::of(shell).command(line).unwrap();
            let out = command.current_dir(folder.path()).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).contains("planted"), is_there, "{line}: {out:?}");
        }
    }

    /// Bash by its own name is WSL on Windows, so it is never started by that.
    #[test]
    fn a_line_gets_the_shell_it_has_in_claude_code() {
        let (git, windows) = (PathBuf::from("git/bash.exe"), PathBuf::from("powershell.exe"));
        let of = |asked, is_windows, bash: Option<&PathBuf>| {
            ScriptShell::among(asked, is_windows, || bash.cloned(), || windows.clone())
        };
        let posix = |name: &str| ScriptShell::Posix(name.into());
        for (asked, here, with_git, without_git) in [
            (None, posix("sh"), posix("git/bash.exe"), ScriptShell::InsteadOfBash(windows.clone())),
            (Some("bash"), posix("bash"), posix("git/bash.exe"), ScriptShell::NoBash),
            (
                Some("PowerShell"),
                ScriptShell::PowerShell(windows.clone()),
                ScriptShell::PowerShell(windows.clone()),
                ScriptShell::PowerShell(windows.clone()),
            ),
        ] {
            assert_eq!(of(asked, false, None), here, "{asked:?}");
            assert_eq!(of(asked, true, Some(&git)), with_git, "{asked:?}");
            assert_eq!(of(asked, true, None), without_git, "{asked:?}");
        }
        assert!(ScriptShell::NoBash.command("ls").is_err(), "and no other one is started for it");
    }

    #[test]
    fn a_line_that_powershell_only_prints_is_no_guard() {
        for (line, is_text) in [
            (r#" "$HOME/my hooks/guard.sh" "#, true),
            ("'./guard.sh'", true),
            (r#""$HOME/guard.sh" --fast"#, false),
            (r#""a" + "b""#, false),
            ("./guard.sh", false),
            ("\"", false),
            ("", false),
        ] {
            assert_eq!(is_only_text(line), is_text, "{line}");
            let shells = [ScriptShell::InsteadOfBash("p".into()), ScriptShell::PowerShell("p".into())];
            assert_eq!(shells.map(|shell| shell.command(line).is_err()), [is_text, false], "{line}");
        }
    }

    /// Only the folders a hook is told, and only in the form that means them in every shell.
    #[test]
    fn a_line_names_its_folders_in_powershell_too() {
        let line =
            r#"& "${CLAUDE_PROJECT_DIR}/a.ps1" "${BLINKCODE_PLUGIN_ROOT}" ${HOME} $CLAUDE_PROJECT_DIR"#;
        let there = r#"& "${env:CLAUDE_PROJECT_DIR}/a.ps1" "${env:BLINKCODE_PLUGIN_ROOT}" ${HOME} $CLAUDE_PROJECT_DIR"#;
        assert_eq!(for_powershell(line).lines().next(), Some(there));
    }

    #[test]
    fn the_bash_of_git_is_found_where_it_is_named_or_beside_git() {
        let root = std::env::temp_dir();
        let at = |path: &str| root.join(path);
        let files = [
            at("Git/cmd/git.exe"),
            at("Git/bin/bash.exe"),
            at("System32/bash.exe"),
            at("own/bash.exe"),
            at("own/x.exe"),
        ];
        let found = |named: Option<PathBuf>, path: &[PathBuf]| {
            let path = std::env::join_paths(path).unwrap();
            let variable = |name: &str| match name {
                "CLAUDE_CODE_GIT_BASH_PATH" => named.clone().map(OsString::from),
                "PATH" => Some(path.clone()),
                _ => None,
            };
            bash_among(&variable, &|path| files.iter().any(|file| file == path))
        };
        let path = [at("System32"), at("Git/cmd")];
        assert_eq!(found(None, &path), Some(at("Git/bin/bash.exe")));
        assert_eq!(found(None, &path[..1]), None, "WSL is no Bash of Git");
        assert_eq!(found(Some(at("own/bash.exe")), &path), Some(at("own/bash.exe")));
        for wrong in [at("own/x.exe"), at("gone/bash.exe"), "own/bash.exe".into()] {
            assert_eq!(
                found(Some(wrong), &path),
                Some(at("Git/bin/bash.exe")),
                "it is as if nothing was named"
            );
        }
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
