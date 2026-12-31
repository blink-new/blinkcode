//! A session in the terminal's own scrollback. What is done is printed once, like the output of
//! any program, and belongs to the terminal from then on. Below it stands a small part that is
//! drawn again and again: what is still being written, the prompt and the line under it.

use std::time::Instant;

use crate::{
    app::App,
    screen::{Abilities, Screen},
    theme::Theme,
};

/// Where the changing part stands in the terminal.
#[derive(Debug, Default)]
pub struct Inline {
    /// Its first row in the terminal. `None` until the terminal said where the cursor is.
    top: Option<usize>,
    /// The first row of the screen that belongs to it.
    first: usize,
    /// The size it was drawn for.
    size: (usize, usize),
    /// The terminal was asked where the cursor is, because the window has another size.
    asked: Option<Instant>,
}

/// Where is the cursor?
pub const QUESTION: &[u8] = b"\x1b[6n";
/// So long an answer may take.
const PATIENCE_MS: u128 = 100;

impl Inline {
    /// The first row of the part that changes.
    pub fn first(&self) -> usize {
        self.first
    }

    /// The terminal said where the cursor is.
    pub fn cursor(&mut self, row: usize, screen: &Screen) {
        self.top = Some(match self.asked.take() {
            // The cursor is in the changing part, so it says where that has moved to.
            Some(_) => {
                let before = screen.cursor_shown().map_or(0, |at| at.saturating_sub(self.first));
                row.saturating_sub(before + screen.wraps_above_cursor(self.first, self.size.0))
            }
            None => row,
        });
    }

    /// The window has another size now, and with it the text may have moved. True while it isn't
    /// known where to.
    pub fn is_waiting(&mut self, size: (usize, usize), codes: &mut Vec<u8>) -> bool {
        if self.size != size && self.size != (0, 0) && self.asked.is_none() {
            codes.extend_from_slice(QUESTION);
            self.asked = Some(Instant::now());
        }
        self.size = size;
        self.asked.is_some_and(|asked| asked.elapsed().as_millis() < PATIENCE_MS)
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
            return screen.flush(theme, abilities, out);
        }
        let top = self.top.unwrap_or(rows - 1).min(rows - 1);
        out.extend_from_slice(if abilities.whole_frames { b"\x1b[?2026h\x1b[?25l" } else { b"\x1b[?25l" });
        let printed = begin(top, done, theme, abilities, out);
        screen.print(first, theme, abilities, out);
        let top = (top + printed).min(first);
        (self.top, self.first) = (Some(top), first);
        screen.top = top as isize - first as isize;
        screen.place_cursor(out);
        if abilities.whole_frames {
            out.extend_from_slice(b"\x1b[?2026l");
        }
    }

    /// The end: everything is done, and the shell goes on below.
    pub fn end(&self, app: &mut App, screen: &Screen, theme: &Theme, abilities: Abilities) -> Vec<u8> {
        let mut out = Vec::new();
        let top = self.top.unwrap_or(screen.rows() - 1).min(screen.rows() - 1);
        begin(top, app.settled(screen.cols(), true), theme, abilities, &mut out);
        out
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
