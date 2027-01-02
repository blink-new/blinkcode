//! A session in the terminal's own scrollback. What is done is printed once, like the output of
//! any program, and belongs to the terminal from then on. Below it stands a small part that is
//! drawn again and again: what is still being written, the prompt and the line under it.

use std::time::{Duration, Instant};

use crate::{
    app::App,
    screen::{Abilities, Screen},
    theme::Theme,
};

/// The changing part in the terminal.
#[derive(Debug)]
pub struct Inline {
    top: Top,
    /// The first row of the screen that belongs to it.
    first: usize,
    /// The size it was drawn for.
    size: (usize, usize),
    /// The terminal was asked where the cursor is, and nothing was drawn since.
    asked: Option<Instant>,
}

/// Where the changing part begins.
#[derive(Debug, Clone, Copy)]
enum Top {
    /// In this row of the terminal.
    At(usize),
    /// So many rows above the cursor. In which row that is nobody has said, only that none before `at_least` is it.
    AboveCursor { rows: usize, at_least: usize },
}

/// Everything from the cursor on.
const CLEAR: &[u8] = b"\x1b[0m\x1b[J";
/// Where is the cursor?
pub const QUESTION: &[u8] = b"\x1b[6n";

impl Inline {
    /// It begins where the cursor is. The terminal is asked now where that is.
    pub fn begin() -> Self {
        let top = Top::AboveCursor { rows: 0, at_least: 0 };
        Self { top, first: 0, size: (0, 0), asked: Some(Instant::now()) }
    }

    /// The terminal said where the cursor is. Only for an answer that is still waited for: after the next
    /// frame the cursor stands somewhere else.
    pub fn cursor(&mut self, row: usize, screen: &mut Screen) {
        if let (Some(_), Top::AboveCursor { rows, .. }) = (self.asked.take(), self.top) {
            self.stands_at(row.saturating_sub(rows), screen);
        }
    }

    fn stands_at(&mut self, top: usize, screen: &mut Screen) {
        self.top = Top::At(top);
        screen.top = top as isize - self.first as isize;
    }

    /// The window has another size now, and with it the text may have moved. When true the terminal has to
    /// be asked where to.
    pub fn has_new_size(&mut self, size: (usize, usize), screen: &Screen) -> bool {
        let before = std::mem::replace(&mut self.size, size);
        let is_new = before != size && before != (0, 0);
        if is_new {
            // The cursor is in the changing part and moves with it.
            let rows = screen.cursor_shown().map_or(0, |at| at.saturating_sub(self.first));
            let rows = rows + screen.wraps_above_cursor(self.first, size.0);
            self.top = Top::AboveCursor { rows, at_least: 0 };
            self.asked = Some(Instant::now());
        }
        is_new
    }

    pub fn is_waiting(&self, patience: Duration) -> bool {
        self.asked.is_some_and(|asked| asked.elapsed() < patience)
    }

    /// Nobody has said yet where it stands. True when that is to be asked behind this frame.
    pub fn asks_again(&mut self) -> bool {
        let is_unknown = matches!(self.top, Top::AboveCursor { .. });
        self.asked = is_unknown.then(Instant::now);
        is_unknown
    }

    /// One frame: what is done now goes above, and the rest is drawn below it.
    pub fn draw(
        &mut self,
        app: &mut App,
        screen: &mut Screen,
        theme: &Theme,
        abilities: Abilities,
        out: &mut Vec<u8>,
    ) {
        let (cols, rows) = (screen.cols(), screen.rows());
        self.asked = None;
        let done = app.settled(cols, false);
        app.draw(screen);
        // A blank row stands between the two, and one row of what is done stays in view.
        let first = screen.first_used().saturating_sub(1).clamp(1.min(rows - 1), rows - 1);
        let is_known = matches!(self.top, Top::At(_));
        if done.is_none() && first == self.first && !screen.is_stale() && is_known {
            let before = out.len();
            screen.keep_above(first);
            screen.flush(theme, abilities, out);
            // A hidden cursor stands in the first row, or it couldn't say later where that has moved to.
            if out.len() > before && screen.cursor_shown().is_none() {
                screen.return_cursor(first, out);
            }
            return;
        }
        out.extend_from_slice(if abilities.whole_frames { b"\x1b[?2026h\x1b[?25l" } else { b"\x1b[?25l" });
        let printed = self.replace(done, rows, theme, abilities, out);
        screen.print(first, true, theme, abilities, out);
        screen.place_cursor(first, out);
        self.first = first;
        let (Top::At(top) | Top::AboveCursor { at_least: top, .. }) = self.top;
        let top = (top + printed).min(first);
        if is_known || top == first {
            self.stands_at(top, screen);
        } else {
            let rows = screen.cursor_shown().map_or(0, |at| at.saturating_sub(first));
            self.top = Top::AboveCursor { rows, at_least: top };
        }
        if abilities.whole_frames {
            out.extend_from_slice(b"\x1b[?2026l");
        }
    }

    /// The end: everything is done, and the shell goes on below.
    pub fn end(&self, app: &mut App, screen: &Screen, theme: &Theme, abilities: Abilities) -> Vec<u8> {
        let mut out = Vec::new();
        self.replace(app.settled(screen.cols(), true), screen.rows(), theme, abilities, &mut out);
        out.extend_from_slice(CLEAR);
        out
    }

    /// Take the changing part away, and leave the cursor where it began.
    pub fn clear(&self, screen: &Screen) -> Vec<u8> {
        let mut out = Vec::new();
        self.go_to_top(screen.rows(), &mut out);
        out.extend_from_slice(CLEAR);
        out
    }

    fn go_to_top(&self, rows: usize, out: &mut Vec<u8>) {
        let place = match self.top {
            Top::At(top) => format!("\x1b[{};1H", top.min(rows - 1) + 1),
            Top::AboveCursor { rows: 0, .. } => "\r".to_owned(),
            Top::AboveCursor { rows, .. } => format!("\r\x1b[{rows}A"),
        };
        out.extend_from_slice(place.as_bytes());
    }

    /// Print what is done in the place of the changing part. Gives the rows that took.
    fn replace(
        &self,
        done: Option<Screen>,
        rows: usize,
        theme: &Theme,
        abilities: Abilities,
        out: &mut Vec<u8>,
    ) -> usize {
        self.go_to_top(rows, out);
        let Some(mut done) = done else { return 0 };
        done.print(0, false, theme, abilities, out);
        out.extend_from_slice(b"\r\n");
        done.rows()
    }
}
