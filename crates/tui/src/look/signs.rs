//! Every sign, margin and column of the screen, each of them once.

use crate::style::{ACCENT, BAD, GOOD, Ink, Paper, SOFT, Style, WARN};

pub type Cell = (&'static str, Style);

/// What stands in the three cells at the left edge of a row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sign(pub [Cell; 3]);

/// A letter or a number on a field of its color.
pub const fn badge(sign: &'static str, style: Style) -> Sign {
    Sign([(" ", style), (sign, style), (" ", style)])
}

/// The B of Blink with something in the middle. The step at its right side makes it a B.
const fn b(sign: &'static str, ink: Ink, paper: Paper) -> Sign {
    let shape = Style::ink(ink);
    Sign([("▐", shape), (sign, tag(paper)), ("▙", shape)])
}

const fn tag(paper: Paper) -> Style {
    Style::ink(Ink::Tag).on(paper).bold()
}

/// The name of the program in a window that has no room for its face.
pub const OURS: Sign = b("■", Ink::Brand, Paper::Brand);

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
pub const QUESTION: Sign = b("?", Ink::Warn, Paper::Asks);
/// A command proved the work.
pub const PROVED: Sign = b("✓", Ink::Good, Paper::Proved);
pub const NOT_PROVED: Sign = b("!", Ink::Bad, Paper::Failed);
/// Nothing was checked, or not all.
pub const UNCHECKED: Sign = b("?", Ink::Soft, Paper::Slate);

const fn steps(ink: Ink) -> Sign {
    let style = Style::ink(ink);
    Sign([("▂", style), ("▄", style), ("▆", style)])
}

/// The number of a choice, which is also its key.
pub fn number(at: usize, is_chosen: bool) -> Sign {
    const DIGITS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let digit = DIGITS.get(at).copied().unwrap_or(" ");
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
/// From the left edge to the text, with the signs in it. The face at the top is as wide.
pub const HANG: usize = 6;
/// The same where nothing but the field stands, and in a window with few columns.
pub const SMALL_HANG: usize = 5;
/// The column that says what something is or does, with the space after it.
pub const VERBS: usize = 12;
/// Between two things in one row that have nothing to do with each other.
pub const GAP: &str = "   ";
