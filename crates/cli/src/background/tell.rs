//! Tells the person through their system what a session does that they don't see.

use std::{
    path::Path,
    process::{Command, Stdio},
};

/// Shows a notification. A system without that shows nothing, and nobody waits for it. It says only
/// where something waits, because others may see the screen.
pub fn person(folder: &Path, what: &str) {
    let folder = folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy();
    let mut command = notification(&format!("{folder}: {what}"));
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Ok(mut child) = command.spawn() {
        std::thread::spawn(move || child.wait());
    }
}

const TITLE: &str = "Blink Code";

/// By its full path, because every Mac has it there, and a program of this name in another place is none of ours.
#[cfg(target_os = "macos")]
fn notification(text: &str) -> Command {
    let mut command = Command::new("/usr/bin/osascript");
    // The words are arguments and never a part of the script.
    for line in
        ["on run words", "display notification (item 1 of words) with title (item 2 of words)", "end run"]
    {
        command.args(["-e", line]);
    }
    command.args(["--", text, TITLE]);
    command
}

#[cfg(not(target_os = "macos"))]
fn notification(text: &str) -> Command {
    let mut command = Command::new("notify-send");
    // It reads the text as markup, and a folder can be called `<b>`.
    let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    command.args(["--app-name=Blink Code", "--", TITLE, &text]);
    command
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_no_part_of_the_script() {
        let command = notification("\" & (do shell script \"id\"): the work is done.");
        assert_eq!(command.get_program(), "/usr/bin/osascript");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args[6..], ["--", "\" & (do shell script \"id\"): the work is done.", TITLE]);
    }
}
