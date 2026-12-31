//! Every sign, margin and column of the screen, each of them once.

use crate::style::{ACCENT, BAD, GOOD, Ink, Paper, SOFT, Style, WARN};

pub type Cell = (&'static str, Style);

/// What stands at the left edge of a row: one sign in the middle of five cells, on their color. The face at
/// the top of the window is as wide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sign(pub [Cell; 5]);

/// A letter or a number on a field of its color.
pub const fn badge(sign: &'static str, style: Style) -> Sign {
    let side = (" ", style);
    Sign([side, side, (sign, style), side, side])
}

const fn tag(paper: Paper) -> Style {
    Style::ink(Ink::Tag).on(paper).bold()
}

/// Whose window this is: the icon of Blink in one row.
pub const OURS: Sign = badge("B", tag(Paper::Icon));

// At the left edge, beside the text that it is about: who speaks, or what happens there.

/// Where the person writes.
pub const PROMPT: Sign = badge("›", tag(Paper::Brand));
/// Where they would write if a card weren't open.
pub const IDLE_PROMPT: Sign = badge("›", SOFT.on(Paper::Chosen));
/// What they have said.
pub const SAID: Sign = badge("›", SOFT.on(Paper::Field));
/// A command that they run.
pub const OWN_COMMAND: Sign = badge("!", tag(Paper::Asks));
/// The row that Enter takes.
pub const CHOSEN: Sign = badge("›", tag(Paper::Brand));
/// The block that is marked while one reads.
pub const READING: Sign = badge("▸", tag(Paper::Brand));
/// Something is at work.
pub const ALIVE: Sign = steps(Ink::Brand);
/// It is, but nothing was heard of it for a while.
pub const SILENT: Sign = steps(Ink::Faint);
/// Somebody is asked.
pub const QUESTION: Sign = badge("?", tag(Paper::Asks));
/// A command proved the work.
pub const PROVED: Sign = badge("✓", tag(Paper::Proved));
pub const NOT_PROVED: Sign = badge("!", tag(Paper::Failed));
/// Nothing was checked, or not all.
pub const UNCHECKED: Sign = badge("?", tag(Paper::Slate));

const fn steps(ink: Ink) -> Sign {
    let style = Style::ink(ink);
    let side = (" ", Style::ink(Ink::Text));
    Sign([side, ("▂", style), ("▄", style), ("▆", style), side])
}

/// The number of a choice, which is also its key.
pub fn number(at: usize, is_chosen: bool) -> Sign {
    const DIGITS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    digit(DIGITS.get(at).copied().unwrap_or(" "), is_chosen)
}

/// The tenth choice, where its key is 0.
pub fn tenth(is_chosen: bool) -> Sign {
    digit("0", is_chosen)
}

fn digit(digit: &'static str, is_chosen: bool) -> Sign {
    badge(digit, if is_chosen { tag(Paper::Brand) } else { SOFT })
}

// What became of something, beside words in a row.

/// A sign with its color.
pub type Mark = Cell;

/// Somebody has to answer.
pub const NEEDS_YOU: Mark = ("!", WARN);
pub const DONE: Mark = ("✓", GOOD);
pub const DOING: Mark = ("▸", ACCENT);
pub const FAILED: Mark = ("✗", BAD);
pub const TO_DO: Mark = ("○", SOFT);

// Drawn as often as there is room.

pub const LINE: &str = "─";
/// A letter that must not be read.
pub const HIDDEN: &str = "•";
/// Before each point of a list.
pub const POINT: &str = "•";

// Columns.

/// The widest that code and tables get, and lines of an answer.
pub const MAX_TEXT: usize = 106;
pub const PROSE: usize = 88;
/// A window narrower than this has small margins, and one narrower than [`TINY`] none.
pub const NARROW: usize = 80;
pub const TINY: usize = 40;
/// From the left edge to the text: the signs and one empty cell. In a window with few columns the signs have
/// three cells.
pub const HANG: usize = 6;
pub const SMALL_HANG: usize = 4;
/// The column that says what something is or does, with the space after it.
pub const VERBS: usize = 12;
/// From this width of the text on, in a window of 100 columns, what a call printed keeps that column free. In a
/// narrower one it begins at the left, so that the lines of a log can be read.
pub const WIDE_OUTPUT: usize = 86;
/// Between two things in one row that have nothing to do with each other.
pub const GAP: &str = "   ";
