//! The prompt editor.
//!
//! A long paste, an image or a file is one character in the text, taken from a range that
//! nobody can type. So it moves, is deleted, undone and cut like a letter, and what it stands
//! for can't be broken by editing beside it.

use std::ops::Range;

use blinkcode_protocol::Part;
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    format,
    input::{Code, Key},
    small::Small,
    style::{ACCENT, TEXT},
    text::{self, Line},
    words::Words,
};

/// Chips are the characters from here on, numbered as they come.
const FIRST_CHIP: u32 = 0xf_0000;
const LAST_CHIP: u32 = 0xf_fffd;
/// Pastes with more lines or bytes than this become a chip.
const PASTE_LINES: usize = 8;
const PASTE_BYTES: usize = 1_200;
const MAX_UNDO: usize = 400;

/// Something in the text that is shown by a short name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chip {
    /// Made once: counting the lines of a long paste for every frame would be felt.
    label: String,
    content: Content,
    /// Number, columns and rows of its picture, in a terminal that draws them.
    #[serde(skip)]
    picture: Option<(u8, usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Content {
    Paste(String),
    Image { path: String, media_type: String, data: String },
}

impl Chip {
    fn paste(text: &str) -> Self {
        let lines = text.lines().count();
        let size = if lines > 1 {
            format::plural(lines, "line", "lines")
        } else {
            format!("{} characters", format::count(text.chars().count() as u64))
        };
        Self { label: format!("[pasted {size}]"), content: Content::Paste(text.to_owned()), picture: None }
    }

    /// `data` is Base64.
    pub fn image(name: &str, path: &str, media_type: &str, data: String) -> Self {
        let name = text::shorten_middle(&text::exact(name), 40).replace('\n', " ");
        let content = Content::Image { path: path.to_owned(), media_type: media_type.to_owned(), data };
        Self { label: format!("[image {name}]"), content, picture: None }
    }

    /// The terminal has got this picture for it.
    pub fn with_picture(self, small: Option<&Small>) -> Self {
        Self { picture: small.map(|small| (small.id, small.cols, small.rows)), ..self }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
struct State {
    words: Words,
    /// In bytes, always between two characters.
    cursor: usize,
    /// It began with `!`: a command the person runs, and not a prompt. Part of the state, so
    /// that nothing that is put aside, undone or brought back ever turns into the other.
    is_own: bool,
}

impl State {
    fn text(&self) -> &str {
        self.words.text()
    }
}

/// What the last change was, so that letters typed in a row are undone together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Last {
    #[default]
    Other,
    Typing,
    Cutting,
}

/// A draft as it stands in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    text: String,
    /// Where it came from elsewhere, in bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pasted: Vec<Range<usize>>,
    cursor: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_own: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    chips: Vec<Chip>,
}

#[derive(Debug, Default)]
pub struct Composer {
    now: State,
    chips: Vec<Chip>,
    undo: Vec<State>,
    redo: Vec<State>,
    last: Last,
    /// The last thing that was cut, for Ctrl+Y.
    cut: Words,
    /// The column that Up and Down try to keep.
    column: Option<usize>,
    width: usize,
}

enum Piece<'a> {
    Words(Words),
    Image { media_type: &'a str, data: &'a str },
}

/// One row of the editor on screen.
pub struct Row {
    pub line: Line,
    /// Where the row's text begins and ends, in bytes.
    from: usize,
    to: usize,
}

impl Composer {
    pub fn kept(&self) -> Kept {
        let is_used =
            |number: usize| self.text().chars().any(|letter| letter as usize == FIRST_CHIP as usize + number);
        // What was taken out of the text again isn't written down.
        let chip =
            |(number, chip): (usize, &Chip)| if is_used(number) { chip.clone() } else { Chip::paste("") };
        Kept {
            text: self.text().to_owned(),
            pasted: self.now.words.ranges().to_vec(),
            cursor: self.now.cursor,
            is_own: self.now.is_own,
            chips: self.chips.iter().enumerate().map(chip).collect(),
        }
    }

    pub fn from_kept(kept: Kept) -> Self {
        let Kept { text, pasted, cursor, is_own, chips } = kept;
        let cursor = (0..=cursor.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
        Self { now: State { words: Words::with(text, pasted), cursor, is_own }, chips, ..Self::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.now.text().is_empty()
    }

    /// A command the person runs themselves.
    pub fn is_own(&self) -> bool {
        self.now.is_own
    }

    pub fn set_own(&mut self, is_own: bool) {
        if self.now.is_own != is_own {
            self.change(Last::Other);
            self.now.is_own = is_own;
        }
    }

    pub fn is_blank(&self) -> bool {
        self.now.text().trim().is_empty()
    }

    /// The text as it is in the editor, chips as single characters.
    pub fn text(&self) -> &str {
        self.now.text()
    }

    pub fn cursor(&self) -> usize {
        self.now.cursor
    }

    /// The text with what the chips stand for.
    pub fn full_text(&self) -> String {
        self.words().into_text()
    }

    /// The same, with what came from elsewhere.
    pub fn words(&self) -> Words {
        let mut out = Words::default();
        self.pieces().iter().for_each(|piece| {
            if let Piece::Words(words) = piece {
                out.push(words);
            }
        });
        out
    }

    /// The words between the pictures, and the pictures.
    fn pieces(&self) -> Vec<Piece<'_>> {
        self.pieces_of(&self.now.words)
    }

    fn pieces_of(&self, all: &Words) -> Vec<Piece<'_>> {
        let mut pieces = Vec::new();
        let mut words = Words::default();
        let mut from = 0;
        for (at, letter) in all.text().char_indices() {
            let Some(chip) = self.chip(letter) else { continue };
            words.push(&all.slice(from..at));
            from = at + letter.len_utf8();
            match &chip.content {
                Content::Paste(pasted) => words.push(&Words::brought(pasted)),
                Content::Image { media_type, data, .. } => {
                    pieces.push(Piece::Words(std::mem::take(&mut words)));
                    pieces.push(Piece::Image { media_type, data });
                }
            }
        }
        words.push(&all.slice(from..all.text().len()));
        pieces.push(Piece::Words(words));
        pieces
    }

