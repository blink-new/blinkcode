//! The pieces that all views are put together from: the columns, a row that says what was done, a row of
//! facts, and a line across.

use super::signs::{CHOSEN, HEAVY_LINE, LINE, MARGIN, NARROW, SMALL_MARGIN, Sign, VERBS};
use crate::{
    areas::{Area, Hit},
    screen::Screen,
    style::{FAINT, Style, TEXT},
    text::{self, Line, wrap},
};

/// The columns everything keeps to: signs, then one left edge and one right edge for all.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub mark: usize,
    pub left: usize,
    pub right: usize,
    pub width: usize,
}

impl Place {
    pub fn new(cols: usize, widest: usize) -> Self {
        let margin = if cols < NARROW { SMALL_MARGIN } else { MARGIN };
        let width = cols.saturating_sub(margin * 2).min(widest);
        let left = (cols - width) / 2;
        Self { mark: left.saturating_sub(2), left, right: left + width, width }
    }
}

/// Put a sign into the margin beside a row.
pub fn put_sign(screen: &mut Screen, place: &Place, row: usize, (sign, style): Sign) {
    screen.put(place.mark, row, place.left, sign, style);
}

/// What was done, to what, and what came of it: verbs share a column, and results the right edge.
pub fn ledger(
    verb: &str,
    verb_style: Style,
    object: &str,
    style: Style,
    result: &Line,
    width: usize,
) -> Line {
    let mut line = Line::new(&text::shorten(verb, VERBS - 1), verb_style);
    line.push(&" ".repeat(VERBS.saturating_sub(line.width())), TEXT);
    let room = width.saturating_sub(VERBS + result.width() + 2);
    let is_path = object.contains('/') && !object.contains(' ');
    let object = if is_path { text::shorten_middle(object, room) } else { text::shorten(object, room) };
    line.push(&object, style);
    if !result.is_empty() {
        line.push(&" ".repeat(width.saturating_sub(line.width() + result.width()).max(1)), TEXT);
        line.push_line(result);
    }
    line
}

/// The start of a row that belongs to the one above it.
pub fn indent() -> Line {
    Line::new(&" ".repeat(VERBS), TEXT)
}

/// The start of a row of facts: what it is about, in the column of the verbs.
pub fn label(name: &str, style: Style) -> Line {
    Line::new(&format!("{name:<VERBS$}"), style)
}

/// A fact in as many rows as it takes.
pub fn fact(name: &str, style: Style, value: &Line, width: usize, out: &mut Vec<Line>) {
    wrap(value, width, &label(name, style), &indent(), out);
}

/// A line across.
pub fn line(width: usize, style: Style) -> Line {
    Line::new(&LINE.repeat(width), style)
}

/// A line across, of which the first `full` columns stand out.
pub fn gauge(full: usize, width: usize, style: Style) -> Line {
    let mut line = Line::new(&HEAVY_LINE.repeat(full), style);
    line.push(&LINE.repeat(width - full), FAINT);
    line
}

/// A card that asks something: its rows end one row above `bottom`, with choices at their end. `mark` is the
/// row of choice number `selected` of `count`. Gives the row it begins in.
pub fn card(
    screen: &mut Screen,
    place: &Place,
    bottom: usize,
    (rows, mark): (Vec<Line>, usize),
    (selected, count): (usize, usize),
) -> usize {
    let top = bottom.saturating_sub(rows.len() + 1);
    let skipped = (rows.len() + 1).saturating_sub(bottom);
    for (at, line) in rows.iter().skip(skipped).enumerate() {
        screen.put_line(place.left, top + at, place.right, line);
    }
    if let Some(mark) = mark.checked_sub(skipped) {
        put_sign(screen, place, top + mark, CHOSEN);
    }
    for choice in 0..count {
        if let Some(row) = (top + mark + choice).checked_sub(selected + skipped) {
            screen.areas.push(Area::new(row, place.mark..place.right, Hit::Choice(choice)));
        }
    }
    top
}
