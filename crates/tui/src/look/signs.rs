//! Every sign, margin and column of the screen, each of them once.

use crate::style::{ACCENT, BAD, FAINT, GOOD, OWN, SOFT, Style, WARN};

/// A sign with its color.
pub type Sign = (&'static str, Style);

// In the margin, beside the text that it is about.

pub const PROMPT: Sign = ("›", ACCENT);
/// A command that the person runs.
pub const OWN_COMMAND: Sign = ("!", OWN);
/// The row that Enter takes.
pub const CHOSEN: Sign = ("›", ACCENT);
/// The block that is marked while one reads.
pub const READING: Sign = ("▸", ACCENT);
/// The program speaks for itself: on the first screen, and with an offer.
pub const OURS: Sign = ("▍", ACCENT);
pub const NONE: Sign = (" ", ACCENT);
/// Something is at work.
pub const ALIVE: Sign = ("▍", ACCENT);
/// It is, but nothing was heard of it for a while.
pub const SILENT: Sign = ("▍", FAINT);

// What became of something.

/// Somebody has to answer.
pub const NEEDS_YOU: Sign = ("!", WARN);
pub const DONE: Sign = ("✓", GOOD);
pub const DOING: Sign = ("▸", ACCENT);
pub const FAILED: Sign = ("✗", BAD);
pub const TO_DO: Sign = ("○", SOFT);

// Drawn as often as there is room.

pub const LINE: &str = "─";
/// The part of a line that is full, or that a light is on.
pub const HEAVY_LINE: &str = "━";
/// A letter that must not be read.
pub const HIDDEN: &str = "•";
/// Before each point of a list.
pub const POINT: &str = "•";

// Columns.

/// Text wider than this is tiring to read.
pub const MAX_TEXT: usize = 100;
/// The margin that holds the signs, and how wide it is in a window narrower than [`NARROW`].
pub const MARGIN: usize = 4;
pub const SMALL_MARGIN: usize = 2;
pub const NARROW: usize = 60;
/// The column that says what something is or does, with the space after it.
pub const VERBS: usize = 9;
/// Between two things in one row that have nothing to do with each other.
pub const GAP: &str = "   ";
