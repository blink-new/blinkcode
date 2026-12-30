//! Writing the prompt in the person's own editor.

use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

/// An editor that is done this soon has opened a window and gone.
const TOO_SOON: Duration = Duration::from_millis(400);

/// Run the editor on `text`. The caller has given the terminal back before. The error says
/// what to tell the person; their draft is as it was.
pub fn edit(text: &str) -> Result<String, String> {
    let draft = Draft::write(text).map_err(|error| format!("No file for the editor: {error}"))?;
    let begun = Instant::now();
    let program = open(&draft.0)?;
    let after =
        fs::read_to_string(&draft.0).map_err(|_| "The editor's file is gone, so the prompt is as it was")?;
    let after = after.replace("\r\n", "\n");
    if after == text && begun.elapsed() < TOO_SOON {
        return Err(format!(
            "{program} closed at once. Editors with a window need a flag, such as code --wait"
        ));
    }
    // Editors end a file with a line feed that nobody typed.
    Ok(after.strip_suffix('\n').filter(|_| !text.ends_with('\n')).unwrap_or(&after).to_owned())
}

/// Open a file in the editor the person has set, and give its name when it is done.
pub fn open(file: &Path) -> Result<String, String> {
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
    let default = if cfg!(windows) { "notepad" } else { "vi" };
    let command = set("VISUAL").or_else(|| set("EDITOR")).unwrap_or_else(|| default.to_owned());
    let words = split(&command).ok_or(format!("EDITOR has an open quote: {command}"))?;
    let (program, arguments) = words.split_first().ok_or("EDITOR is empty")?;
    let status = Command::new(program).args(arguments).arg(file).status();
    match status {
        Err(error) => {
            return Err(format!("{program} didn't start: {error}. VISUAL or EDITOR says which editor"));
        }
        Ok(status) if !status.success() => {
            return Err("The editor gave up, so nothing was changed".to_owned());
        }
        Ok(_) => {}
    }
    Ok(program.clone())
}

/// Words as a shell reads them, for `EDITOR="code --wait"` and paths with spaces.
fn split(command: &str) -> Option<Vec<String>> {
    // On Windows a backslash is part of a path.
    crate::attach::split(&if cfg!(windows) { command.replace('\\', "\\\\") } else { command.to_owned() })
}

/// A file only this person can read, with a name nobody can guess, gone afterwards.
struct Draft(PathBuf);

impl Draft {
    fn write(text: &str) -> io::Result<Self> {
        let random =
            std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), Instant::now());
        let path = std::env::temp_dir().join(format!("blinkcode-prompt-{random:016x}.md"));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&path)?.write_all(text.as_bytes())?;
        Ok(Self(path))
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        // It may be gone already.
        let _ = fs::remove_file(&self.0);
    }
}
