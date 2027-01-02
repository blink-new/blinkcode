//! Getting text into the person's clipboard, which may be on another computer than we are.
//!
//! A terminal takes text through OSC 52 and never says whether it did. So the program only
//! claims success when a clipboard program said so.

use std::{
    io::{self, Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use blinkcode_api::Start as _;

use super::inbox::{Inbox, Message};
use crate::attach::is_picture;

/// A large picture takes the other program a moment.
const SLOWEST: Duration = Duration::from_secs(10);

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

impl Copied {
    /// `what` stands in the middle of the sentence.
    pub fn words(&self, what: &str) -> String {
        match self {
            Self::Yes => format!("Copied {what}"),
            Self::Sent => format!("Sent {what} to the terminal's clipboard"),
            Self::File(path) => format!("Too long for the terminal's clipboard. It is in {path}"),
            Self::No(why) => format!("Not copied: {why}"),
        }
    }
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

/// Copies on a thread of its own, and says to the inbox what came of it.
pub fn copy_beside(inbox: &Inbox, text: String, what: String) {
    let inbox = inbox.clone();
    std::thread::spawn(move || {
        let write = |bytes: &[u8]| {
            inbox.system(Message::Codes(bytes.to_vec()));
            Ok(())
        };
        let how = copy(&text, write);
        inbox.system(Message::Copied { what, how });
    });
}

/// `write` sends bytes to the terminal.
fn copy(text: &str, write: impl Fn(&[u8]) -> io::Result<()>) -> Copied {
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
    let Ok(mut child) = command.start() else { return false };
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

/// What somebody copied.
#[derive(Debug, PartialEq, Eq)]
pub enum Taken {
    Picture(Vec<u8>),
    Text(String),
    /// Why there is nothing, in a sentence.
    Nothing(String),
}

/// Runs off the drawing thread.
pub fn take() -> Taken {
    let variable = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    choose(&sources(&variable, std::env::consts::OS), answer).unwrap_or_else(|| {
        Taken::Nothing(if variable("SSH_CONNECTION") {
            "The clipboard is on your own computer, out of reach from here. Drag the file in, or name it with @"
                .into()
        } else {
            "There is nothing in the clipboard that can be put in here".into()
        })
    })
}

/// `BM25` begins like a picture and is none, and not every program writes UTF-8.
fn is_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && (std::str::from_utf8(bytes).is_ok() || !is_picture(bytes))
}

/// A browser that copies a picture puts its address beside it.
fn is_one_address(text: &str) -> bool {
    let begins = ["https://", "http://", "blob:", "data:image/"].iter().any(|start| text.starts_with(start));
    begins && !text.contains(char::is_whitespace)
}

/// Text wins over a picture, unless it is only the address of one. What comes back counts and not what was asked for: a clipboard that
/// `xclip` holds answers every question with what is in it, also the one for a picture with a text.
fn choose(
    (picture, text): &(Vec<Program>, Vec<Program>),
    ask: impl Fn(&str, &[&str]) -> Option<Vec<u8>>,
) -> Option<Taken> {
    let text = text.iter().find_map(|(program, arguments)| {
        let bytes = ask(program, arguments).filter(|bytes| is_text(bytes))?;
        let text = String::from_utf8_lossy(&bytes);
        (!text.trim().is_empty()).then(|| text.trim_end_matches(['\r', '\n']).to_owned())
    });
    let picture = || {
        picture.iter().find_map(|(program, arguments)| {
            let bytes = decoded(program, ask(program, arguments)?)?;
            is_picture(&bytes).then_some(Taken::Picture(bytes))
        })
    };
    match text {
        Some(text) if is_one_address(text.trim()) => picture().or(Some(Taken::Text(text))),
        Some(text) => Some(Taken::Text(text)),
        None => picture(),
    }
}

type Program = (&'static str, &'static [&'static str]);

const WINDOWS_PICTURE: &str = "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
     $i = [Windows.Forms.Clipboard]::GetImage(); if ($i) { $m = New-Object IO.MemoryStream; \
     $i.Save($m, [Drawing.Imaging.ImageFormat]::Png); [Convert]::ToBase64String($m.ToArray()) }";

/// Who can say what is in the clipboard: pictures, and text.
fn sources(variable: &dyn Fn(&str) -> bool, system: &str) -> (Vec<Program>, Vec<Program>) {
    let is_wayland = variable("WAYLAND_DISPLAY");
    let is_wsl = variable("WSL_DISTRO_NAME");
    match system {
        "macos" => (vec![("osascript", &["-e", "the clipboard as «class PNGf»"])], vec![("pbpaste", &[])]),
        "windows" => (
            vec![("powershell.exe", &["-NoProfile", "-STA", "-Command", WINDOWS_PICTURE])],
            vec![("powershell.exe", &["-NoProfile", "-Command", "Get-Clipboard -Raw"])],
        ),
        _ if is_wsl => (
            vec![("powershell.exe", &["-NoProfile", "-STA", "-Command", WINDOWS_PICTURE])],
            vec![("powershell.exe", &["-NoProfile", "-Command", "Get-Clipboard -Raw"])],
        ),
        _ if is_wayland => (
            vec![("wl-paste", &["--no-newline", "--type", "image/png"])],
            vec![("wl-paste", &["--no-newline", "--type", "text"])],
        ),
        _ if variable("DISPLAY") => (
            vec![("xclip", &["-selection", "clipboard", "-t", "image/png", "-o"])],
            vec![("xclip", &["-selection", "clipboard", "-o"]), ("xsel", &["--clipboard", "--output"])],
        ),
        _ => (Vec::new(), Vec::new()),
    }
}

/// Some programs give the bytes themselves, some write them out.
fn decoded(program: &str, bytes: Vec<u8>) -> Option<Vec<u8>> {
    let text = || String::from_utf8_lossy(&bytes).trim().to_owned();
    let bytes = match program {
        // `«data PNGf89504E47…»`
        "osascript" => {
            let text = text();
            let hex = text.split_once("PNGf")?.1.trim_end_matches('»');
            (0..hex.len() / 2).map(|at| u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok()).collect()
        }
        "powershell.exe" => from_base64(&text()),
        _ => Some(bytes),
    };
    bytes.filter(|bytes| !bytes.is_empty())
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut number, mut bits) = (0u32, 0);
    for letter in text.bytes().filter(|letter| *letter != b'=' && !letter.is_ascii_whitespace()) {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        (number, bits) = (number << 6 | u32::from(value), bits + 6);
        if bits >= 8 {
            bits -= 8;
            out.push((number >> bits) as u8);
        }
    }
    Some(out)
}

/// What a program says, when it ends well and in time.
fn answer(program: &str, arguments: &[&str]) -> Option<Vec<u8>> {
    let mut command = Command::new(program);
    command.args(arguments).env("LC_CTYPE", "UTF-8");
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.start().ok()?;
    let mut output = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = output.read_to_end(&mut bytes);
        // Nobody waits any more when it took too long.
        let _ = send.send(read.map(|_| bytes));
    });
    let bytes = receive.recv_timeout(SLOWEST);
    if bytes.is_err() {
        let _ = child.kill();
    }
    let is_good = child.wait().is_ok_and(|status| status.success());
    bytes.ok()?.ok().filter(|_| is_good)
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

    #[test]
    fn a_picture_is_read_however_the_program_writes_it() {
        let png = [0x89, b'P', b'N', b'G', 13, 10, 0];
        let hex: String = png.iter().map(|byte| format!("{byte:02X}")).collect();
        assert_eq!(decoded("osascript", format!("«data PNGf{hex}»\n").into_bytes()), Some(png.to_vec()));
        assert_eq!(
            decoded("powershell.exe", format!("{}\r\n", base64(&png)).into_bytes()),
            Some(png.to_vec())
        );
        assert_eq!(decoded("wl-paste", png.to_vec()), Some(png.to_vec()));
        for nothing in ["", "missing value"] {
            assert_eq!(decoded("osascript", nothing.into()), None);
        }
        assert_eq!(decoded("powershell.exe", b"\r\n".to_vec()), None);
    }

    /// TUI-202: text is put in as text, whoever holds it and whatever else is there.
    #[test]
    fn text_wins_over_a_picture_and_is_never_taken_for_one() {
        let png = b"\x89PNG\r\n\x1a\n\0\0".as_slice();
        let linux = sources(&|name| name == "DISPLAY", "linux");
        let take = |of_picture: Option<&[u8]>, of_text: Option<&[u8]>| {
            choose(&linux, |_, arguments| {
                let asks_for_picture = arguments.contains(&"image/png");
                if asks_for_picture { of_picture } else { of_text }.map(<[u8]>::to_vec)
            })
        };
        let text = |text: &str| Some(Taken::Text(text.into()));
        let picture = || Some(Taken::Picture(png.to_vec()));
        // `xclip` with a text in it, and with a picture in it.
        assert_eq!(take(Some(b"one\ntwo\n"), Some(b"one\ntwo\n")), text("one\ntwo"));
        assert_eq!(take(Some(png), Some(png)), picture());
        assert_eq!(take(Some(b"BM25 ranks"), Some(b"BM25 ranks")), text("BM25 ranks"));
        // Copied in a browser. An address alone stays text, and so do words around one.
        let address = b"https://example.com/a.png?w=2".as_slice();
        assert_eq!(take(Some(png), Some(address)), picture());
        for alone in [None, Some(address)] {
            assert_eq!(take(alone, Some(address)), text("https://example.com/a.png?w=2"));
        }
        assert_eq!(take(Some(png), Some(b"see https://a.b/c.png")), text("see https://a.b/c.png"));
        // Cells of a table are both. A picture alone comes without a text, or with an empty one.
        assert_eq!(take(Some(png), Some(b"1\t2")), text("1\t2"));
        assert_eq!((take(Some(png), None), take(Some(png), Some(b" \n"))), (picture(), picture()));
        assert_eq!((take(None, None), take(Some(b"?"), None)), (None, None));
    }

    /// The clipboard of the system itself, with what people put there. A person's own would be lost, so only CI
    /// runs it. There is one for all tests: `.config/nextest.toml` says who else needs it.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_clipboard_of_a_mac_is_read_as_it_is() {
        use crate::attach::{Dropped, picture};
        if std::env::var_os("CI").is_none() {
            return;
        }
        const PNG: &str = "89504E470D0A1A0A0000000D49484452000000010000000108000000003A7E9B550000000A4944415478\
                           9C636000000002000148AFA4710000000049454E44AE426082";
        let put = |what: &str| {
            let script = format!("set the clipboard to {what}");
            let done = Command::new("osascript").args(["-e", &script]).output().unwrap();
            assert!(done.status.success(), "{script}: {}", String::from_utf8_lossy(&done.stderr));
        };
        let both = |text: &str| format!("{{text:\"{text}\", «class PNGf»:«data PNGf{PNG}»}}");
        let is_whole = |taken: Taken| match taken {
            Taken::Picture(bytes) => matches!(picture("copied", &bytes, false), Dropped::Image(..)),
            other => panic!("no picture: {other:?}"),
        };

        assert_eq!(copy("first line\nsecond line é", |_| Ok(())), Copied::Yes);
        assert_eq!(take(), Taken::Text("first line\nsecond line é".into()));
        put(&format!("«data PNGf{PNG}»"));
        assert!(is_whole(take()));
        put(&both("https://example.com/a.png"));
        assert!(is_whole(take()));
        put(&both("two words"));
        assert_eq!(take(), Taken::Text("two words".into()));
    }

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
