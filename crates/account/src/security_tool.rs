//! The keychain of macOS, by the system's own command `security`.
//!
//! macOS lets only the program that made an entry read it without a question, and knows a program by
//! its signature. Ours has none from Apple yet, so each version would be another program, and after an
//! update a window would ask for the password. `security` stays the same over all our versions.

use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use base64::{Engine, prelude::BASE64_STANDARD};
use blinkcode_api::Start as _;

const TOOL: &str = "/usr/bin/security";
/// As the person sees it in the program Keychain Access.
const SERVICE: &str = "Blink Code";
/// Longer than anybody waits here. A window that asks a person for a password needs its time.
const PATIENCE: Duration = Duration::from_secs(60);
/// `security` ends with this when there is no such entry.
const NOT_FOUND: i32 = 44;
/// The longest line that `security -i` reads whole, with its end.
const LONGEST_LINE: usize = 4_095;
/// What one entry takes, in units of UTF-16. Each may have three bytes, which become four letters.
pub const MOST: usize = 900;

pub fn get(name: &str) -> Result<Option<String>, String> {
    let ended = run(&["find-generic-password", "-s", SERVICE, "-a", name, "-w"], "")?;
    match ended.code {
        Some(0) => {}
        Some(NOT_FOUND) => return Ok(None),
        _ => return Err(ended.why()),
    }
    let damaged = |_| "the entry is damaged".to_owned();
    let bytes = BASE64_STANDARD.decode(ended.out.trim()).map_err(|error| damaged(error.to_string()))?;
    String::from_utf8(bytes).map(Some).map_err(|error| damaged(error.to_string()))
}

/// The secret goes in by standard input: every program of the computer can read arguments.
pub fn set(name: &str, value: &str) -> Result<(), String> {
    let value = BASE64_STANDARD.encode(value);
    let line = format!("add-generic-password -U -s {} -a {} -w {value}\n", quoted(SERVICE), quoted(name));
    if line.len() > LONGEST_LINE || line.matches('\n').count() != 1 {
        return Err("too long for the keychain".into());
    }
    let ended = run(&["-i"], &line)?;
    // It ends well even when the line inside it failed, so only a look says whether it is there.
    let there = run(&["find-generic-password", "-s", SERVICE, "-a", name, "-w"], "")?;
    if there.code == Some(0) && there.out.trim() == value { Ok(()) } else { Err(ended.why()) }
}

pub fn remove(name: &str) -> Result<(), String> {
    let ended = run(&["delete-generic-password", "-s", SERVICE, "-a", name], "")?;
    if matches!(ended.code, Some(0 | NOT_FOUND)) { Ok(()) } else { Err(ended.why()) }
}

/// For the reader of `security -i`, which knows the quotes of a shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

struct Ended {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Ended {
    /// Its last words, which never hold the secret: it names functions and reasons.
    fn why(&self) -> String {
        let said = self.err.lines().rfind(|line| !line.trim().is_empty()).unwrap_or("it gave no reason");
        said.trim().trim_start_matches("security: ").chars().filter(|c| !c.is_control()).take(200).collect()
    }
}

fn run(arguments: &[&str], input: &str) -> Result<Ended, String> {
    let words = |error: std::io::Error| error.to_string();
    let mut child = Command::new(TOOL)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .start()
        .map_err(words)?;
    if let Some(mut pipe) = child.stdin.take() {
        // What it answers and says fits into the pipes, so nobody waits for the other.
        pipe.write_all(input.as_bytes()).map_err(words)?;
    }
    let code = wait(&mut child)?;
    let (mut out, mut err) = (String::new(), String::new());
    child.stdout.take().map(|mut pipe| pipe.read_to_string(&mut out)).transpose().map_err(words)?;
    child.stderr.take().map(|mut pipe| pipe.read_to_string(&mut err)).transpose().map_err(words)?;
    Ok(Ended { code, out, err })
}

fn wait(child: &mut Child) -> Result<Option<i32>, String> {
    let since = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Ok(status.code());
        }
        if since.elapsed() > PATIENCE {
            // Gone already, or it can't be ended: either way nobody waits for it any longer.
            let _ = child.kill();
            let _ = child.wait();
            return Err("no response".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
