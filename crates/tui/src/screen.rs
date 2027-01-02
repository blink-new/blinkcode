//! The grid of cells and the bytes that turn the last frame into this one.

use std::{collections::HashMap, sync::Arc};

use crate::{
    areas::{Area, Hit},
    input::Key,
    style::{Ink, Paper, Style},
    text::{self, Line},
    theme::Theme,
};

/// A character, or the number of a longer one in [`Table`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Symbol(u32);

/// The second cell of a wide character.
const TAIL: Symbol = Symbol(u32::MAX);
const SPACE: Symbol = Symbol(b' ' as u32);
const TABLE: u32 = 1 << 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    symbol: Symbol,
    style: Style,
    /// 0 is no link.
    link: u16,
}

/// Text moves up by this many rows between two frames, seldom by more.
const MOST_MOVED: usize = 12;
/// Rows that must be saved before moving them is worth it.
const LEAST_MOVED: usize = 4;

/// From the cursor to the end of the window.
const CLEAR_BELOW: &[u8] = b"\x1b[0m\x1b[J";

/// Whatever the terminal shows there, it isn't what we want.
const UNKNOWN: Cell = Cell { symbol: TAIL, ..BLANK };

const BLANK: Cell = Cell {
    symbol: SPACE,
    style: Style {
        ink: Ink::Text,
        paper: Paper::None,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
    },
    link: 0,
};

/// Characters of more than one code point, and links, kept once for all frames.
#[derive(Default)]
struct Table {
    clusters: Vec<Box<str>>,
    by_cluster: HashMap<Box<str>, u32>,
    links: Vec<Arc<str>>,
    by_link: HashMap<Arc<str>, u16>,
}

impl Table {
    /// Every letter of a frame comes through here. Texts are cleaned before, and what was forgotten ends here.
    fn symbol(&mut self, cluster: &str) -> Symbol {
        let mut chars = cluster.chars();
        if let (Some(only), None) = (chars.next(), chars.next()) {
            return Symbol(if text::is_order(only) { '\u{fffd}' } else { only } as u32);
        }
        if let Some(index) = self.by_cluster.get(cluster) {
            return Symbol(TABLE | index);
        }
        let index = self.clusters.len() as u32;
        self.clusters.push(cluster.into());
        self.by_cluster.insert(cluster.into(), index);
        Symbol(TABLE | index)
    }

    fn write(&self, symbol: Symbol, out: &mut String) {
        if symbol.0 & TABLE != 0 {
            out.push_str(self.clusters.get((symbol.0 ^ TABLE) as usize).map_or(" ", |cluster| cluster));
        } else {
            out.push(char::from_u32(symbol.0).unwrap_or(' '));
        }
    }

    /// Every address of a frame comes through here. One that is more than an address is none, and its words stay.
    fn link(&mut self, link: Option<&Arc<str>>) -> u16 {
        let Some(link) = link.filter(|link| !link.contains(text::is_order)) else { return 0 };
        if let Some(id) = self.by_link.get(link) {
            return *id;
        }
        let Ok(id) = u16::try_from(self.links.len() + 1) else { return 0 };
        self.links.push(Arc::clone(link));
        self.by_link.insert(Arc::clone(link), id);
        id
    }

    fn is_full(&self) -> bool {
        self.clusters.len() > 4096 || self.links.len() > 4096
    }
}

/// What the terminal can do beyond plain text and color.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Abilities {
    /// Mode 2026: a frame is shown in one piece.
    pub whole_frames: bool,
    /// OSC 8.
    pub links: bool,
}

pub struct Screen {
    cols: usize,
    rows: usize,
    /// What the terminal shows, unless `stale`.
    shown: Vec<Cell>,
    next: Vec<Cell>,
    table: Table,
    /// Where the next letter will appear, or `None` to hide the cursor.
    pub cursor: Option<(usize, usize)>,
    /// What can be clicked in the frame that is being drawn. The last one lies on top.
    pub areas: Vec<Area>,
    shown_cursor: Option<(usize, usize)>,
    stale: bool,
    /// Where row 0 stands in the terminal. Above 0 only rows that are in the terminal are used.
    pub top: isize,
    is_printing: bool,
}

