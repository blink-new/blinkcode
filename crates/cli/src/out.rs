//! Words for the person who runs a command. Results go to standard output, so they can be piped;
//! everything else goes to standard error.

use std::{
    io::{self, BufRead, Write},
    path::MAIN_SEPARATOR,
};

/// A line of the result.
pub fn line(text: &str) {
    // A reader that closed the pipe, such as `head`, has what it wants.
    let _ = writeln!(io::stdout(), "{text}");
}

/// Something beside the result.
pub fn note(text: &str) {
    let _ = writeln!(io::stderr(), "{text}");
}

/// The same text with `~` for the home folder of the person, as in `~/.claude/CLAUDE.md`.
pub fn short(text: &str) -> String {
    let home = std::env::home_dir().unwrap_or_default();
    // On a Mac `/var` leads to `/private/var`, and both names come up.
    let real = home.canonicalize().unwrap_or_default();
    let [home, real] = [home, real].map(|home| home.display().to_string());
    let text = with_tilde(text, real.trim_end_matches(MAIN_SEPARATOR));
    with_tilde(&text, home.trim_end_matches(MAIN_SEPARATOR))
}

fn with_tilde(text: &str, home: &str) -> String {
    if home.is_empty() {
        return text.to_owned();
    }
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(at) = rest.find(home) {
        let (before, after) = (&rest[..at], &rest[at + home.len()..]);
        out.push_str(before);
        // Not the end of a longer path, and not the beginning of another name.
        let is_name = |letter: char| letter.is_alphanumeric() || "-_.".contains(letter);
        let is_whole = !out.ends_with(|letter| is_name(letter) || letter == MAIN_SEPARATOR)
            && !after.starts_with(|letter: char| is_name(letter) && letter != '.');
        out.push_str(if is_whole { "~" } else { home });
        rest = after;
    }
    out + rest
}

/// Asks a yes-or-no question. Enter alone is a no.
pub fn ask(question: &str) -> io::Result<bool> {
    write!(io::stderr(), "{question}")?;
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// Progress on one line, in place of what the last call wrote there. Only for a terminal.
pub fn over(text: &str) {
    let _ = write!(io::stderr(), "\r\x1b[K{text}").and_then(|()| io::stderr().flush());
}

/// A failure, in one or two sentences: what happened, and what to do.
pub fn error(text: &str) {
    // Nobody reads it any more when this fails.
    let _ = writeln!(io::stderr(), "{text}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_is_a_tilde_and_other_folders_stay() {
        let home = ["", "home", "ann"].join(std::path::MAIN_SEPARATOR_STR);
        let short = |text: &str| with_tilde(&text.replace('@', &home), &home);
        assert_eq!(short("@/a.md:3: see @/b, and `@`."), "~/a.md:3: see ~/b, and `~`.");
        assert_eq!(short("In @. Not @a, nor /mnt@/x"), short("In ~. Not @a, nor /mnt@/x"));
        assert_eq!(with_tilde("/a/b", ""), "/a/b");
    }
}
