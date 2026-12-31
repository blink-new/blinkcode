//! A session in the terminal's own scrollback. What is done is printed once, like the output of
//! any program, and belongs to the terminal from then on. Below it stands a small part that is
//! drawn again and again: what is still being written, the prompt and the line under it.

use std::time::{Duration, Instant};

use crate::{
    app::App,
    screen::{Abilities, Screen},
    theme::Theme,
};

/// Where the changing part stands in the terminal.
#[derive(Debug)]
pub struct Inline {
    /// Its first row in the terminal. `None` until it was drawn, or the terminal said where the cursor is.
    top: Option<usize>,
    /// The first row of the screen that belongs to it.
    first: usize,
    /// The size it was drawn for.
    size: (usize, usize),
    /// The terminal was asked where the cursor is, at the start or because the window has another size.
    asked: Option<Instant>,
}

/// Where is the cursor?
pub const QUESTION: &[u8] = b"\x1b[6n";

impl Inline {
    /// The terminal is asked now where it begins.
    pub fn begin() -> Self {
        Self { top: None, first: 0, size: (0, 0), asked: Some(Instant::now()) }
    }

    /// The first row of the part that changes.
    pub fn first(&self) -> usize {
        self.first
    }

    /// The terminal said where the cursor is. Only for an answer that is still waited for: after the next
    /// frame the cursor stands somewhere else.
    pub fn cursor(&mut self, row: usize, screen: &Screen) {
        if self.asked.take().is_none() {
            return;
        }
        self.top = Some(match self.top {
            // The cursor is in the changing part, so it says where that has moved to.
            Some(_) => {
                let before = screen.cursor_shown().map_or(0, |at| at.saturating_sub(self.first));
                row.saturating_sub(before + screen.wraps_above_cursor(self.first, self.size.0))
            }
            None => row,
        });
    }

    /// The window has another size now, and with it the text may have moved. When true the terminal has to
    /// be asked where to.
    pub fn has_new_size(&mut self, size: (usize, usize)) -> bool {
        let before = std::mem::replace(&mut self.size, size);
        let is_new = before != size && before != (0, 0);
        if is_new {
            self.asked = Some(Instant::now());
        }
        is_new
    }

    pub fn is_waiting(&self, patience: Duration) -> bool {
        self.asked.is_some_and(|asked| asked.elapsed() < patience)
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
        let is_moved = self.asked.take().is_some();
        let done = app.settled(cols, false);
        app.draw(screen);
        // A blank row stands between the two, and one row of what is done stays in view.
        let first = screen.first_used().saturating_sub(1).clamp(1.min(rows - 1), rows - 1);
        if done.is_none() && first == self.first && !screen.is_stale() && !is_moved {
            let before = out.len();
            screen.keep_above(first);
            screen.flush(theme, abilities, out);
            if out.len() > before {
                self.park(screen, out);
            }
            return;
        }
        let top = self.top.unwrap_or(rows - 1).min(rows - 1);
        out.extend_from_slice(if abilities.whole_frames { b"\x1b[?2026h\x1b[?25l" } else { b"\x1b[?25l" });
        let printed = begin(top, done, theme, abilities, out);
        screen.print(first, theme, abilities, out);
        let top = (top + printed).min(first);
        (self.top, self.first) = (Some(top), first);
        screen.top = top as isize - first as isize;
        screen.place_cursor(out);
        self.park(screen, out);
        if abilities.whole_frames {
            out.extend_from_slice(b"\x1b[?2026l");
        }
    }

    /// A hidden cursor stands in the first row, or it couldn't say later where that has moved to.
    fn park(&self, screen: &Screen, out: &mut Vec<u8>) {
        if screen.cursor_shown().is_none() {
            screen.return_cursor(self.first, out);
        }
    }

    /// The end: everything is done, and the shell goes on below.
    pub fn end(&self, app: &mut App, screen: &Screen, theme: &Theme, abilities: Abilities) -> Vec<u8> {
        let mut out = Vec::new();
        let top = self.top.unwrap_or(screen.rows() - 1).min(screen.rows() - 1);
        begin(top, app.settled(screen.cols(), true), theme, abilities, &mut out);
        out
    }

    /// Take the changing part away, and leave the cursor where it began.
    pub fn clear(&self, screen: &Screen) -> Vec<u8> {
        let top = self.top.unwrap_or(screen.rows() - 1).min(screen.rows() - 1);
        format!("\x1b[{};1H\x1b[0m\x1b[J", top + 1).into_bytes()
    }
}

/// Clear the changing part and print what is done in its place. Gives the rows that took.
fn begin(top: usize, done: Option<Screen>, theme: &Theme, abilities: Abilities, out: &mut Vec<u8>) -> usize {
    out.extend_from_slice(format!("\x1b[{};1H\x1b[0m\x1b[J", top + 1).as_bytes());
    let Some(mut done) = done else { return 0 };
    done.print(0, theme, abilities, out);
    out.extend_from_slice(b"\r\n");
    done.rows()
}