impl Screen {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cells = vec![BLANK; cols * rows];
        Self {
            cols,
            rows,
            shown: cells.clone(),
            next: cells,
            table: Table::default(),
            cursor: None,
            areas: Vec::new(),
            shown_cursor: None,
            stale: true,
            top: 0,
            is_printing: false,
        }
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        if (cols, rows) != (self.cols, self.rows) {
            (self.cols, self.rows) = (cols, rows);
            for cells in [&mut self.shown, &mut self.next] {
                cells.clear();
                cells.resize(cols * rows, BLANK);
            }
            self.stale = true;
        }
    }

    /// Draw everything again next time, as after another program used the terminal.
    pub fn forget(&mut self) {
        self.stale = true;
    }

    /// Start a frame.
    pub fn clear(&mut self) {
        if self.table.is_full() {
            self.table = Table::default();
            self.stale = true;
        }
        self.next.fill(BLANK);
        self.cursor = None;
        self.areas.clear();
    }

    /// Write a hint that names a key, at a place where a click does what the key does.
    pub fn put_hint(&mut self, col: usize, row: usize, right: usize, text: &str, style: Style, key: Key) {
        let end = self.put(col, row, right, text, style);
        self.areas.push(Area::new(row, col..end, Hit::Key(key)));
    }

    /// Write `text` at a cell. Returns the column after it. Nothing is written past `right`.
    pub fn put(&mut self, col: usize, row: usize, right: usize, text: &str, style: Style) -> usize {
        self.put_link(col, row, right, text, style, None, col)
    }

    #[expect(clippy::too_many_arguments, reason = "one place writes cells, and this is all it needs")]
    fn put_link(
        &mut self,
        col: usize,
        row: usize,
        right: usize,
        text: &str,
        style: Style,
        link: Option<&Arc<str>>,
        origin: usize,
    ) -> usize {
        let right = right.min(self.cols);
        let link = self.table.link(link);
        let mut col = col;
        if row >= self.rows {
            return col;
        }
        for (cluster, width) in text::cells(text) {
            let step = text::advance(cluster, width, col.saturating_sub(origin));
            if col + step > right {
                break;
            }
            let start = row * self.cols + col;
            let is_blank = cluster == "\t";
            let symbol = if is_blank { SPACE } else { self.table.symbol(text::shorten_cluster(cluster)) };
            for (offset, cell) in self.next[start..start + step].iter_mut().enumerate() {
                let symbol = if offset == 0 || is_blank { symbol } else { TAIL };
                *cell = Cell { symbol, style, link };
            }
            col += step;
        }
        col
    }

    /// Draw a laid-out line between two columns.
    pub fn put_line(&mut self, left: usize, row: usize, right: usize, line: &Line) -> usize {
        if line.fill != Style::default() {
            self.paint(left, row, right, line.fill);
        }
        // Tabs are counted from where the text starts, not from the margin before it.
        let origin = left + text::width(&line.text[..line.skip]);
        let (mut col, mut start) = (left, 0);
        for run in &line.runs {
            let text = &line.text[start..run.end];
            col = self.put_link(col, row, right, text, run.style, run.link.as_ref(), origin);
            start = run.end;
        }
        col
    }

    /// Fill cells with a style, removing what was there.
    pub fn paint(&mut self, left: usize, row: usize, right: usize, style: Style) {
        if row < self.rows {
            let right = right.min(self.cols);
            let start = row * self.cols;
            self.next[start + left.min(right)..start + right].fill(Cell { style, ..BLANK });
        }
    }

    /// Change the background of cells, keeping their text.
    pub fn highlight(&mut self, left: usize, row: usize, right: usize, paper: Paper) {
        if row < self.rows {
            let right = right.min(self.cols);
            let start = row * self.cols;
            for cell in &mut self.next[start + left.min(right)..start + right] {
                cell.style.paper = paper;
                // Grey on a colored row is hard to read.
                if paper == Paper::Selected && cell.style.ink == Ink::Soft {
                    cell.style.ink = Ink::Text;
                }
            }
        }
    }

    /// Everything above `end` in one grey, without grounds and without bold letters. Badges stay badges, and so does the
    /// large name, whose letters are made of ground.
    pub fn fade(&mut self, end: usize) {
        for cell in &mut self.next[..end.min(self.rows) * self.cols] {
            cell.style = match cell.style.paper {
                Paper::Brand
                | Paper::Proved
                | Paper::Asks
                | Paper::Failed
                | Paper::Slate
                | Paper::Name { .. } => Style::ink(Ink::Tag).on(Paper::Slate),
                _ => Style::ink(Ink::Past),
            };
        }
    }

    /// The rows above `first` are not ours: whatever was drawn there, the terminal keeps what it has.
    pub fn keep_above(&mut self, first: usize) {
        let cells = first * self.cols;
        self.next[..cells].copy_from_slice(&self.shown[..cells]);
    }

    /// Write the bytes that turn what is shown into the frame that was drawn. Writes nothing
    /// when they are the same.
    pub fn flush(&mut self, theme: &Theme, abilities: Abilities, out: &mut Vec<u8>) {
        let begin = out.len();
        out.extend_from_slice(if abilities.whole_frames { b"\x1b[?2026h\x1b[?25l" } else { b"\x1b[?25l" });
        let body = out.len();
        if self.stale {
            theme.write(Style::default(), out);
            out.extend_from_slice(b"\x1b[2J");
            // Not every terminal clears with the color of the ground.
            self.shown.fill(if theme.paints() { UNKNOWN } else { BLANK });
        }
        let mut pen = Pen { style: Some(Style::default()), link: 0, at: None };
        if !self.stale {
            pen.style = None;
            // Terminals that take whole frames know this too, and nobody sees it half done.
            if abilities.whole_frames && !theme.paints() {
                self.move_rows(out);
            }
        }
        for row in 0..self.rows {
            self.flush_row(row, theme, abilities, &mut pen, out);
        }
        if pen.link != 0 {
            out.extend_from_slice(b"\x1b]8;;\x1b\\");
        }
        if out.len() == body && self.cursor == self.shown_cursor && !self.stale {
            out.truncate(begin);
            return;
        }
        if pen.style.is_some_and(|style| style != Style::default()) {
            out.extend_from_slice(b"\x1b[0m");
        }
        if let Some((col, row)) = self.cursor {
            self.move_to(col, row, out);
            out.extend_from_slice(b"\x1b[?25h");
        }
        if abilities.whole_frames {
            out.extend_from_slice(b"\x1b[?2026l");
        }
        self.shown.copy_from_slice(&self.next);
        self.shown_cursor = self.cursor;
        self.stale = false;
    }

    /// When text moved up, let the terminal move its rows: one short code in place of all of
    /// them. What came in below is blank then, and drawn like any other change.
    fn move_rows(&mut self, out: &mut Vec<u8>) {
        let cols = self.cols;
        let row = |cells: &[Cell], row: usize| -> std::ops::Range<usize> {
            debug_assert!(cells.len() >= (row + 1) * cols);
            row * cols..(row + 1) * cols
        };
        let same = |shown: usize, next: usize| {
            self.shown[row(&self.shown, shown)] == self.next[row(&self.next, next)]
        };
        let Some(first) = (0..self.rows).find(|at| !same(*at, *at)) else { return };
        // From the first row of the terminal they would go into its scrollback.
        if self.top < 0 && self.at(first) == 0 {
            return;
        }
        let last = (first..self.rows).rfind(|at| !same(*at, *at)).unwrap_or(first);
        let is_blank = |at: usize| self.next[row(&self.next, at)].iter().all(|cell| *cell == BLANK);
        let kept = |by: usize| (first..=last - by).filter(|at| same(at + by, *at) && !is_blank(*at)).count();
        let most = MOST_MOVED.min(last - first);
        let Some((rows, by)) =
            (1..=most).map(|by| (kept(by), by)).max_by_key(|(rows, by)| (*rows, usize::MAX - by))
        else {
            return;
        };
        let stay = (first..=last).filter(|at| same(*at, *at) && !is_blank(*at)).count();
        if rows < stay + LEAST_MOVED {
            return;
        }
        out.extend_from_slice(
            format!("\x1b[{};{}r\x1b[{by}S\x1b[r", self.at(first) + 1, self.at(last) + 1).as_bytes(),
        );
        self.shown.copy_within((first + by) * cols..(last + 1) * cols, first * cols);
        self.shown[(last + 1 - by) * cols..(last + 1) * cols].fill(BLANK);
    }

    fn flush_row(&self, row: usize, theme: &Theme, abilities: Abilities, pen: &mut Pen, out: &mut Vec<u8>) {
        let range = row * self.cols..(row + 1) * self.cols;
        let (shown, next) = (&self.shown[range.clone()], &self.next[range]);
        if shown == next {
            return;
        }
        // From here to the end the row is blank, which one short code can say.
        let end = if theme.paints() {
            self.cols
        } else {
            next.iter().rposition(|cell| *cell != BLANK).map_or(0, |last| last + 1)
        };
        let mut symbol = String::new();
        let mut force = false;
        let mut col = 0;
        while col < end {
            let cell = next[col];
            let width = 1 + next[col + 1..].iter().take_while(|cell| cell.symbol == TAIL).count();
            let same = shown[col..col + width] == next[col..col + width];
            if same && !force {
                col += width;
                continue;
            }
            if pen.at != Some((col, row)) {
                self.move_to(col, row, out);
            }
            if pen.style != Some(cell.style) {
                theme.write(cell.style, out);
                pen.style = Some(cell.style);
            }
            if pen.link != cell.link && abilities.links {
                self.write_link(cell.link, out);
                pen.link = cell.link;
            }
            symbol.clear();
            self.table.write(cell.symbol, &mut symbol);
            force = text::width_is_unsure(&symbol);
            if force {
                // Terminals disagree about this one: blank its cells, draw it, and say where to go on.
                out.extend(std::iter::repeat_n(b' ', width));
                self.move_to(col, row, out);
            }
            out.extend_from_slice(symbol.as_bytes());
            col += width;
            pen.at = (!force).then_some((col, row));
        }
        if shown[end..].iter().any(|cell| *cell != BLANK) {
            if pen.at != Some((end, row)) {
                self.move_to(end, row, out);
            }
            if pen.style != Some(Style::default()) {
                out.extend_from_slice(b"\x1b[0m");
                pen.style = Some(Style::default());
            }
            out.extend_from_slice(b"\x1b[K");
            pen.at = None;
        }
    }

    /// The row of the terminal.
    fn at(&self, row: usize) -> usize {
        usize::try_from(self.top + row as isize).unwrap_or(0)
    }

    fn move_to(&self, col: usize, row: usize, out: &mut Vec<u8>) {
        if self.is_printing {
            // Only the column is known: the row is wherever the text has come to.
            out.extend_from_slice(format!("\x1b[{}G", col + 1).as_bytes());
        } else {
            move_to(col, self.at(row), out);
        }
    }

    /// The first row with something on it.
    pub fn first_used(&self) -> usize {
        self.next
            .chunks(self.cols.max(1))
            .position(|row| row.iter().any(|cell| *cell != BLANK))
            .unwrap_or(self.rows)
    }

    /// Write the rows from `first` on one under the other, from where the cursor is: the terminal
    /// scrolls by itself when they reach its end. What stands above goes into its scrollback. What stood in their place
    /// is written over row by row, so that nothing is empty for a moment. `is_last`: below them nothing is left.
    pub fn print(
        &mut self,
        first: usize,
        is_last: bool,
        theme: &Theme,
        abilities: Abilities,
        out: &mut Vec<u8>,
    ) {
        self.shown.fill(UNKNOWN);
        self.is_printing = true;
        for row in first..self.rows {
            out.extend_from_slice(if row > first { b"\r\n" } else { b"\r" });
            // What is left below goes once the last row stands there. Behind a full one the cursor is on its last cell,
            // which would go with it, so there it goes first.
            let clears = is_last && row + 1 == self.rows;
            let is_full = theme.paints() || self.next[(row + 1) * self.cols - 1] != BLANK;
            if clears && is_full {
                out.extend_from_slice(CLEAR_BELOW);
            }
            let mut pen = Pen { style: None, link: 0, at: None };
            self.flush_row(row, theme, abilities, &mut pen, out);
            if pen.link != 0 {
                out.extend_from_slice(b"\x1b]8;;\x1b\\");
            }
            out.extend_from_slice(if clears && !is_full { CLEAR_BELOW } else { b"\x1b[0m" });
        }
        self.is_printing = false;
        self.shown.copy_from_slice(&self.next);
        self.shown_cursor = None;
        self.stale = false;
    }

    /// Has the terminal to be drawn afresh?
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// The row the cursor stands in, in the terminal's last frame.
    pub fn cursor_shown(&self) -> Option<usize> {
        self.shown_cursor.map(|(_, row)| row)
    }

    /// How many more rows the ones from `first` to the cursor take in a window of `cols`
    /// columns, which breaks what is longer.
    pub fn wraps_above_cursor(&self, first: usize, cols: usize) -> usize {
        let until = self.cursor_shown().unwrap_or(first);
        let used = |row: usize| {
            let cells = &self.shown[row * self.cols..(row + 1) * self.cols];
            cells.iter().rposition(|cell| *cell != BLANK).map_or(0, |last| last + 1)
        };
        (first..until).map(|row| used(row).saturating_sub(1) / cols.max(1)).sum()
    }

    /// Put the cursor where it belongs after [`Screen::print`], and show it. A hidden one goes to the row `first`.
    /// The last row was printed last, so it is clear how far up that is, whatever row of the terminal it is.
    pub fn place_cursor(&mut self, first: usize, out: &mut Vec<u8>) {
        let (col, row) = self.cursor.unwrap_or((0, first));
        let up = self.rows - 1 - row;
        if up > 0 {
            out.extend_from_slice(format!("\x1b[{up}A").as_bytes());
        }
        out.extend_from_slice(format!("\x1b[{}G", col + 1).as_bytes());
        if self.cursor.is_some() {
            out.extend_from_slice(b"\x1b[?25h");
        }
        self.shown_cursor = self.cursor;
    }

    /// Put it back to where the last frame left it. A hidden one goes to the row `first`.
    pub fn return_cursor(&self, first: usize, out: &mut Vec<u8>) {
        let (col, row) = self.shown_cursor.unwrap_or((0, first));
        self.move_to(col, row, out);
    }

    fn write_link(&self, link: u16, out: &mut Vec<u8>) {
        match link.checked_sub(1).and_then(|index| self.table.links.get(usize::from(index))) {
            // The id joins the rows of a link that wraps.
            Some(address) => {
                out.extend_from_slice(format!("\x1b]8;id=b{link};{address}\x1b\\").as_bytes());
            }
            None => out.extend_from_slice(b"\x1b]8;;\x1b\\"),
        }
    }

    /// The rows as plain text, without spaces at their ends.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for row in self.next.chunks(self.cols.max(1)) {
            for cell in row.iter().filter(|cell| cell.symbol != TAIL) {
                self.table.write(cell.symbol, &mut out);
            }
            out.truncate(out.trim_end_matches(' ').len());
            out.push('\n');
        }
        out
    }

    /// Pieces of a row that look the same: column, width, text, style. For pictures and tests.
    pub fn pieces(&self, row: usize) -> Vec<(usize, usize, String, Style)> {
        let mut out: Vec<(usize, usize, String, Style)> = Vec::new();
        let cells = &self.next[row * self.cols..(row + 1) * self.cols];
        for (col, cell) in cells.iter().enumerate() {
            let is_tail = cell.symbol == TAIL;
            match out.last_mut() {
                Some((_, width, text, style)) if is_tail || *style == cell.style => {
                    *width += 1;
                    if !is_tail {
                        self.table.write(cell.symbol, text);
                    }
                }
                _ => {
                    let mut text = String::new();
                    self.table.write(cell.symbol, &mut text);
                    out.push((col, 1, text, cell.style));
                }
            }
        }
        out
    }
}

