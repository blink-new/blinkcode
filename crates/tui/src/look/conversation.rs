//! The conversation on the screen: its rows with the signs beside them, what is marked, and the moments.

use super::{
    frame::{Place, put_row, put_sign},
    rows::{BEFORE_DIFF, DIFF, TO_READ, went_back},
    signs,
};
use crate::{
    areas::{Area, Hit},
    format,
    screen::Screen,
    search,
    style::{Paper, SOFT, TEXT},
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
    /// The item and its row with the place that the search is at.
    pub place: Option<(usize, usize)>,
    /// Text marked with the mouse, both ends included.
    pub selected: Option<(Point, Point)>,
}

/// Rows of the conversation from `top` on, as somebody sees them.
pub fn draw(screen: &mut Screen, place: &Place, top: usize, rows: &[Row<'_>], view: &Reader<'_>) {
    let mut has_mark = false;
    for (at, row) in rows.iter().enumerate() {
        if let Some(opening) = row.opening {
            opening.draw(screen, place, top + at);
            continue;
        }
        put_row(screen, place, top + at, row.line);
        let start = place.left;
        if view.marked == Some(row.item) && row.line.width() > 0 {
            // Of a block that begins above the window, the first row that can be seen.
            if !std::mem::replace(&mut has_mark, true) {
                put_sign(screen, place, top + at, signs::READING);
            }
        }
        for (from, to) in find_words(&row.line.text, view.wanted) {
            let is_shown = view.place == Some((row.item, row.row));
            let paper = if is_shown { Paper::CurrentMatch } else { Paper::Match };
            screen.highlight(start + from, top + at, start + to, paper);
        }
        if let Some(byte) = row.line.text.find(TO_READ) {
            let from = place.left + text::width(&row.line.text[..byte]);
            screen.areas.push(Area::new(top + at, from..place.left + row.line.width(), Hit::Call(row.item)));
        }
        if let Some(before) = row.line.text.strip_suffix(DIFF).filter(|before| before.ends_with(BEFORE_DIFF))
        {
            let from = place.left + text::width(before);
            screen.areas.push(Area::new(top + at, from..from + DIFF.len(), Hit::Run(DIFF)));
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
            let (end, left) = (end.min(row.line.width()), place.left);
            if (from.item, from.row) <= here && here <= (to.item, to.row) && start < end {
                screen.highlight(left + start, top + at, left + end, Paper::Selected);
            }
        }
        if let Some(moment) = row.moment.filter(|_| !view.still) {
            draw_moment(screen, place, top + at, moment, view.now);
        }
        if let Some(since) = row.since {
            let clock = format::elapsed(view.now.saturating_sub(since));
            let col = place.right.saturating_sub(clock.len());
            // On the band of the person's own command it stands on that.
            screen.put(col, top + at, place.right, &clock, SOFT.on(row.line.fill.paper));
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
            let (width, light) = (place.width, place.width / 6);
            let head = eased(now - since) * (width + light) / 1_000;
            // Behind the light the row is green, before it still as any other. The words stand all the time.
            let place_of = |at: usize| place.left + at.min(width);
            screen.highlight(place_of(head), row, place.right, Paper::None);
            screen.highlight(place_of(head.saturating_sub(light)), row, place_of(head), Paper::AddedWord);
        }
        Moment::WentBack { back, since } if now.saturating_sub(since) < MOMENT_MS => {
            let Some((count, _)) = back.parts().next() else { return };
            let so_far = count * eased(now - since) as u64 / 1_000;
            let mut line = Line::new(
                &format!("{:>1$}", format::thousands(so_far), format::thousands(count).len()),
                TEXT.bold(),
            );
            let whole = went_back(&back);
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
