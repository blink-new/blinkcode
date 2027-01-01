//! One line to write in, of any length: an address, a name, a whole `curl` command from a page. A
//! hidden one is for keys and passwords. It says how much is in it and never what.

use blinkcode_protocol::Secret;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroize;

use crate::{
    format,
    input::{Code, Key},
    look::signs,
    style::{SOFT, TEXT},
    text::{self, Line},
};

/// More than any key or address, and less than a file that was pasted by mistake.
const LONGEST: usize = 64 * 1024;
const DOTS: usize = 24;
/// For a password, whatever its length is.
const QUIET_DOTS: usize = 12;

#[derive(Default)]
pub struct Field {
    text: String,
    /// Bytes before the cursor.
    cursor: usize,
    is_hidden: bool,
    /// It doesn't say how much is in it.
    is_quiet: bool,
}

/// What was typed is gone with the field that held it.
impl Drop for Field {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}

/// Neither a log nor a failed test may show what a hidden one holds.
impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = if self.is_hidden { "hidden" } else { &self.text };
        f.debug_struct("Field").field("text", &text).finish_non_exhaustive()
    }
}

impl Field {
    /// For a key. It has room for all it can take from the beginning: text that grows is copied to a new place,
    /// and the old one would keep the beginning of a key.
    pub fn hidden() -> Self {
        Self { text: String::with_capacity(LONGEST), cursor: 0, is_hidden: true, is_quiet: false }
    }

    /// The same for a password. How long that is is nobody's business.
    pub fn secret() -> Self {
        let mut field = Self::hidden();
        field.is_quiet = true;
        field
    }

    pub fn with(text: &str) -> Self {
        Self { text: text.to_owned(), cursor: text.len(), is_hidden: false, is_quiet: false }
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// What was written, exactly. Empty for a hidden one, which only gives it with [`Self::take`].
    pub fn text(&self) -> &str {
        if self.is_hidden { "" } else { &self.text }
    }

    /// Give it away, and be empty again.
    pub fn take(&mut self) -> Secret {
        self.cursor = 0;
        // Nobody writes a space around a key, and copying one from a page often brings some.
        let secret = Secret::new(if self.is_hidden { self.text.trim() } else { &self.text });
        self.text.zeroize();
        secret
    }

    /// The same for a password, in which a space may be a part of it. Only the line end goes that a paste brings.
    pub fn take_exactly(&mut self) -> Secret {
        self.cursor = 0;
        let secret = Secret::new(self.text.trim_end_matches(['\r', '\n']));
        self.text.zeroize();
        secret
    }

    /// So short that it isn't hidden in what a command prints: there it would be an ordinary word.
    pub fn is_short(&self) -> bool {
        !self.is_empty() && self.text.trim().len() < Secret::SHORTEST_HIDDEN
    }

    /// A space at one end of it. Nobody sees it, and a copy from a page often brings one.
    pub fn loose_ends(&self) -> Option<&'static str> {
        // That of the last line goes by itself, as in [`Self::take_exactly`].
        let text = self.text.trim_end_matches(['\r', '\n']);
        match (text.starts_with(char::is_whitespace), text.ends_with(char::is_whitespace)) {
            (true, true) => Some("There is a space at the start and at the end"),
            (true, false) => Some("There is a space at the start"),
            (false, true) => Some("There is a space at the end"),
            (false, false) => None,
        }
    }

    pub fn has_nul(&self) -> bool {
        self.text.contains('\0')
    }

    /// Lines of a paste stay as they are. False when it is too much to be meant.
    pub fn paste(&mut self, pasted: &str) -> bool {
        let fits = self.text.len() + pasted.len() <= LONGEST;
        if fits {
            let pasted = pasted.trim_end_matches(['\r', '\n']);
            self.text.insert_str(self.cursor, pasted);
            self.cursor += pasted.len();
        }
        fits
    }

    /// False for a key that means something else here.
    pub fn key(&mut self, key: Key) -> bool {
        match (key.code, key.ctrl, key.alt) {
            // Taken, and too much to be meant.
            (Code::Char(_), false, false) if self.text.len() + 4 > LONGEST => {}
            (Code::Char(letter), false, false) if !letter.is_control() => {
                self.text.insert(self.cursor, letter);
                self.cursor += letter.len_utf8();
            }
            (Code::Backspace, false, false) => self.remove(self.before(), self.cursor),
            (Code::Delete, false, false) => self.remove(self.cursor, self.after()),
            (Code::Left, false, false) => self.cursor = self.before(),
            (Code::Right, false, false) => self.cursor = self.after(),
            (Code::Home, ..) | (Code::Char('a'), true, false) => self.cursor = 0,
            (Code::End, ..) | (Code::Char('e'), true, false) => self.cursor = self.text.len(),
            (Code::Char('u'), true, false) => self.remove(0, self.cursor),
            (Code::Char('k'), true, false) => self.remove(self.cursor, self.text.len()),
            // Where a word begins in it says something about a password.
            (Code::Char('w'), true, false) | (Code::Backspace, ..) if self.is_hidden => {
                self.remove(0, self.cursor);
            }
            (Code::Char('w'), true, false) | (Code::Backspace, ..) => {
                let before = self.written().trim_end();
                let from = before.rfind([' ', '/', '\n']).map_or(0, |at| at + 1);
                self.remove(from, self.cursor);
            }
            _ => return false,
        }
        true
    }

    /// What stands before the cursor. A wrong place in a text ends the program with a message that has the text in it,
    /// and that must never happen to a key.
    fn written(&self) -> &str {
        self.text.get(..self.cursor).unwrap_or_default()
    }

