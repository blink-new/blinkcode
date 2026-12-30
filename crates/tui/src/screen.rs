//! The grid of cells and the bytes that turn the last frame into this one.

use std::{collections::HashMap, sync::Arc};

use crate::{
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
    fn symbol(&mut self, cluster: &str) -> Symbol {
        let mut chars = cluster.chars();
        if let (Some(only), None) = (chars.next(), chars.next()) {
            return Symbol(only as u32);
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

    fn link(&mut self, link: Option<&Arc<str>>) -> u16 {
        let Some(link) = link else { return 0 };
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
    shown_cursor: Option<(usize, usize)>,
    stale: bool,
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
            shown_cursor: None,
            stale: true,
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
            move_to(col, row, out);
            out.extend_from_slice(b"\x1b[?25h");
        }
        if abilities.whole_frames {
            out.extend_from_slice(b"\x1b[?2026l");
        }
        self.shown.copy_from_slice(&self.next);
        self.shown_cursor = self.cursor;
        self.stale = false;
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
                move_to(col, row, out);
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
                move_to(col, row, out);
            }
            out.extend_from_slice(symbol.as_bytes());
            col += width;
            pen.at = (!force).then_some((col, row));
        }
        if shown[end..].iter().any(|cell| *cell != BLANK) {
            if pen.at != Some((end, row)) {
                move_to(end, row, out);
            }
            if pen.style != Some(Style::default()) {
                out.extend_from_slice(b"\x1b[0m");
                pen.style = Some(Style::default());
            }
            out.extend_from_slice(b"\x1b[K");
            pen.at = None;
        }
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
    fn a_frame_without_a_change_writes_nothing() {
        let mut screen = Screen::new(20, 3);
        screen.put(0, 0, 20, "hello", TEXT);
        assert!(flush(&mut screen).contains("hello"));
        screen.clear();
        screen.put(0, 0, 20, "hello", TEXT);
        assert_eq!(flush(&mut screen), "");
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