/// What the terminal's own pen looks like after the bytes so far; `None` is unknown.
struct Pen {
    style: Option<Style>,
    link: u16,
    at: Option<(usize, usize)>,
}

fn move_to(col: usize, row: usize, out: &mut Vec<u8>) {
    out.extend_from_slice(format!("\x1b[{};{}H", row + 1, col + 1).as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        style::{ACCENT, TEXT},
        theme::{Depth, Ground},
    };

    fn flush(screen: &mut Screen) -> String {
        let mut out = Vec::new();
        let abilities = Abilities { whole_frames: true, links: true };
        screen.flush(&Theme::new(Depth::True, Some(Ground::DARK)), abilities, &mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_frame_has_only_letters_and_addresses() {
        let mut screen = Screen::new(20, 3);
        screen.put(0, 0, 20, "one\r\ntwo\u{2028}three", TEXT);
        assert_eq!(screen.text().lines().next(), Some("onetwo\u{fffd}three"));
        assert!(!flush(&mut screen).contains('\u{2028}'));
        for (address, is_link) in [("https://a.b/é漢?c=d%20e", true), ("https://a.b/\tc", false)] {
            let mut line = Line::default();
            line.push_link("docs", TEXT, Some(address.into()));
            let mut screen = Screen::new(20, 3);
            screen.put_line(0, 0, 20, &line);
            let out = flush(&mut screen);
            assert!(out.contains("docs") && out.contains(address) == is_link, "{out:?}");
        }
    }

    #[test]
    fn a_frame_without_a_change_writes_nothing() {
        let mut screen = Screen::new(20, 3);
        screen.put(0, 0, 20, "hello", TEXT);
        assert!(flush(&mut screen).contains("hello"));
        screen.clear();
        screen.put(0, 0, 20, "hello", TEXT);
        assert_eq!(flush(&mut screen), "");
    }

    /// Else the last row is empty for a moment. Behind a full row the cursor stands on its last cell, which would go too.
    #[test]
    fn what_is_left_below_goes_after_the_last_row_is_written() {
        for (last, is_full) in [("the end", false), ("the end of ten cells!", true)] {
            let mut screen = Screen::new(21, 2);
            screen.put(0, 0, 21, "first", TEXT);
            screen.put(0, 1, 21, last, TEXT);
            let mut out = Vec::new();
            let theme = Theme::new(Depth::True, Some(Ground::DARK));
            screen.print(0, true, &theme, Abilities::default(), &mut out);
            let out = String::from_utf8(out).unwrap();
            let (words, clears) = (out.find("the end").unwrap(), out.find("\x1b[J").unwrap());
            assert!(out.matches("\x1b[J").count() == 1 && (clears < words) == is_full, "{out:?}");
        }
    }

    /// While a question stands, what is above it is grey. The name went away with the grounds, and left a hole.
    #[test]
    fn the_large_name_stays_when_everything_is_grey() {
        let mut screen = Screen::new(80, 6);
        for (row, line) in crate::look::wordmark::rows(None).iter().enumerate() {
            screen.put_line(0, row, 80, line);
        }
        let letters = |screen: &Screen| -> Vec<bool> {
            screen.next.iter().map(|cell| cell.style.paper != Paper::None).collect()
        };
        let before = letters(&screen);
        assert!(before.iter().filter(|is_letter| **is_letter).count() > 100);
        screen.fade(6);
        assert_eq!(letters(&screen), before);
    }

    /// TUI-087, TUI-091
    #[test]
    fn only_changed_cells_are_sent_in_one_piece() {
        let mut screen = Screen::new(80, 2);
        screen.put(2, 1, 80, "working 9s", ACCENT);
        flush(&mut screen);
        screen.clear();
        screen.put(2, 1, 80, "working 8s", ACCENT);
        let bytes = flush(&mut screen);
        assert!(bytes.starts_with("\x1b[?2026h\x1b[?25l") && bytes.ends_with("\x1b[?2026l"), "{bytes:?}");
        assert!(bytes.contains("\x1b[2;11H") && !bytes.contains("9s") && bytes.len() < 70, "{bytes:?}");
    }

    /// A terminal shows the same after moved rows as after a frame that was drawn afresh.
    #[test]
    fn rows_that_moved_end_where_a_fresh_frame_has_them() {
        let (cols, rows) = (40, 24);
        let theme = Theme::new(Depth::True, Some(Ground::DARK));
        let abilities = Abilities { whole_frames: true, links: true };
        let size = |cells: usize| std::num::NonZero::new(cells as u16).unwrap();
        let empty = || vt100::Parser::new(size(rows), size(cols), 0);
        let mut terminal = empty();
        let mut screen = Screen::new(cols, rows);
        let (mut top, mut moved, mut state) = (0usize, 0, 7u64);
        let mut random = |below: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        };
        for frame in 0..400 {
            top += random(4) as usize;
            screen.clear();
            // Text that moves between a head and a foot that stay, as in a conversation.
            screen.put(0, 0, cols, "the head", ACCENT);
            for at in 1..rows - 3 {
                let line = top + at;
                let text = if line % 5 == 0 { String::new() } else { format!("{line} 日本 line of text") };
                let style = if line % 7 == 0 { ACCENT.bold() } else { TEXT };
                screen.put(2, at, cols, &text, style);
            }
            screen.put(0, rows - 2, cols, &format!("foot {frame}"), TEXT);
            let mut out = Vec::new();
            screen.flush(&theme, abilities, &mut out);
            moved += usize::from(out.windows(3).any(|part| part == b"\x1b[r"));
            terminal.process(&out);
            let mut copy = Screen::new(cols, rows);
            copy.next.copy_from_slice(&screen.next);
            let mut whole = Vec::new();
            copy.flush(&theme, abilities, &mut whole);
            let mut fresh = empty();
            fresh.process(&whole);
            for (row, col) in (0..rows as u16).flat_map(|row| (0..cols as u16).map(move |col| (row, col))) {
                let look = |terminal: &vt100::Parser| {
                    let cell = terminal.screen().cell(row, col).unwrap();
                    let text = Some(cell.contents().to_owned()).filter(|text| !text.trim().is_empty());
                    let ink = text.as_ref().map(|_| (cell.fgcolor(), cell.bold()));
                    (text, ink, cell.bgcolor())
                };
                assert_eq!(look(&terminal), look(&fresh), "frame {frame}, row {row}, column {col}");
            }
        }
        assert!(moved > 100, "{moved} frames moved rows");
    }

    /// TUI-003, TUI-019, TUI-027
    #[test]
    fn the_cursor_is_placed_again_after_a_character_of_unsure_width() {
        let mut screen = Screen::new(20, 1);
        screen.put(0, 0, 20, "✌️ done", TEXT);
        assert!(flush(&mut screen).contains("  \x1b[1;1H✌️\x1b[1;3H done"));
    }

    /// TUI-142
    #[test]
    fn a_link_that_wraps_has_one_id_and_is_closed() {
        let mut screen = Screen::new(10, 2);
        let mut line = Line::default();
        line.push_link("click", TEXT, Some("https://a.b/c".into()));
        screen.put_line(0, 0, 10, &line);
        screen.put_line(0, 1, 10, &line);
        let bytes = flush(&mut screen);
        assert_eq!(bytes.matches("\x1b]8;id=b1;https://a.b/c\x1b\\").count(), 1, "{bytes:?}");
        assert!(bytes.contains("\x1b]8;;\x1b\\"));
    }

    /// TUI-028
    #[test]
    fn tabs_are_drawn_as_spaces_inside_their_block() {
        let mut screen = Screen::new(20, 1);
        let mut line = Line::new("  ", TEXT);
        line.skip = 2;
        line.push("a\tb", TEXT);
        screen.put_line(1, 0, 20, &line);
        assert_eq!(screen.text(), "   a   b\n");
    }

    #[test]
    fn the_end_of_a_row_is_erased_when_it_gets_shorter() {
        let mut screen = Screen::new(20, 1);
        screen.put(0, 0, 20, "a long row", TEXT);
        flush(&mut screen);
        screen.clear();
        screen.put(0, 0, 20, "a", TEXT);
        assert!(flush(&mut screen).contains("\x1b[1;2H\x1b[0m\x1b[K"));
    }
}