    /// The text for an editor outside: chips stand in it by their names.
    pub fn for_editor(&self) -> String {
        let name = |letter: char| match self.chip(letter) {
            Some(chip) => chip.label.clone(),
            None => letter.to_string(),
        };
        self.now.text().chars().map(name).collect()
    }

    /// Take the text back. Names of chips that are still there stand for them again, and what came from
    /// elsewhere is marked where it stands now. When it was changed there, nobody can say which words are
    /// the person's own.
    pub fn take_from_editor(&mut self, text: &str) {
        let mut out = typed(text);
        for letter in self.now.text().chars() {
            if let Some(chip) = self.chip(letter) {
                out = out.replacen(&chip.label, &letter.to_string(), 1);
            }
        }
        let (mut brought, mut from) = (Vec::new(), 0);
        for (piece, _) in self.now.words.pieces().into_iter().filter(|(_, is_brought)| *is_brought) {
            let piece = piece.trim_end();
            match out[from..].find(piece) {
                Some(at) => brought.push(from + at..from + at + piece.len()),
                None => brought.push(0..out.len()),
            }
            from = brought.last().map_or(0, |range| range.end);
        }
        self.change(Last::Other);
        self.now = State { cursor: out.len(), words: Words::with(out, brought), is_own: self.now.is_own };
    }

    /// Number, columns and rows of each picture that stands in the text, in this order.
    pub fn pictures(&self) -> Vec<(u8, usize, usize)> {
        self.now.text().chars().filter_map(|letter| self.chip(letter)?.picture).collect()
    }

    pub fn has_pictures(&self) -> bool {
        let is_picture = |chip: &Chip| matches!(chip.content, Content::Image { .. });
        self.now.text().chars().any(|letter| self.chip(letter).is_some_and(is_picture))
    }

    /// What is sent: text and images in the order they stand in.
    pub fn parts(&self) -> Vec<Part> {
        let mut parts = Vec::new();
        for piece in self.pieces() {
            match piece {
                Piece::Words(words) => parts.extend(words.parts()),
                Piece::Image { media_type, data } => {
                    parts.push(Part::Image { media_type: media_type.to_owned(), data: data.to_owned() });
                }
            }
        }
        parts
    }

    fn chip(&self, letter: char) -> Option<&Chip> {
        let number = (letter as u32).checked_sub(FIRST_CHIP).filter(|_| letter as u32 <= LAST_CHIP)?;
        self.chips.get(number as usize)
    }

    /// Replace everything, as one step that can be undone.
    pub fn set(&mut self, words: &Words) {
        self.set_as(words, self.now.is_own);
    }

    /// The same, as a command or as a prompt. In one step, so that Undo never leaves the words of the one as the
    /// other.
    pub fn set_as(&mut self, words: &Words, is_own: bool) {
        self.change(Last::Other);
        let mut clean = Words::default();
        for (text, is_brought) in words.pieces() {
            let text = typed(text);
            clean.push(&if is_brought { Words::brought(&text) } else { text.into() });
        }
        self.now = State { cursor: clean.text().len(), words: clean, is_own };
    }

    /// Empty the editor. Undo and Ctrl+Y bring the text back.
    pub fn clear(&mut self) {
        if !self.is_empty() {
            self.change(Last::Other);
            self.cut = std::mem::take(&mut self.now.words);
            self.now.cursor = 0;
        }
    }

    /// The cursor stays behind this place, or at the end when the text ends before it.
    pub fn hold_behind(&mut self, from: usize) {
        self.now.cursor = self.now.cursor.max(from).min(self.now.text().len());
    }

    /// Take the text for sending. The next prompt starts with a clean slate.
    pub fn take(&mut self) -> Vec<Part> {
        let parts = self.parts();
        *self = Self { width: self.width, ..Self::default() };
        parts
    }

