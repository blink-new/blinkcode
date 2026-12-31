//! The pieces that all views are put together from: the columns, a row that says what was done, a row of
//! facts, and a line across.

use super::signs::{Cell, HANG, LINE, NARROW, Sign, TINY, VERBS, WIDE_HANG};
use crate::{
    areas::{Area, Hit},
    screen::Screen,
    style::{Paper, Style, TEXT},
    text::{self, Line, wrap},
};

/// The columns everything keeps to: one left edge with the badges, then one for the text, and one right edge.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    /// The left edge, where the badges stand.
    pub mark: usize,
    pub left: usize,
    pub right: usize,
    /// Of the text.
    pub width: usize,
}

impl Place {
    pub fn new(cols: usize, widest: usize) -> Self {
        // In a window for a few letters the text needs all of them.
        let hang = match cols {
            ..10 => 0,
            10..NARROW => HANG,
            _ => WIDE_HANG,
        };
        Self::with_hang(cols, widest, hang)
    }

    pub fn with_hang(cols: usize, widest: usize, hang: usize) -> Self {
        let margin = match cols {
            ..TINY => 0,
            TINY..NARROW => 2,
            _ => 4,
        };
        let width = cols.saturating_sub(margin * 2 + hang).min(widest);
        let mark = cols.saturating_sub(width + hang) / 2;
        let left = mark + hang;
        Self { mark, left, right: left + width, width }
    }

    /// The same columns, with the text further to the right.
    pub fn indented(self, by: usize) -> Self {
        let by = by.min(self.width);
        Self { left: self.left + by, width: self.width - by, ..self }
    }
}

/// Put a sign at the left edge of a row.
pub fn put_sign(screen: &mut Screen, place: &Place, row: usize, sign: Sign) {
    put_cells(screen, place, row, sign.cells);
}

/// What the sign has in the row below its own.
pub fn put_below(screen: &mut Screen, place: &Place, row: usize, sign: Sign) {
    put_cells(screen, place, row, sign.below);
}

fn put_cells(screen: &mut Screen, place: &Place, row: usize, cells: [Cell; 4]) {
    for (at, (cell, style)) in cells.into_iter().enumerate().filter(|(_, (cell, _))| !cell.is_empty()) {
        screen.put(place.mark + at, row, place.left, cell, style);
    }
}

/// Put a row with its sign. A band goes from one edge to the other.
pub fn put_row(screen: &mut Screen, place: &Place, row: usize, line: &Line) {
    let is_band = matches!(line.fill.paper, Paper::Field | Paper::Chosen);
    let start = if is_band { place.mark } else { place.left };
    if line.fill != Style::default() {
        screen.paint(start, row, place.right, line.fill);
    }
    screen.put_line(place.left, row, place.right, line);
    if is_band {
        screen.highlight(place.mark, row, place.right, line.fill.paper);
    }
    if let Some(sign) = line.sign {
        put_sign(screen, place, row, sign);
    }
}

pub fn put_rows(screen: &mut Screen, place: &Place, top: usize, rows: &[Line]) {
    for (at, line) in rows.iter().enumerate() {
        put_row(screen, place, top + at, line);
    }
}

/// The row that Enter takes, from one edge to the other.
pub fn choose(screen: &mut Screen, place: &Place, row: usize, sign: Sign) {
    screen.highlight(place.mark, row, place.right, Paper::Chosen);
    put_sign(screen, place, row, sign);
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

/// A line as wide as this.
pub fn line(width: usize, style: Style) -> Line {
    Line::new(&LINE.repeat(width), style)
}

/// The field to write in: `rows` rows of text that end `pad` rows above `bottom`, all of it a band. Gives its
/// first row; that of the text is `pad` below.
pub fn field(
    screen: &mut Screen,
    place: &Place,
    bottom: usize,
    (rows, pad): (usize, usize),
    sign: Sign,
) -> usize {
    let top = bottom.saturating_sub(rows + 2 * pad);
    for row in top..bottom {
        screen.paint(place.mark, row, place.right, TEXT.on(Paper::Field));
    }
    put_sign(screen, place, top + pad, sign);
    top
}

/// Text in the field. What it says about its background doesn't count there.
pub fn put_in_field(screen: &mut Screen, place: &Place, row: usize, line: &Line) -> usize {
    let end = screen.put_line(place.left, row, place.right, line);
    screen.highlight(place.left, row, place.right, Paper::Field);
    end
}

/// A card that asks something: its rows end right above `bottom`, with choices at their end. `mark` is the row
/// of choice number `selected` of `count`. Gives the row it begins in.
pub fn card(
    screen: &mut Screen,
    place: &Place,
    bottom: usize,
    (rows, mark): (Vec<Line>, usize),
    (selected, count): (usize, usize),
) -> usize {
    let top = bottom.saturating_sub(rows.len());
    let skipped = rows.len().saturating_sub(bottom);
    put_rows(screen, place, top, rows.get(skipped..).unwrap_or_default());
    for choice in 0..count {
        if let Some(row) = (top + mark + choice).checked_sub(selected + skipped) {
            screen.areas.push(Area::new(row, place.mark..place.right, Hit::Choice(choice)));
        }
    }
    top
}
