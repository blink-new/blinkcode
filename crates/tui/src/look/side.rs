//! A few agents side by side, and below them what the marked one has done last.

use super::{
    frame::{self, Place, choose, put_row, put_rows},
    signs::{self, HANG},
};
use crate::{
    areas::{Area, Hit},
    choices,
    screen::Screen,
    style::{FAINT, Paper, SOFT, Style, TEXT},
    text::{self, Line, wrap},
    transcript::Row,
};

/// One agent.
pub struct Column {
    pub id: String,
    pub name: String,
    /// What it does right now, in a word or two.
    pub state: (String, Style),
    pub took: String,
    pub says: String,
    /// The files it had in hand last.
    pub files: Vec<String>,
}

/// A narrower one says too little.
const NARROWEST: usize = 30;
const BETWEEN: usize = 3;
/// More than this are a list.
pub const MOST: usize = 3;
/// How many, the name and the line below it, what it does and says, and two files.
const COLUMNS: usize = 11;
/// The row with the keys, and the one before it.
const KEYS: usize = 2;
/// A line across, the name, and three rows of what the marked one did.
const LEAST_BELOW: usize = 8;

/// Is there room for so many?
pub fn fits(count: usize, place: &Place, height: usize) -> bool {
    let whole = place.right - place.mark;
    (1..=MOST).contains(&count)
        && height >= COLUMNS + KEYS
        && place.left - place.mark == HANG
        && width(whole, count) >= NARROWEST
}

fn width(whole: usize, count: usize) -> usize {
    (whole + BETWEEN) / count - BETWEEN
}

pub struct Side<'a> {
    /// How many there are, and how they are doing.
    pub totals: Line,
    pub columns: Vec<Column>,
    pub marked: usize,
    /// What the turn began with, and what was said to it.
    pub began: Option<(String, String)>,
    /// The newest rows of the marked one, as many as it was asked for.
    pub below: Vec<Row<'a>>,
}

/// The rows for the newest of the marked one in this height, and whether the request stands above.
pub fn arrange(height: usize) -> (usize, bool) {
    let spare = height.saturating_sub(COLUMNS + KEYS);
    let has_began = spare >= LEAST_BELOW + 5;
    let below = spare.saturating_sub(if has_began { 5 } else { 0 });
    (if below >= LEAST_BELOW { below - 5 } else { 0 }, has_began)
}

impl Side<'_> {
    pub fn draw(&self, screen: &mut Screen, place: &Place, first: usize, height: usize) {
        let (rows, has_began) = arrange(height);
        let mut top = first;
        if let Some((request, reply)) = self.began.as_ref().filter(|_| has_began) {
            // Two rows of the request and one of the answer, or one and two.
            let mut lines = wrapped(request, TEXT.bold(), place.width, 2);
            lines.iter_mut().for_each(|line| line.fill = TEXT.on(Paper::Field));
            lines[0].sign = Some(signs::SAID);
            let left = 3 - lines.len();
            put_rows(screen, place, top, &lines);
            put_rows(screen, place, top + lines.len() + 1, &wrapped(reply, TEXT, place.width, left));
            top += 5;
        }
        put_row(screen, place, top, &self.totals);
        let whole = place.right - place.mark;
        let each = width(whole, self.columns.len());
        for (at, column) in self.columns.iter().enumerate() {
            let mark = place.mark + at * (each + BETWEEN);
            // The last one takes what is left over.
            let right = if at + 1 == self.columns.len() { place.right } else { mark + each };
            let left = mark + HANG;
            let place = Place { mark, left, right, width: right - left };
            column.draw(screen, &place, top + 2, at, at == self.marked);
        }
        if rows > 0
            && let Some(column) = self.columns.get(self.marked)
        {
            let at = top + COLUMNS + 1;
            put_row(screen, place, at, &frame::line(place.width, FAINT));
            let name = Line::new(&text::shorten(&column.name, place.width), TEXT.bold());
            put_row(screen, place, at + 2, &name.with_sign(signs::number(self.marked, true)));
            for (row, line) in self.below.iter().enumerate().take(rows) {
                put_row(screen, place, at + 4 + row, line.line);
            }
        }
        let keys = [("← →", "select"), ("enter", "open"), ("ctrl+x", "stop this agent"), ("esc", "back")];
        put_row(screen, place, first + height - 1, &choices::keys_of(&keys, place.width));
    }
}

impl Column {
    fn draw(&self, screen: &mut Screen, place: &Place, top: usize, at: usize, is_marked: bool) {
        let name = Line::new(&text::shorten(&self.name, place.width), TEXT.bold());
        put_row(screen, place, top, &name.with_sign(signs::number(at, is_marked)));
        if is_marked {
            choose(screen, place, top, signs::number(at, true));
        }
        put_row(screen, place, top + 1, &frame::line(place.width, FAINT));
        let (state, style) = &self.state;
        let mut line =
            Line::new(&text::shorten(state, place.width.saturating_sub(self.took.len() + 1)), style.bold());
        line.push(&" ".repeat(place.width.saturating_sub(line.width() + self.took.len())), TEXT);
        line.push(&self.took, SOFT);
        put_row(screen, place, top + 3, &line);
        put_rows(screen, place, top + 4, &wrapped(&self.says, TEXT, place.width, 2));
        for (row, file) in self.files.iter().enumerate().take(2) {
            let file = Line::new(&text::shorten_middle(file, place.width), SOFT);
            put_row(screen, place, top + 7 + row, &file);
        }
        for row in top..top + 9 {
            screen.areas.push(Area::new(row, place.mark..place.right, Hit::Agent(self.id.clone())));
        }
    }
}

/// The first rows of a text. One that is longer ends with `…`.
fn wrapped(words: &str, style: Style, width: usize, most: usize) -> Vec<Line> {
    let words = text::prose(words.trim()).replace('\n', " ");
    let none = Line::default();
    let mut out = Vec::new();
    wrap(&Line::new(&words, style), width, &none, &none, &mut out);
    if out.len() > most {
        out.truncate(most);
        if let Some(last) = out.last_mut() {
            let kept = text::shorten(&format!("{} …", last.text.trim_end()), width).into_owned();
            *last = Line::new(if text::width(&kept) < width { &kept } else { &last.text }, style);
        }
    }
    if out.is_empty() { vec![none] } else { out }
}
