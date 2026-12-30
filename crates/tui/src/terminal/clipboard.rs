//! Getting text into the person's clipboard, which may be on another computer than we are.
//!
//! A terminal takes text through OSC 52 and never says whether it did. So the program only
//! claims success when a clipboard program said so.

use std::{
    io::{self, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Many terminals drop longer text without a word.
const MAX_OSC52: usize = 74_000;
/// A clipboard program whose display can't be reached hangs.
const PATIENCE: Duration = Duration::from_millis(1_000);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Copied {
    Yes,
    /// Handed to the terminal, which doesn't answer.
    Sent,
    /// Too long for that way, so it is in this file.
    File(String),
    No(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Program(&'static str, &'static [&'static str]),
    Terminal,
}

/// The ways to try, best first.
fn ways(variable: &dyn Fn(&str) -> bool, system: &str) -> Vec<Way> {
    // Programs here would fill the clipboard of the remote computer.
    let is_remote = variable("SSH_CONNECTION") || variable("SSH_TTY");
    if variable("TMUX") {
        return vec![Way::Program("tmux", &["load-buffer", "-w", "-"]), Way::Terminal];
    }
    let mut ways = Vec::new();
    if !is_remote {
        match system {
            "macos" => ways.push(Way::Program("pbcopy", &[])),
            "windows" => ways.push(Way::Program("clip.exe", &[])),
            _ => {
                if variable("WSL_DISTRO_NAME") {
                    ways.push(Way::Program("clip.exe", &[]));
                }
                if variable("WAYLAND_DISPLAY") {
                    ways.push(Way::Program("wl-copy", &[]));
                }
                if variable("DISPLAY") {
                    ways.push(Way::Program("xclip", &["-selection", "clipboard"]));
                    ways.push(Way::Program("xsel", &["--clipboard", "--input"]));
                }
            }
        }
    }
    ways.push(Way::Terminal);
    ways
}

/// Runs off the drawing thread. `write` sends bytes to the terminal.
pub fn copy(text: &str, write: impl Fn(&[u8]) -> io::Result<()>) -> Copied {
    let variable = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    for way in ways(&variable, std::env::consts::OS) {
        match way {
            Way::Program(program, arguments) => {
                if run(program, arguments, text) {
                    return Copied::Yes;
                }
            }
            Way::Terminal if text.len().div_ceil(3) * 4 <= MAX_OSC52 => {
                return match write(&osc52(text)) {
                    Ok(()) => Copied::Sent,
                    Err(error) => Copied::No(error.to_string()),
                };
            }
            Way::Terminal => return to_file(text),
        }
    }
    Copied::No("there is no clipboard".to_owned())
}

fn run(program: &str, arguments: &[&str], text: &str) -> bool {
    let mut command = Command::new(program);
    // Without a UTF-8 locale `pbcopy` garbles everything that isn't English.
    command.args(arguments).env("LC_CTYPE", "UTF-8");
    command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else { return false };
    let bytes = if program == "clip.exe" {
        std::iter::once(0xfeff).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()
    } else {
        text.as_bytes().to_vec()
    };
    if let Some(mut input) = child.stdin.take() {
        // Written on its own thread: a program that hangs doesn't read either.
        std::thread::spawn(move || input.write_all(&bytes));
    }
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(_) => return false,
        }
    }
    // It is of no use any more, whether or not it can be ended.
    let _ = child.kill();
    let _ = child.wait();
    false
}

fn to_file(text: &str) -> Copied {
    let path = std::env::temp_dir().join(format!("blinkcode-copy-{}.txt", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(&path).and_then(|mut file| file.write_all(text.as_bytes())) {
        Ok(()) => Copied::File(path.display().to_string()),
        Err(error) => Copied::No(error.to_string()),
    }
}

fn osc52(text: &str) -> Vec<u8> {
    format!("\x1b]52;c;{}\x1b\\", base64(text.as_bytes())).into_bytes()
}

pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let number =
            chunk.iter().fold(0u32, |number, byte| number << 8 | u32::from(*byte)) << (8 * (3 - chunk.len()));
        for at in 0..4 {
            let is_filled = at <= chunk.len();
            let letter = LETTERS[(number >> (18 - 6 * at) & 63) as usize];
            out.push(if is_filled { letter as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(set: &[&str], system: &str) -> Way {
        ways(&|name| set.contains(&name), system)[0]
    }

    /// TUI-128, TUI-129, TUI-131
    #[test]
    fn the_clipboard_of_the_person_is_used() {
        assert_eq!(first(&[], "macos"), Way::Program("pbcopy", &[]));
        assert_eq!(first(&["SSH_CONNECTION", "DISPLAY"], "linux"), Way::Terminal);
        assert_eq!(first(&["SSH_CONNECTION"], "macos"), Way::Terminal);
        assert!(matches!(first(&["TMUX", "SSH_TTY"], "linux"), Way::Program("tmux", _)));
        assert!(matches!(first(&["WAYLAND_DISPLAY", "DISPLAY"], "linux"), Way::Program("wl-copy", _)));
        assert_eq!(first(&[], "linux"), Way::Terminal);
    }

    /// TUI-133
    #[test]
    fn any_language_survives() {
        for (text, wanted) in [("", ""), ("a", "YQ=="), ("ab", "YWI="), ("abc", "YWJj"), ("é🎉", "w6nwn46J")]
        {
            assert_eq!(base64(text.as_bytes()), wanted, "{text}");
        }
        assert_eq!(osc52("a"), b"\x1b]52;c;YQ==\x1b\\");
    }

    /// TUI-138
    #[test]
    #[cfg(unix)]
    fn a_program_that_hangs_is_given_up() {
        let begun = Instant::now();
        assert!(!run("sleep", &["90"], &"x".repeat(1_000_000)));
        assert!(begun.elapsed() < Duration::from_secs(60), "it was waited for");
        assert!(!run("no-such-clipboard-program", &[], "x"));
        assert!(run("cat", &[], "x"));
    }
}