    /// Remember the state before a change.
    fn change(&mut self, kind: Last) {
        self.column = None;
        if kind == Last::Typing && self.last == Last::Typing {
            return;
        }
        self.last = kind;
        self.redo.clear();
        if self.undo.last() != Some(&self.now) {
            self.undo.push(self.now.clone());
        }
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    pub fn undo(&mut self) {
        if let Some(state) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.now, state));
            (self.last, self.column) = (Last::Other, None);
        }
    }

    pub fn redo(&mut self) {
        if let Some(state) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.now, state));
            (self.last, self.column) = (Last::Other, None);
        }
    }

    pub fn type_text(&mut self, text: &str) {
        self.change(Last::Typing);
        self.insert(&typed(text).into());
    }

    /// Put text in the place of the bytes `from..cursor`, as completion does. Nothing changes when there are none.
    pub fn complete(&mut self, from: usize, text: &str) {
        if self.now.text().get(from..self.now.cursor).is_none() {
            return;
        }
        self.change(Last::Other);
        let cursor = self.now.cursor;
        self.now.words.replace(from..cursor, &Words::default());
        self.now.cursor = from;
        self.insert(&typed(text).into());
    }

    /// What was written from this byte on, out of the line. None when it has a picture, and then it stays.
    pub fn take_behind(&mut self, from: usize) -> Option<Words> {
        self.now.text().get(from..self.now.cursor)?;
        let words = self.now.words.slice(from..self.now.cursor);
        let mut pieces = self.pieces_of(&words);
        let Some(Piece::Words(words)) = pieces.pop().filter(|_| pieces.is_empty()) else { return None };
        self.complete(from, "");
        Some(words)
    }

    /// Without what stands before these bytes, such as the command that the rest is for.
    pub fn drop_start(&mut self, until: usize) {
        self.change(Last::Other);
        self.now.words.replace(0..until, &Words::default());
        self.now.cursor = self.now.cursor.saturating_sub(until);
    }

    pub fn paste(&mut self, text: &str) {
        self.put(&Words::pasted(text));
    }

    /// Put it where the cursor is. What is long and from elsewhere becomes one character.
    pub fn put(&mut self, words: &Words) {
        self.change(Last::Other);
        self.insert_folded(words);
    }

    /// An earlier prompt in the place of this one, with its long pastes as short names again.
    pub fn recall(&mut self, words: &Words) {
        self.change(Last::Other);
        self.now = State::default();
        self.insert_folded(words);
    }

    fn insert_folded(&mut self, words: &Words) {
        for (text, is_brought) in words.pieces() {
            if is_brought && (text.lines().count() > PASTE_LINES || text.len() > PASTE_BYTES) {
                self.insert_chip(Chip::paste(text));
            } else {
                let text = typed(text);
                self.insert(&if is_brought { Words::brought(&text) } else { text.into() });
            }
        }
        self.last = Last::Other;
    }

    pub fn attach(&mut self, chip: Chip) {
        self.change(Last::Other);
        self.insert_chip(chip);
    }

    /// Put another one below this one, with its pastes and pictures.
    pub fn append(&mut self, other: &Self) {
        self.change(Last::Other);
        self.now.cursor = self.now.text().len();
        if !self.is_empty() {
            self.insert(&"\n".into());
        }
        let mut from = 0;
        for (at, letter) in other.text().char_indices() {
            let Some(chip) = other.chip(letter) else { continue };
            self.insert(&other.now.words.slice(from..at));
            self.insert_chip(chip.clone());
            from = at + letter.len_utf8();
        }
        self.insert(&other.now.words.slice(from..other.text().len()));
    }

    fn insert_chip(&mut self, chip: Chip) {
        let number = FIRST_CHIP + self.chips.len() as u32;
        if let Some(letter) = char::from_u32(number).filter(|_| number <= LAST_CHIP) {
            self.chips.push(chip);
            self.insert(&letter.to_string().into());
        }
    }

    /// The characters before and behind the cursor, and where they stand.
    fn beside_cursor(&self) -> impl Iterator<Item = (usize, char)> + use<> {
        let (text, at) = (self.now.text(), self.now.cursor);
        let before = text[..at].char_indices().next_back();
        let after = text[at..].chars().next().map(|letter| (at, letter));
        [before, after].into_iter().flatten()
    }

    /// [`Self::open_chip`] would show a paste now.
    pub fn is_beside_paste(&self) -> bool {
        let mut chips = self.beside_cursor().filter_map(|(_, letter)| self.chip(letter));
        chips.next().is_some_and(|chip| matches!(chip.content, Content::Paste(_)))
    }

    /// Turn the chip beside the cursor into text: a paste into all of it, an image into its path.
    pub fn open_chip(&mut self) -> bool {
        for (at, letter) in self.beside_cursor() {
            let text = match self.chip(letter).map(|chip| &chip.content) {
                Some(Content::Paste(pasted)) => Words::brought(&typed(pasted)),
                Some(Content::Image { path, .. }) => typed(path).into(),
                None => continue,
            };
            self.change(Last::Other);
            self.now.words.replace(at..at + letter.len_utf8(), &text);
            self.now.cursor = at + text.text().len();
            return true;
        }
        false
    }

    fn insert(&mut self, words: &Words) {
        self.now.words.replace(self.now.cursor..self.now.cursor, words);
        self.now.cursor += words.text().len();
        // A joiner or an accent may have become part of the character before it.
        self.now.cursor = self.boundary_at_or_after(self.now.cursor);
    }

    /// A change can join what stands before the cursor with what comes after it.
    fn boundary_at_or_after(&self, at: usize) -> usize {
        // Nothing plain ever becomes part of the character before it.
        if self.now.text()[at..].chars().next().is_none_or(|next| next.is_ascii()) {
            return at;
        }
        let line = self.line_start(at);
        let boundaries = self.now.text()[line..].grapheme_indices(true).map(|(offset, _)| line + offset);
        boundaries.chain([self.now.text().len()]).find(|boundary| *boundary >= at).unwrap_or(at)
    }

    /// Returns false when the key means nothing to an editor.
    pub fn key(&mut self, key: Key) -> bool {
        self.key_behind(key, 0)
    }

    /// The same, and a key that cuts back by words or by the line leaves what stands before `from`, as long as
    /// there is something behind it.
    pub fn key_behind(&mut self, key: Key, from: usize) -> bool {
        let from = if from < self.now.cursor { from } else { 0 };
        let Key { code, ctrl, alt, shift, .. } = key;
        match (code, ctrl, alt) {
            (Code::Char(letter), false, false) => self.type_text(letter.encode_utf8(&mut [0; 4])),
            // A keyboard that makes letters with Option or AltGr.
            (Code::Char(letter), _, true)
                if !letter.is_ascii() || (ctrl && !letter.is_ascii_alphabetic()) =>
            {
                self.type_text(letter.encode_utf8(&mut [0; 4]));
            }
            (Code::Enter, _, _) if shift || alt || ctrl => self.type_text("\n"),
            (Code::Char('j'), true, false) => self.type_text("\n"),
            (Code::Backspace, false, false) | (Code::Char('h'), true, false) => self.delete(self.left()),
            (Code::Delete, false, false) | (Code::Char('d'), true, false) => self.delete(self.right()),
            (Code::Backspace, _, _) => self.kill(self.word_left().max(from)),
            (Code::Char('w'), true, false) => self.kill(self.blank_left().max(from)),
            (Code::Delete, _, _) | (Code::Char('d'), false, true) => self.kill(self.word_right()),
            (Code::Char('u'), true, false) => self.kill(self.line_start(self.now.cursor).max(from)),
            (Code::Char('k'), true, false) => {
                let end = self.line_end(self.now.cursor);
                // At the end of a line it joins the next one.
                self.kill(if end == self.now.cursor { self.right() } else { end });
            }
            (Code::Char('y'), true, false) => {
                self.change(Last::Other);
                self.insert(&self.cut.clone());
            }
            // A modern terminal names the key that is held, and on most keyboards `_` is `-` with Shift.
            (Code::Char('_' | '-'), true, _) => self.undo(),
            (Code::Char('z'), true, true) => self.redo(),
            (Code::Left, false, false) | (Code::Char('b'), true, false) => self.go(self.left()),
            (Code::Right, false, false) | (Code::Char('f'), true, false) => self.go(self.right()),
            (Code::Left, _, _) | (Code::Char('b'), false, true) => self.go(self.word_left()),
            (Code::Right, _, _) | (Code::Char('f'), false, true) => self.go(self.word_right()),
            (Code::Home, false, _) | (Code::Char('a'), true, false) => {
                self.go(self.line_start(self.now.cursor))
            }
            (Code::End, false, _) | (Code::Char('e'), true, false) => self.go(self.line_end(self.now.cursor)),
            (Code::Home, true, _) => self.go(0),
            (Code::End, true, _) => self.go(self.now.text().len()),
            _ => return false,
        }
        true
    }

    fn go(&mut self, to: usize) {
        (self.now.cursor, self.column, self.last) = (to, None, Last::Other);
    }

    fn delete(&mut self, to: usize) {
        let (from, to) = (self.now.cursor.min(to), self.now.cursor.max(to));
        if from != to {
            self.change(Last::Other);
            self.now.words.replace(from..to, &Words::default());
            self.now.cursor = self.boundary_at_or_after(from);
        }
    }

    /// Delete, and keep it for Ctrl+Y. Cuts in a row are one, in the order in which they stood there.
    fn kill(&mut self, to: usize) {
        let (from, to) = (self.now.cursor.min(to), self.now.cursor.max(to));
        if from != to {
            let cut = self.now.words.slice(from..to);
            let before =
                if self.last == Last::Cutting { std::mem::take(&mut self.cut) } else { Words::default() };
            let (mut first, second) = if self.now.cursor == from { (before, cut) } else { (cut, before) };
            first.push(&second);
            self.cut = first;
            self.delete(if self.now.cursor == from { to } else { from });
            self.last = Last::Cutting;
        }
    }

    fn left(&self) -> usize {
        let line = self.line_start(self.now.cursor);
        if line == self.now.cursor {
            return line.saturating_sub(1);
        }
        let last = self.now.text()[line..self.now.cursor].graphemes(true).next_back();
        self.now.cursor - last.map_or(0, str::len)
    }

    fn right(&self) -> usize {
        let next = self.now.text()[self.now.cursor..].graphemes(true).next();
        self.now.cursor + next.map_or(0, str::len)
    }

    fn line_start(&self, at: usize) -> usize {
        self.now.text()[..at].rfind('\n').map_or(0, |found| found + 1)
    }

    fn line_end(&self, at: usize) -> usize {
        self.now.text()[at..].find('\n').map_or(self.now.text().len(), |found| at + found)
    }

    fn word_left(&self) -> usize {
        let before = &self.now.text()[..self.now.cursor];
        let is_word =
            |word: &&(usize, &str)| word.1.chars().any(|c| c.is_alphanumeric() || self.chip(c).is_some());
        before
            .split_word_bound_indices()
            .collect::<Vec<_>>()
            .iter()
            .rev()
            .find(is_word)
            .map_or(0, |(at, _)| *at)
    }

    fn word_right(&self) -> usize {
        let after = &self.now.text()[self.now.cursor..];
        let is_word =
            |word: &(usize, &str)| word.1.chars().any(|c| c.is_alphanumeric() || self.chip(c).is_some());
        after
            .split_word_bound_indices()
            .find(is_word)
            .map_or(self.now.text().len(), |(at, word)| self.now.cursor + at + word.len())
    }

    /// Back to the space before the word, whatever the word is made of.
    fn blank_left(&self) -> usize {
        let before = self.now.text()[..self.now.cursor].trim_end();
        before
            .rfind(char::is_whitespace)
            .map_or(0, |at| at + before[at..].chars().next().map_or(1, char::len_utf8))
    }

    /// Ctrl+P stays in a multiline draft, even at the top. Before the first frame only hard breaks count.
    pub fn up_in_multiline(&mut self) -> bool {
        let rows = self.rows(if self.width == 0 { usize::MAX } else { self.width });
        if rows.len() == 1 {
            return false;
        }
        self.move_in(&rows, false);
        true
    }

    /// Up and Down by rows of the screen. False at the first or last row: then the key means
    /// the history.
    pub fn go_row(&mut self, down: bool) -> bool {
        let rows = self.rows(self.width.max(1));
        self.move_in(&rows, down)
    }

    fn move_in(&mut self, rows: &[Row], down: bool) -> bool {
        let (col, row) = self.place(rows);
        let Some(target) =
            (if down { row.checked_add(1) } else { row.checked_sub(1) }).and_then(|at| rows.get(at))
        else {
            return false;
        };
        let column = self.column.unwrap_or(col);
        let cursor = self.at_column(target, column);
        (self.now.cursor, self.column, self.last) = (cursor, Some(column), Last::Other);
        true
    }

    fn at_column(&self, row: &Row, column: usize) -> usize {
        let (mut at, mut col) = (row.from, 0);
        for cluster in self.now.text()[row.from..row.to].graphemes(true) {
            let width = self.width_of(cluster, col);
            if col + width > column {
                break;
            }
            col += width;
            at += cluster.len();
        }
        at
    }

    /// Put the cursor where somebody clicked.
    pub fn click(&mut self, col: usize, row: usize) {
        let rows = self.rows(self.width.max(1));
        if let Some(row) = rows.get(row.min(rows.len() - 1)) {
            let at = self.at_column(row, col);
            self.go(at);
        }
    }

    fn width_of(&self, cluster: &str, col: usize) -> usize {
        match cluster.chars().next().and_then(|letter| self.chip(letter)) {
            Some(chip) => text::width(&chip.label),
            None => {
                text::cells(cluster).next().map_or(0, |(cluster, width)| text::advance(cluster, width, col))
            }
        }
    }

    /// The column and row of the cursor.
    pub fn place(&self, rows: &[Row]) -> (usize, usize) {
        let at = rows.iter().rposition(|row| row.from <= self.now.cursor).unwrap_or(0);
        let from = rows[at].from;
        let col = self.now.text()[from..self.now.cursor.max(from)]
            .graphemes(true)
            .fold(0, |col, cluster| col + self.width_of(cluster, col));
        (col, at)
    }

    /// At most so many rows, those around the cursor, and its column and row in them.
    pub fn rows_at_cursor(&mut self, width: usize, most: usize) -> ((usize, usize), Vec<Line>) {
        let drawn = self.rows(width);
        let (col, row) = self.place(&drawn);
        let most = most.max(1);
        let from = (row + 1).saturating_sub(most);
        ((col, row - from), drawn.into_iter().skip(from).take(most).map(|row| row.line).collect())
    }

    /// Lay the text out. Always at least one row, and a last one for a cursor after the edge.
    pub fn rows(&mut self, width: usize) -> Vec<Row> {
        self.width = width;
        let mut rows = Vec::new();
        let mut start = 0;
        for line in self.now.text().split('\n') {
            self.wrap_line(line, start, width, &mut rows);
            start += line.len() + 1;
        }
        rows
    }

    fn wrap_line(&self, line: &str, start: usize, width: usize, rows: &mut Vec<Row>) {
        let mut row = Row { line: Line::default(), from: start, to: start };
        let mut col = 0;
        // The last place in this row where a word ended, and the pieces after it.
        let mut at = start;
        let mut word_start: Option<usize> = None;
        for cluster in line.graphemes(true) {
            let step = self.width_of(cluster, col);
            if col + step > width && col > 0 {
                let is_space = cluster == " ";
                let back = word_start.filter(|word| *word > row.from && !is_space).unwrap_or(at);
                let rest = self.now.text()[back..at].to_owned();
                self.draw(&self.now.text()[row.from..back], &mut row);
                row.to = back;
                rows.push(std::mem::replace(&mut row, Row { line: Line::default(), from: back, to: back }));
                col = rest.graphemes(true).fold(0, |col, cluster| col + self.width_of(cluster, col));
                word_start = None;
            }
            at += cluster.len();
            col += self.width_of(cluster, col);
            if cluster == " " {
                word_start = Some(at);
            }
        }
        self.draw(&self.now.text()[row.from..at], &mut row);
        row.to = at;
        let is_full = col >= width;
        rows.push(row);
        if is_full {
            // The cursor needs a cell after the last character.
            rows.push(Row { line: Line::default(), from: at, to: at });
        }
    }

    fn draw(&self, text: &str, row: &mut Row) {
        let mut plain = 0;
        for (at, letter) in text.char_indices() {
            if let Some(chip) = self.chip(letter) {
                row.line.push(&text::prose(&text[plain..at]), TEXT);
                row.line.push(&chip.label, ACCENT);
                plain = at + letter.len_utf8();
            }
        }
        row.line.push(&text::prose(&text[plain..]), TEXT);
    }
}

