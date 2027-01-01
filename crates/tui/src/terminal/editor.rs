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

/// What it already saved in a file of the person's stays there.
const GAVE_UP: &str = "The editor gave up";

/// Run the editor on `text`. The caller has given the terminal back before. The error says
/// what to tell the person; their draft is as it was.
pub fn edit(text: &str) -> Result<String, String> {
    let draft = Draft::write(text).map_err(|error| format!("No file for the editor: {error}"))?;
    let (program, took) = run(&draft.0)
        .map_err(|why| if why == GAVE_UP { format!("{GAVE_UP}, so nothing was changed") } else { why })?;
    let after =
        fs::read_to_string(&draft.0).map_err(|_| "The editor's file is gone, so nothing was changed")?;
    let after = after.replace("\r\n", "\n");
    if after == text && took < TOO_SOON {
        return Err(format!(
            "{program} closed at once. Editors with a window need a flag, such as code --wait"
        ));
    }
    // Editors end a file with a line feed that nobody typed.
    Ok(after.strip_suffix('\n').filter(|_| !text.ends_with('\n')).unwrap_or(&after).to_owned())
}

/// Open a file of the person's in their editor.
pub fn open(file: &Path) -> Result<(), String> {
    run(file).map(|_| ())
}

/// The name of the editor that ran, and for how long.
fn run(file: &Path) -> Result<(String, Duration), String> {
    for command in editors() {
        let words = split(&command).ok_or(format!("EDITOR has an open quote: {command}"))?;
        let (program, arguments) = words.split_first().ok_or("EDITOR is empty")?;
        let begun = Instant::now();
        match Command::new(program).args(arguments).arg(file).status() {
            // One that isn't on this computer. The next may be.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{program} didn't start: {error}")),
            Ok(status) if status.success() => return Ok((program.clone(), begun.elapsed())),
            Ok(_) => return Err(GAVE_UP.to_owned()),
        }
    }
    Err("No editor was found. Set EDITOR to the one you use".to_owned())
}

/// The person's own one, and those that a computer may have.
fn editors() -> Vec<String> {
    let set = |name: &&str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
    let usual: &[&str] = if cfg!(windows) { &["notepad"] } else { &["nvim", "vim", "vi", "nano"] };
    let own = ["VISUAL", "EDITOR"].iter().find_map(set);
    own.into_iter().chain(usual.iter().map(|name| (*name).to_owned())).collect()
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