    fn before(&self) -> usize {
        self.written().grapheme_indices(true).next_back().map_or(0, |(at, _)| at)
    }

    fn after(&self) -> usize {
        let rest = self.text.get(self.cursor..).unwrap_or_default();
        self.cursor + rest.graphemes(true).next().map_or(0, str::len)
    }

    fn remove(&mut self, from: usize, to: usize) {
        self.text.replace_range(from..to, "");
        self.cursor = from;
    }

    /// The line, and the column of the cursor. `hint` stands there while it is empty.
    pub fn row(&self, width: usize, hint: &str) -> (Line, usize) {
        if self.text.is_empty() {
            return (Line::new(&text::shorten(hint, width), SOFT), 0);
        }
        if self.is_hidden {
            let count = self.text.trim().graphemes(true).count();
            let dots = if self.is_quiet {
                QUIET_DOTS.min(width.saturating_sub(1))
            } else {
                count.min(DOTS).min(width.saturating_sub(27))
            };
            let mut line = Line::new(&signs::HIDDEN.repeat(dots), TEXT);
            let cursor = line.width();
            if !self.is_quiet {
                line.push(
                    &format!("  {}, not shown", format::plural(count, "character", "characters")),
                    SOFT,
                );
            }
            return (line, cursor.min(width.saturating_sub(1)));
        }
        let lines = self.text.lines().count();
        if lines > 1 {
            // Its first line says what it is, and nobody edits a pasted command here.
            let more = format!("  ({lines} lines)");
            let first = text::exact(self.text.lines().next().unwrap_or_default());
            let mut line = Line::new(&text::shorten(&first, width.saturating_sub(more.len())), TEXT);
            line.push(&more, SOFT);
            return (line, 0);
        }
        // The part around the cursor, which is what somebody looks at.
        let shown = text::exact(&self.text).into_owned();
        let at = text::width(&text::exact(self.written()));
        let room = width.saturating_sub(1).max(1);
        let from = text::byte_at(
            &shown,
            at.saturating_sub(room * 3 / 4).min(text::width(&shown).saturating_sub(room)),
        );
        let left = text::width(&shown[..from]);
        let end = text::byte_at(&shown[from..], room);
        (Line::new(&shown[from..from + end], TEXT), at - left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(field: &mut Field, text: &str) {
        text.chars().for_each(|letter| assert!(field.key(Key::new(Code::Char(letter)))));
    }

    fn ctrl(letter: char) -> Key {
        Key { ctrl: true, ..Key::new(Code::Char(letter)) }
    }

    /// Not on the screen, not in a log, and not in the message of an error.
    #[test]
    fn a_hidden_field_shows_only_how_much_it_holds() {
        let mut field = Field::hidden();
        typed(&mut field, "sk-live-4eC39HqLyjWDarjtT1zdp7dc");
        assert!(field.paste(" \n"));
        let (line, _) = field.row(60, "Paste your key");
        assert_eq!(line.text, format!("{}  32 characters, not shown", "•".repeat(24)));
        assert_eq!(field.text(), "");
        assert!(!format!("{field:?}").contains("4eC39"));
        assert_eq!(field.take().expose(), "sk-live-4eC39HqLyjWDarjtT1zdp7dc");
        assert!(field.is_empty() && field.row(60, "Paste your key").0.text == "Paste your key");
    }

    #[test]
    fn a_long_line_scrolls_with_its_cursor() {
        let mut field = Field::default();
        let address = format!("https://example.com/{}/end", "path/".repeat(60));
        assert!(field.paste(&address));
        for width in [80, 20, 5] {
            field.key(Key::new(Code::End));
            let (line, cursor) = field.row(width, "");
            assert!(
                line.width() < width && line.text.ends_with(&address[address.len() - 3..]),
                "{}",
                line.text
            );
            assert_eq!(cursor, line.width());
            field.key(Key::new(Code::Home));
            let (line, cursor) = field.row(width, "");
            assert!(address.starts_with(&line.text) && cursor == 0);
            for _ in 0..address.len() {
                field.key(Key::new(Code::Right));
                let (line, cursor) = field.row(width, "");
                assert!(cursor <= line.width() && line.width() < width);
            }
        }
    }

    #[test]
    fn a_pasted_command_keeps_its_lines() {
        let mut field = Field::default();
        let command =
            "curl https://api.example.com/v1/chat \\\n  -H 'Authorization: Bearer KEY' \\\n  -d '{}'";
        assert!(field.paste(&format!("{command}\n")));
        assert_eq!(field.text(), command);
        assert_eq!(field.row(60, "").0.text, "curl https://api.example.com/v1/chat \\  (3 lines)");
        assert!(!Field::default().paste(&"x".repeat(LONGEST + 1)));
    }

    #[test]
    fn the_usual_keys_edit_it() {
        let mut field = Field::with("one two é👩‍👩‍👧");
        field.key(Key::new(Code::Backspace));
        field.key(Key::new(Code::Backspace));
        assert_eq!(field.text(), "one two ");
        field.key(ctrl('w'));
        assert_eq!(field.text(), "one ");
        typed(&mut field, "three");
        field.key(ctrl('a'));
        field.key(Key::new(Code::Delete));
        assert_eq!(field.text(), "ne three");
        field.key(ctrl('e'));
        field.key(ctrl('u'));
        assert!(field.is_empty() && !field.key(Key::new(Code::Enter)));
    }
}
