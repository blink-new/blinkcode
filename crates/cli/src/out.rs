//! Words for the person who runs a command. Results go to standard output, so they can be piped;
//! everything else goes to standard error.

use std::{
    borrow::Cow,
    io::{self, BufRead, IsTerminal, Write},
    path::MAIN_SEPARATOR,
};

/// The words as this stream gets them. A terminal gets text only, a pipe and a file every letter as it is.
pub fn fit<'a>(stream: &impl IsTerminal, text: &'a str) -> Cow<'a, str> {
    if stream.is_terminal() { blinkcode_tui::prose(text) } else { Cow::Borrowed(text) }
}

/// A line of the result.
pub fn line(text: &str) {
    // A reader that closed the pipe, such as `head`, has what it wants.
    let _ = writeln!(io::stdout(), "{}", fit(&io::stdout(), text));
}

/// A line of the result, broken between words where the terminal ends. A pipe gets it whole.
pub fn folded(text: &str) {
    let size = io::stdout().is_terminal().then(crossterm::terminal::size);
    match size.and_then(Result::ok).filter(|(columns, _)| *columns > 0) {
        Some((columns, _)) => fold(text, columns.into()).iter().for_each(|row| line(row)),
        None => line(text),
    }
}

/// The rows after the first begin below its words, behind the mark of a list. A word that is longer than a row
/// stays whole.
fn fold(text: &str, width: usize) -> Vec<String> {
    let words = text.trim_start_matches([' ', '+', '-', '=']);
    let indent = " ".repeat(text.len() - words.len());
    let mut rows = Vec::new();
    let mut row = text[..indent.len()].to_owned();
    let mut is_empty = true;
    for word in words.split(' ') {
        if !is_empty && row.chars().count() + 1 + word.chars().count() > width {
            rows.push(std::mem::replace(&mut row, indent.clone()));
            is_empty = true;
        }
        if !is_empty {
            row.push(' ');
        }
        row.push_str(word);
        is_empty = false;
    }
    rows.push(row);
    rows
}

/// Commands, paths and other data to show verbatim beside the result.
pub fn literal_note(text: &str) {
    let _ = writeln!(io::stderr(), "{}", fit(&io::stderr(), text));
}

/// Only app messages carry markup. Leave pipes, commands, JSON and other literal output alone.
fn message(mut stream: impl Write + IsTerminal, text: &str) {
    if text.contains('`') && stream.is_terminal() {
        let depth = blinkcode_tui::Setup::from_environment().depth;
        let mut shown = blinkcode_tui::Theme::new(depth, None).message(text);
        shown.push(b'\n');
        let _ = stream.write_all(&shown);
    } else {
        let text = fit(&stream, text);
        let _ = writeln!(stream, "{text}");
    }
}

/// An explanation as part of the result.
pub fn advice(text: &str) {
    message(io::stdout(), text);
}

/// A hint beside the result.
pub fn note(text: &str) {
    message(io::stderr(), text);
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
    Ok(matches!(answer(question)?.to_lowercase().as_str(), "y" | "yes"))
}

/// Asks for a few words. Without anybody there it gets none.
pub fn answer(question: &str) -> io::Result<String> {
    write!(io::stderr(), "{}", fit(&io::stderr(), question))?;
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer)?;
    Ok(answer.trim().to_owned())
}

/// Progress on one line, in place of what the last call wrote there. Only for a terminal.
pub fn over(text: &str) {
    let _ = write!(io::stderr(), "\r\x1b[K{text}").and_then(|()| io::stderr().flush());
}

/// A failure, in one or two sentences: what happened, and what to do.
pub fn error(text: &str) {
    note(text);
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

    /// 3F4: rows end between words, and what belongs to a mark stands below its words.
    #[test]
    fn a_long_line_is_broken_between_words() {
        let text = "  - model: use `--model openai:gpt-6.3-astra` after that";
        let rows = ["  - model: use", "    `--model", "    openai:gpt-6.3-astra`", "    after that"];
        assert_eq!(fold(text, 16), rows);
        assert_eq!(fold(text, 200), [text]);
        assert_eq!(fold("", 10), [""]);
    }
}