/// Text as it may stand in the editor: without the characters that mean chips, which nobody
/// types, and without control characters.
fn typed(text: &str) -> String {
    text.chars()
        .filter(|letter| !(FIRST_CHIP..=0x10_ffff).contains(&(*letter as u32)))
        .filter(|letter| !letter.is_control() || matches!(letter, '\n' | '\t'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(composer: &mut Composer, code: Code) {
        composer.key(Key::new(code));
    }

    fn ctrl(composer: &mut Composer, letter: char) {
        composer.key(Key { ctrl: true, ..Key::new(Code::Char(letter)) });
    }

    fn with(text: &str) -> Composer {
        let mut composer = Composer::default();
        composer.type_text(text);
        composer
    }

    /// A list that begins behind the cursor, or in the middle of a letter, has nothing to put there.
    #[test]
    fn nothing_is_completed_where_there_is_no_word() {
        let mut composer = Composer::default();
        composer.type_text("für @mai");
        composer.complete(2, "main.rs");
        assert_eq!(composer.text(), "für @mai");
        composer.key(Key { ctrl: true, ..Key::new(Code::Char('a')) });
        composer.complete(6, "main.rs");
        composer.complete(99, "main.rs");
        assert_eq!((composer.text(), composer.cursor()), ("für @mai", 0));
        composer.complete(0, "all ");
        assert_eq!(composer.text(), "all für @mai");
    }

    /// TUI-004, TUI-233, TUI-256
    #[test]
    fn a_character_is_one_step_however_it_is_made() {
        let mut composer = with("👍🏽x");
        press(&mut composer, Code::Left);
        press(&mut composer, Code::Left);
        composer.type_text("a");
        assert_eq!(composer.text(), "a👍🏽x");
        for letter in ["👨‍👩‍👧", "🇺🇸", "e\u{301}", "\u{1100}\u{1161}\u{11a8}", "\u{200d}"] {
            let mut composer = with(letter);
            press(&mut composer, Code::Backspace);
            assert_eq!(composer.text(), "", "{letter:?}");
        }
        // Typed in pieces, as an input method sends them.
        let mut composer = with("e");
        composer.type_text("\u{301}");
        composer.type_text("x");
        press(&mut composer, Code::Left);
        press(&mut composer, Code::Backspace);
        assert_eq!(composer.text(), "x");
    }

    /// TUI-186, TUI-187, TUI-188, TUI-193, TUI-029
    #[test]
    fn a_long_paste_is_one_unit_that_keeps_its_content() {
        let pasted: String = (0..500).map(|n| format!("\tline {n}\n")).collect();
        let mut composer = with("[pasted 500 lines] is typed. ");
        composer.paste(&pasted);
        assert!(composer.rows(80)[0].line.text.ends_with("[pasted 500 lines]"));
        assert_eq!(composer.full_text(), format!("[pasted 500 lines] is typed. {pasted}"));

        press(&mut composer, Code::Backspace);
        assert_eq!(composer.full_text(), "[pasted 500 lines] is typed. ");
        composer.undo();
        ctrl(&mut composer, 'w');
        ctrl(&mut composer, 'y');
        assert!(composer.full_text().ends_with(&pasted));
        assert!(composer.open_chip());
        assert_eq!(composer.rows(80).len(), 501);
        assert!(composer.full_text().ends_with("\tline 499\n"));
        assert_eq!(with("\u{f0000}x").text(), "x", "nobody can type a chip");
    }

    /// TUI-252
    #[test]
    fn chips_survive_an_editor_outside() {
        let mut composer = with("before ");
        composer.paste(&"line\n".repeat(30));
        composer.type_text(" after");
        let outside = composer.for_editor();
        assert_eq!(outside, "before [pasted 30 lines] after");
        composer.take_from_editor(&outside.replace("before", "changed"));
        assert_eq!(composer.full_text(), format!("changed {} after", "line\n".repeat(30)));
        composer.undo();
        assert!(composer.full_text().starts_with("before"));
    }

    /// TUI-205
    #[test]
    fn exactly_the_images_in_the_text_are_sent() {
        let image = |name: &str| Chip::image(name, &format!("/pictures/{name}"), "image/png", name.into());
        let mut composer = with("look ");
        composer.attach(image("one.png"));
        composer.attach(image("two.png"));
        press(&mut composer, Code::Left);
        press(&mut composer, Code::Backspace);
        press(&mut composer, Code::End);
        composer.type_text(" here");
        let parts = composer.take();
        assert!(
            matches!(&parts[..], [Part::Text { .. }, Part::Image { data, .. }, Part::Text { .. }] if data == "two.png")
        );
        assert!(composer.is_empty() && composer.parts().is_empty());
        composer.attach(image("one.png"));
        assert!(composer.open_chip());
        assert_eq!(composer.full_text(), "/pictures/one.png", "TUI-201: one key makes it text again");
    }

    /// TUI-268
    #[test]
    fn two_become_one_with_their_pastes_and_pictures() {
        let image = |name: &str| Chip::image(name, &format!("/pictures/{name}"), "image/png", name.into());
        let mut first = with("look ");
        first.attach(image("one.png"));
        let mut second = with("read ");
        second.paste(&"line\n".repeat(30));
        second.attach(image("two.png"));
        second.type_text(" now");
        first.append(&second);
        first.type_text("!");
        assert_eq!(first.for_editor(), "look [image one.png]\nread [pasted 30 lines][image two.png] now!");
        let pictures = first.parts().into_iter().filter_map(|part| match part {
            Part::Image { data, .. } => Some(data),
            _ => None,
        });
        assert_eq!(pictures.collect::<Vec<_>>(), ["one.png", "two.png"]);
        assert_eq!(first.words().pieces().iter().filter(|(_, is_brought)| *is_brought).count(), 1);
    }

    /// TUI-235, TUI-236
    #[test]
    fn undo_takes_back_one_action_at_a_time() {
        let mut composer = Composer::default();
        let mut states = vec![composer.text().to_owned()];
        for letter in "one two ".chars() {
            press(&mut composer, Code::Char(letter));
        }
        states.push(composer.text().to_owned());
        composer.paste(&"line\n".repeat(100));
        states.push(composer.text().to_owned());
        for letter in " thr".chars() {
            press(&mut composer, Code::Char(letter));
        }
        states.push(composer.text().to_owned());
        composer.complete(composer.cursor() - 3, "three");
        states.push(composer.text().to_owned());
        ctrl(&mut composer, 'u');
        assert_eq!(composer.text(), "");
        for state in states.iter().rev() {
            composer.undo();
            assert_eq!(composer.text(), state);
        }
        for state in &states[1..] {
            composer.redo();
            assert_eq!(composer.text(), state);
        }
        composer.redo();
        assert_eq!(composer.text(), "");
    }

    /// As in a shell: cuts in a row come back together, and anything else in between begins a new one.
    #[test]
    fn cuts_in_a_row_are_one() {
        let mut composer = with("one two three");
        ctrl(&mut composer, 'w');
        ctrl(&mut composer, 'w');
        assert_eq!(composer.text(), "one ");
        ctrl(&mut composer, 'y');
        assert_eq!(composer.text(), "one two three");
        // Before the cursor and behind it, each at its own side.
        composer.go(4);
        ctrl(&mut composer, 'w');
        ctrl(&mut composer, 'k');
        assert_eq!(composer.text(), "");
        ctrl(&mut composer, 'y');
        assert_eq!(composer.text(), "one two three");
        ctrl(&mut composer, 'w');
        press(&mut composer, Code::Left);
        ctrl(&mut composer, 'w');
        ctrl(&mut composer, 'y');
        assert_eq!(composer.text(), "one two ", "only the last one");
        // Each of them is still a step to take back.
        ctrl(&mut composer, 'w');
        assert_eq!(composer.text(), "one  ");
        ctrl(&mut composer, 'w');
        composer.undo();
        assert_eq!(composer.text(), "one  ");
    }

    /// TUI-231
    #[test]
    fn line_keys_act_on_the_line_of_the_cursor() {
        let mut composer = with("first\nsecond line\nthird");
        composer.go(12);
        ctrl(&mut composer, 'a');
        assert_eq!(composer.cursor(), 6);
        ctrl(&mut composer, 'e');
        assert_eq!(composer.cursor(), 17);
        ctrl(&mut composer, 'u');
        assert_eq!(composer.text(), "first\n\nthird");
        ctrl(&mut composer, 'k');
        assert_eq!(composer.text(), "first\nthird");
        ctrl(&mut composer, 'k');
        assert_eq!(composer.text(), "first\n");
    }

    /// TUI-232
    #[test]
    fn up_and_down_keep_the_column() {
        let mut composer = with("abcdefghij\n漢字\n\nabcdefghij");
        composer.rows(40);
        composer.go(9);
        let mut places = Vec::new();
        for _ in 0..3 {
            assert!(composer.go_row(true));
            let rows = composer.rows(40);
            places.push(composer.place(&rows));
        }
        assert_eq!(places, [(4, 1), (0, 2), (9, 3)]);
        assert!(!composer.go_row(true), "below the last row is the history");
    }

    /// TUI-234
    #[test]
    fn words_end_where_they_end_in_any_script() {
        let mut composer = with("今日はgit commitをします");
        let mut stops = Vec::new();
        while composer.cursor() > 0 {
            composer.key(Key { alt: true, ..Key::new(Code::Left) });
            stops.push(composer.text()[composer.cursor()..].to_owned());
        }
        assert!(
            stops.contains(&"commitをします".to_owned()) && stops.contains(&"git commitをします".to_owned())
        );
        let mut composer = with("path/to-file.rs");
        ctrl(&mut composer, 'w');
        assert_eq!(composer.text(), "");
    }

    /// TUI-237: at every place, the cursor is on the character that Delete removes.
    #[test]
    fn the_cursor_is_where_the_character_is() {
        let mut composer = with("a\tb　　漢✌️ long words that wrap ");
        composer.paste(&"x\n".repeat(20));
        composer.type_text("e\u{301}nd");
        composer.go(0);
        loop {
            let rows = composer.rows(12);
            let (col, row) = composer.place(&rows);
            assert!(rows.iter().all(|row| row.line.width() <= 12 || row.line.text.contains("pasted")));
            let next = composer.right();
            if next == composer.cursor() {
                break;
            }
            let wanted = &composer.text()[composer.cursor()..next];
            if !wanted.starts_with(['\t', '\u{f0000}']) {
                let mut at = 0;
                let shown = text::cells(&rows[row].line.text).find(|(cluster, width)| {
                    let here = at == col;
                    at += text::advance(cluster, *width, at);
                    here
                });
                assert_eq!(shown.map(|(cluster, _)| cluster), Some(wanted), "column {col} of row {row}");
            }
            composer.go(next);
        }
    }

    /// TUI-078, TUI-224
    #[test]
    fn five_megabytes_are_pasted_and_edited_at_once() {
        let mut composer = Composer::default();
        composer.paste(&"0123456789012345678901234567890123456789012345678\n".repeat(100_000));
        // The paste stands beside the text that keys work on, so its length costs a key nothing.
        assert!(composer.text().len() < 10, "{} bytes", composer.text().len());
        press(&mut composer, Code::End);
        for letter in ('a'..='z').cycle().take(2_000) {
            press(&mut composer, Code::Char(letter));
        }
        for _ in 0..50 {
            composer.go_row(false);
        }
        composer.rows(80);
        assert!(composer.text().len() < 2_010, "{} bytes", composer.text().len());
        assert_eq!(composer.full_text().len(), 5_000_000 + 2_000);
    }

    /// TUI-220
    #[test]
    fn letters_made_with_option_or_altgr_are_typed() {
        let mut composer = Composer::default();
        for letter in "øą€".chars() {
            composer.key(Key { alt: true, ..Key::new(Code::Char(letter)) });
        }
        for letter in "@{}[]|~\\".chars() {
            composer.key(Key { alt: true, ctrl: true, ..Key::new(Code::Char(letter)) });
        }
        assert_eq!(composer.text(), "øą€@{}[]|~\\");
    }

    /// TUI-023, TUI-349: random keys never leave the cursor inside a character.
    #[test]
    fn random_keys_never_break_it() {
        let letters = ['a', ' ', '\n', '漢', '👨', '\u{200d}', '👩', '\u{301}', '🇺', '🇸', '\t', '.'];
        let codes = [
            Code::Backspace,
            Code::Delete,
            Code::Left,
            Code::Right,
            Code::Home,
            Code::End,
            Code::Char('k'),
            Code::Char('w'),
            Code::Char('y'),
            Code::Char('_'),
        ];
        let mut seed = 88_172_645_463_325_252u64;
        let mut composer = Composer::default();
        for step in 0..30_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let pick = (seed >> 20) as usize;
            match seed % 5 {
                0 | 1 => composer.type_text(&letters[pick % letters.len()].to_string()),
                2 => {
                    composer.key(Key {
                        ctrl: seed & 64 != 0,
                        alt: seed & 128 != 0,
                        ..Key::new(codes[pick % codes.len()])
                    });
                }
                3 => {
                    composer.go_row(seed & 64 != 0);
                }
                _ if step % 50 == 0 => composer.paste(&"p\n".repeat(pick % 20)),
                _ => composer.undo(),
            }
            let boundaries: Vec<usize> = composer
                .text()
                .grapheme_indices(true)
                .map(|(at, _)| at)
                .chain([composer.text().len()])
                .collect();
            assert!(boundaries.contains(&composer.cursor()), "step {step}: {:?}", composer.text());
            if step % 100 == 0 {
                let rows = composer.rows(1 + pick % 30);
                composer.place(&rows);
                if composer.text().len() > 400 {
                    composer.clear();
                }
            }
        }
    }
}
