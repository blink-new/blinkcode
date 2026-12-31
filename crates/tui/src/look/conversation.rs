//! The conversation on the screen: its rows with the signs beside them, what is marked, and the moments.

use super::{
    frame::{Place, put_sign},
    rows::counted,
    signs,
};
use crate::{
    areas::{Area, Hit},
    format,
    screen::Screen,
    search,
    style::{FAINT, GOOD, Paper, SOFT, TEXT},
    text::{self, Line},
    transcript::{MOMENT_MS, Moment, Point, Row},
};

/// How the conversation is looked at.
pub struct Reader<'a> {
    pub now: u64,
    pub still: bool,
    /// The block that is marked, and the word that is searched for.
    pub marked: Option<usize>,
    pub wanted: &'a str,
    /// Text marked with the mouse, both ends included.
    pub selected: Option<(Point, Point)>,
}

/// Rows of the conversation from `top` on, as somebody sees them.
pub fn draw(screen: &mut Screen, place: &Place, top: usize, rows: &[Row<'_>], view: &Reader<'_>) {
    let mut has_mark = false;
    for (at, row) in rows.iter().enumerate() {
        if row.is_prompt {
            put_sign(screen, place, top + at, signs::PROMPT);
        }
        screen.put_line(place.left, top + at, place.right, row.line);
        if view.marked == Some(row.item) && row.line.width() > 0 {
            // Of a block that begins above the window, the first row that can be seen.
            let is_mark = !std::mem::replace(&mut has_mark, true);
            put_sign(screen, place, top + at, if is_mark { signs::READING } else { signs::NONE });
        }
        for (from, to) in find_words(&row.line.text, view.wanted) {
            let paper = if view.marked == Some(row.item) { Paper::CurrentMatch } else { Paper::Match };
            screen.highlight(place.left + from, top + at, place.left + to, paper);
        }
        if let Some(cols) = &row.undo {
            let cols = place.left + cols.start..place.left + cols.end;
            screen.areas.push(Area::new(top + at, cols, Hit::Undo));
        }
        if let Some((from, to)) = view.selected {
            let here = (row.item, row.row);
            let start = if here == (from.item, from.row) { from.col } else { 0 };
            let start = start.max(text::width(&row.line.text[..row.line.skip.min(row.line.text.len())]));
            let end = if here == (to.item, to.row) { to.col + 1 } else { usize::MAX };
            let end = end.min(row.line.width());
            if (from.item, from.row) <= here && here <= (to.item, to.row) && start < end {
                screen.highlight(place.left + start, top + at, place.left + end, Paper::Selected);
            }
        }
        if let Some(moment) = row.moment.filter(|_| !view.still) {
            draw_moment(screen, place, top + at, moment, view.now);
        }
        if let Some(since) = row.since {
            let clock = format::elapsed(view.now.saturating_sub(since));
            let col = place.right.saturating_sub(clock.len());
            screen.put(col, top + at, place.right, &clock, SOFT);
        }
    }
}

/// The columns of a word in a row.
fn find_words(line: &str, wanted: &str) -> Vec<(usize, usize)> {
    if wanted.is_empty() || !search::contains(line, wanted) {
        return Vec::new();
    }
    let ranges = search::fold(line).find(wanted);
    let column = |at: usize| text::width(&line[..at.min(line.len())]);
    ranges.into_iter().map(|(from, to)| (column(from), column(to))).collect()
}

/// Drawn over the finished row, so that without motion, or after it, the row is simply there.
fn draw_moment(screen: &mut Screen, place: &Place, row: usize, moment: Moment, now: u64) {
    match moment {
        Moment::Proved { since } if now.saturating_sub(since) < MOMENT_MS => {
            let light = place.width / 6;
            let head = eased(now - since) * (place.width + light) / 1_000;
            // Behind the light the line is green, before it still grey.
            screen.put(
                place.left + head.min(place.width),
                row,
                place.right,
                &signs::LINE.repeat(place.width),
                FAINT,
            );
            let from = place.left + head.saturating_sub(light);
            let to = place.left + head.min(place.width);
            screen.put(from.min(to), row, to, &signs::HEAVY_LINE.repeat(light), GOOD);
        }
        Moment::Counted { count, since } if now.saturating_sub(since) < MOMENT_MS => {
            let so_far = count * eased(now - since) as u64 / 1_000;
            let mut line = Line::new(
                &format!("{:>1$}", format::thousands(so_far), format::thousands(count).len()),
                TEXT.bold(),
            );
            let whole = counted(count);
            line.push_line(&whole.slice(format::thousands(count).len(), whole.text.len()));
            screen.put_line(place.left, row, place.right, &line);
        }
        _ => {}
    }
}

/// From 0 to 1,000: quick at first, slow at the end.
fn eased(ms: u64) -> usize {
    let left = MOMENT_MS.saturating_sub(ms) as f64 / MOMENT_MS as f64;
    ((1.0 - left.powi(3)) * 1_000.0) as usize
}
