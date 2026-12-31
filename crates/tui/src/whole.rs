//! Rows that somebody has to see to their end before a yes counts, in as many pieces as the window
//! needs: the plan of an agent, or that of a swarm.

use crate::{
    areas::{Area, Hit},
    input::{Code, Key},
    style::{SOFT, TEXT, WARN},
    text::Line,
};

/// What stands beside the rows that are still to come.
const READ_ON: &str = "enter reads on";
const BACK: &str = "pgup";

#[derive(Debug, Default)]
pub struct Whole {
    scroll: usize,
    /// How far it can be scrolled, and by how much at once, in the last frame.
    most: usize,
    page: usize,
    /// Its last row is in the last frame that was drawn.
    end_in_frame: bool,
    is_read: bool,
}

impl Whole {
    /// The last frame is on the terminal. True when the end is there for the first time. What decides
    /// whether a key counts changes here, and never while a frame is drawn.
    pub fn shown(&mut self) -> bool {
        let is_new = self.is_end_new();
        self.is_read |= self.end_in_frame;
        is_new
    }

    pub fn is_end_new(&self) -> bool {
        self.end_in_frame && !self.is_read
    }

    /// Its last row is in the last frame that was drawn.
    pub fn end_is_in_frame(&self) -> bool {
        self.end_in_frame
    }

    /// Its last row has been on the terminal.
    pub fn is_read(&self) -> bool {
        self.is_read
    }

    /// The end is on the screen now.
    pub fn is_at_end(&self) -> bool {
        self.scroll >= self.most
    }

    pub fn scroll(&mut self, by: isize) {
        self.scroll = self.scroll.saturating_add_signed(by).min(self.most);
    }

    pub fn scroll_page(&mut self, forward: bool) {
        let page = self.page as isize;
        self.scroll(if forward { page } else { -page });
    }

    /// The next frame shows its end, however much room there is then.
    pub fn go_to_end(&mut self) {
        self.scroll = usize::MAX;
    }

    /// Back to the beginning of something that was seen to its end elsewhere.
    pub fn was_read(&mut self) {
        (self.scroll, self.is_read) = (0, true);
    }

    /// Put as many of the rows as there is room for behind those in `out`, and how many are hidden
    /// above and below them.
    pub fn rows(
        &mut self,
        all: Vec<Line>,
        room: usize,
        width: usize,
        out: &mut Vec<Line>,
        areas: &mut Vec<Area>,
    ) {
        let (count, room) = (all.len(), room.max(1));
        // In the smallest windows there is no room to say it.
        let signs = usize::from(count > room && room > 2);
        self.most = count.saturating_sub(room - signs);
        self.page = room.saturating_sub(2 * signs + 1).max(1);
        self.scroll = self.scroll.min(self.most);
        self.end_in_frame = self.scroll == self.most;
        let (above, below) = (self.scroll * signs, (self.most - self.scroll) * signs);
        let window = room - usize::from(above > 0) - usize::from(below > 0);
        let mut sign = |hidden: usize, place: &str, hint: &str, key: Code, out: &mut Vec<Line>| {
            let what = format!("⋯ {hidden} more {} {place}", if hidden == 1 { "row" } else { "rows" });
            let hit = Hit::Key(Key::new(key));
            areas.push(Area::new(out.len(), width.saturating_sub(hint.len())..width, hit));
            out.push(with_hint(Line::new(&what, WARN), hint, width));
        };
        if above > 0 {
            sign(above, "above", BACK, Code::PageUp, out);
        }
        out.extend(all.into_iter().skip(self.scroll).take(window));
        if below > 0 {
            sign(count - self.scroll - window, "below", READ_ON, Code::PageDown, out);
        }
    }
}

/// `hint` at the right edge, when there is room.
pub fn with_hint(mut line: Line, hint: &str, width: usize) -> Line {
    let spare = width.saturating_sub(line.width() + hint.len());
    if spare > 2 {
        line.push(&" ".repeat(spare), TEXT);
        line.push(hint, SOFT);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_comes_by_before_it_counts_as_read() {
        for (count, room) in [(1, 5), (5, 5), (6, 5), (400, 5), (400, 40), (9, 1), (9, 2)] {
            let all: Vec<Line> = (0..count).map(|n| Line::new(&format!("row {n}."), TEXT)).collect();
            let mut whole = Whole::default();
            let mut seen = String::new();
            for _ in 0..500 {
                let (mut out, mut areas) = (Vec::new(), Vec::new());
                whole.rows(all.clone(), room, 40, &mut out, &mut areas);
                whole.shown();
                assert!(out.len() <= room, "{} rows of {room}", out.len());
                assert!(areas.iter().all(|area| out[area.row].text.contains("more")));
                seen.extend(out.iter().map(|line| format!("{}\n", line.text)));
                if whole.is_read() {
                    break;
                }
                whole.scroll_page(true);
            }
            assert!(
                whole.is_read() && (0..count).all(|n| seen.contains(&format!("row {n}."))),
                "{count} in {room}"
            );
        }
    }
}
