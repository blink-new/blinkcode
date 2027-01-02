//! The keychain of macOS, by the system's own command `security`.
//!
//! macOS lets only the program that made an entry read it without a question, and knows a program by
//! its signature. Ours has none from Apple yet, so each version would be another program, and after an
//! update a window would ask for the password. `security` stays the same over all our versions.

use std::{
    process::{Command, Output},
    time::Duration,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use blinkcode_api::output_within;
use security_framework::item::{ItemClass, ItemSearchOptions, Limit, SearchResult};

const TOOL: &str = "/usr/bin/security";
/// As the person sees it in the program Keychain Access.
const SERVICE: &str = "Blink Code";
/// Longer than anybody waits here. A window that asks a person for a password needs its time.
const PATIENCE: Duration = Duration::from_secs(60);
/// `security` ends with this when there is no such entry.
const NOT_FOUND: i32 = 44;
/// `errSecItemNotFound`, which the system's library says.
const NO_ITEM: i32 = -25_300;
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

/// Asked by ourselves and not by the tool, which only lists everything that the person has. What an entry is called
/// isn't protected, so macOS asks nobody, and one for which it would is left out.
pub fn names() -> Result<Option<Vec<String>>, String> {
    names_in(ItemSearchOptions::new().service(SERVICE)).map(Some)
}

fn names_in(search: &mut ItemSearchOptions) -> Result<Vec<String>, String> {
    let search = search.class(ItemClass::generic_password()).load_attributes(true).limit(Limit::All);
    match search.skip_authenticated_items(true).search() {
        Ok(found) => {
            let name = |one: &SearchResult| one.simplify_dict()?.remove("acct");
            Ok(found.iter().filter_map(name).collect())
        }
        Err(error) if error.code() == NO_ITEM => Ok(Vec::new()),
        Err(error) => Err(error.to_string()),
    }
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
    let mut command = Command::new(TOOL);
    command.args(arguments);
    let done =
        output_within(&mut command, Some(input.into()), PATIENCE).map_err(|error| error.to_string())?;
    let Output { status, stdout, stderr } = done.ok_or("no response")?;
    let text = |bytes| String::from_utf8(bytes).map_err(|error| error.utf8_error().to_string());
    Ok(Ended { code: status.code(), out: text(stdout)?, err: text(stderr)? })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use security_framework::os::macos::keychain::SecKeychain;

    use super::*;

    /// A keychain of its own in a temporary file, on the machines of CI, which are thrown away. Nobody is there who
    /// could answer a window, so a question would never end.
    #[test]
    fn the_names_are_told_without_a_window() {
        if std::env::var_os("GITHUB_ACTIONS").is_none() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("own.keychain-db");
        let place = file.to_str().unwrap();
        let tool = |arguments: &[&str]| {
            let ended = run(arguments, "").unwrap();
            assert_eq!(ended.code, Some(0), "{}", ended.why());
        };
        let names = || {
            let own = [SecKeychain::open(&file).unwrap()];
            let mut names = names_in(ItemSearchOptions::new().service(SERVICE).keychains(&own)).unwrap();
            names.sort();
            names
        };
        tool(&["create-keychain", "-p", "pw", place]);
        assert_eq!(names(), Vec::<String>::new());
        // Nobody may read these without a question, not even the tool that made them.
        for (service, account) in [(SERVICE, "openai"), (SERVICE, "deepseek"), ("Somebody else", "theirs")] {
            tool(&["add-generic-password", "-s", service, "-a", account, "-w", "c2s=", "-T", "", place]);
        }
        assert_eq!(names(), ["deepseek", "openai"]);
        tool(&["lock-keychain", place]);
        assert_eq!(names(), ["deepseek", "openai"], "also while it is locked");
        tool(&["delete-keychain", place]);
    }
}
