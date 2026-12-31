//! Every sign, margin and column of the screen, each of them once.

use crate::style::{ACCENT, BAD, GOOD, Ink, Paper, SOFT, Style, WARN};

pub type Cell = (&'static str, Style);

/// What stands at the left edge of a row, and of the one below it when nothing else does. An empty cell
/// leaves what is there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sign {
    pub cells: [Cell; 4],
    pub below: [Cell; 4],
}

const NONE: Cell = ("", Style::ink(Ink::Text));

const fn small(cells: [Cell; 3]) -> Sign {
    Sign { cells: [cells[0], cells[1], cells[2], NONE], below: [NONE; 4] }
}

/// A letter or a number on a field of its color.
pub const fn badge(sign: &'static str, style: Style) -> Sign {
    small([(" ", style), (sign, style), (" ", style)])
}

/// The B of Blink with something in the middle. The step at its right side makes it a B.
const fn b(sign: &'static str, ink: Ink, paper: Paper) -> Sign {
    let shape = Style::ink(ink);
    small([("▐", shape), (sign, tag(paper)), ("▙", shape)])
}

/// The B that speaks: an eye that looks at the words, and a smile.
const fn speaks(eye: &'static str) -> Sign {
    let shape = Style::ink(Ink::Soft);
    let (half, full) = (("▐", shape), ("█", shape));
    Sign {
        cells: [half, full, (eye, tag(Paper::Slate)), ("▌", shape)],
        below: [half, full, ("˘", tag(Paper::Slate)), full],
    }
}

const fn tag(paper: Paper) -> Style {
    Style::ink(Ink::Tag).on(paper).bold()
}

/// The B at the top of the window. Its eye narrows while something goes on.
pub const WAITING: Sign = b("■", Ink::Brand, Paper::Brand);
pub const WORKING: Sign = b("━", Ink::Brand, Paper::Brand);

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
/// Blink Code has said this. It winks: the work is done.
pub const ANSWER: Sign = speaks("─");
/// The same while the turn goes on, with an open eye.
pub const ANSWERING: Sign = speaks("■");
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
    small([("▂", style), ("▄", style), ("▆", style)])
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

/// Text wider than this is tiring to read.
pub const MAX_TEXT: usize = 106;
/// A window narrower than this has small margins, and one narrower than [`TINY`] none.
pub const NARROW: usize = 80;
pub const TINY: usize = 40;
/// From the left edge to the text, with the signs in it. A wide window has more air there.
pub const HANG: usize = 5;
pub const WIDE_HANG: usize = 6;
/// The column that says what something is or does, with the space after it.
pub const VERBS: usize = 12;
/// Between two things in one row that have nothing to do with each other.
pub const GAP: &str = "   ";
