//! Opening an address or a file with the program the person uses for it.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    process::{Command, Stdio},
};

/// What the person is told afterwards.
pub fn open(address: &str) -> String {
    if !may_open(address) {
        return format!(
            "Not opened, it is neither a web page nor a file here: {}",
            crate::text::exact(address)
        );
    }
    let variable = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let is_remote = variable("SSH_CONNECTION") || variable("SSH_TTY");
    let has_screen =
        cfg!(any(target_os = "macos", windows)) || variable("DISPLAY") || variable("WAYLAND_DISPLAY");
    // A browser started here would open on the other computer, or be a text one in this terminal.
    if is_remote || !has_screen {
        return format!("Nothing can open it from here: {address}");
    }
    // The address is one argument. No shell ever reads it.
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let started = Command::new(program)
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match started {
        Ok(_) => format!("Opened {address}"),
        Err(_) => format!("Nothing can open it from here: {address}"),
    }
}

/// Web pages, and files inside the project. Everything else could be a command in disguise.
fn may_open(address: &str) -> bool {
    if address.starts_with("https://") || address.starts_with("http://") {
        return !address.contains(|letter: char| letter.is_control() || letter.is_whitespace());
    }
    if address.contains("://") || address.starts_with('-') || address.contains(':') && !cfg!(windows) {
        return false;
    }
    let Ok(here) = std::env::current_dir().and_then(|here| here.canonicalize()) else { return false };
    Path::new(address).canonicalize().is_ok_and(|path| path.is_file() && path.starts_with(here))
}

/// The last part of a file that something may still write to.
pub fn end_of_file(path: &Path) -> Result<String, String> {
    const MOST: u64 = 64 * 1024;
    let read = || {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(MOST)))?;
        let mut bytes = Vec::new();
        file.take(MOST).read_to_end(&mut bytes)?;
        Ok::<_, std::io::Error>(String::from_utf8_lossy(&bytes).into_owned())
    };
    read().map_err(|error| format!("What it printed can't be read: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TUI-145
    #[test]
    fn only_pages_and_files_of_the_project_open() {
        for address in ["https://a.b/$(id)", "http://localhost:3000", "Cargo.toml"] {
            assert!(may_open(address), "{address}");
        }
        for address in [
            "file:///etc/passwd",
            "/etc/passwd",
            "../../../etc/passwd",
            "javascript:alert(1)",
            "vscode://x",
            "ms-msdt:/id",
            "-a Calculator",
            "https://a.b/\nrm",
            "no-such-file",
        ] {
            assert!(!may_open(address), "{address}");
        }
    }
}
