//! Text of the conversation that is marked with the mouse and copied as it was written: without
//! margins and bullets, and a sentence over three rows as one line.

use super::*;
use crate::input::{Mouse, MouseKind};

/// Two presses at one place this close together mean the word, and three mean the line.
const AGAIN_MS: u64 = 400;
/// At the edge of the conversation it moves on by a row this often.
const EDGE_MS: u64 = 40;

#[derive(Debug, Default)]
pub(super) struct Selecting {
    /// What is marked, both ends included, in the order it was marked.
    marked: Option<(Point, Point)>,
    /// Rows are other rows in a window of another width.
    width: usize,
    /// The button went down on the first, and the pointer is at the second now.
    held: Option<(Point, Mouse)>,
    /// It has moved since then, and began in this row of the screen.
    dragged_from: Option<usize>,
    /// When and where the button went down last, and how often in a row.
    pressed: Option<(u64, Mouse, usize)>,
    /// When the conversation moves on under a pointer that stays at its edge.
    moves_at: u64,
}

impl Places {
    fn is_on_conversation(&self, mouse: Mouse) -> bool {
        (self.transcript.0..self.transcript.0 + self.spots.len()).contains(&mouse.row)
    }

    /// The place in the conversation that is under the pointer, or the nearest one.
    fn point(&self, mouse: Mouse) -> Option<Point> {
        let last = self.spots.len().checked_sub(1)?;
        let row = mouse.row.saturating_sub(self.transcript.0);
        let col = match mouse.row {
            above if above < self.transcript.0 => 0,
            _ if row > last => usize::MAX - 1,
            _ => (mouse.col + self.spots[row.min(last)].col).saturating_sub(self.left),
        };
        Some(Point { col, ..self.spots[row.min(last)] })
    }
}

impl Selecting {
    /// Where the conversation has to go under a pointer that stays at its edge.
    fn at_edge(&self, places: &Places, is_scrolled: bool) -> Option<isize> {
        let ((_, mouse), began) = (self.held?, self.dragged_from?);
        let top = places.transcript.0;
        match mouse.row {
            // There is no row above the first one of the window to go to. Whoever begins in it
            // marks something there, and whoever comes to it wants to go on.
            row if row < top || row == top && began > top => Some(-1),
            row if row >= top + places.spots.len() && is_scrolled => Some(1),
            _ => None,
        }
    }

    /// What is marked, in the order of the text, now that it is known again what stands where.
    pub fn marked(&mut self, places: &Places, is_scrolled: bool) -> Option<(Point, Point)> {
        if self.width != places.width {
            *self = Self::default();
        }
        if self.at_edge(places, is_scrolled).is_some()
            && let Some((from, mouse)) = self.held
        {
            self.marked = places.point(mouse).map(|to| (from, to));
        }
        self.marked.map(|(from, to)| (from.min(to), from.max(to)))
    }

    /// False when nothing was marked.
    pub fn clear(&mut self) -> bool {
        (self.held, self.dragged_from) = (None, None);
        self.marked.take().is_some()
    }
}

impl App {
    /// The button goes down on the conversation. False when it is somewhere else.
    pub(super) fn press_on_text(&mut self, mouse: Mouse) -> bool {
        self.selecting.clear();
        let on_it = self.places.point(mouse).filter(|_| self.places.is_on_conversation(mouse));
        let Some(point) = on_it else { return false };
        let is_again = |(at, before, _): &(u64, Mouse, usize)| {
            *before == mouse && self.now.saturating_sub(*at) <= AGAIN_MS
        };
        let count = self.selecting.pressed.filter(is_again).map_or(1, |(_, _, count)| count % 3 + 1);
        self.selecting.pressed = Some((self.now, mouse, count));
        self.selecting.held = Some((point, mouse));
        self.selecting.width = self.places.width;
        self.selecting.marked = match count {
            1 => None,
            2 => self.transcript.word_at(point),
            _ => Some(self.transcript.line_at(point)),
        };
        true
    }

    /// The pointer moves with the button down.
    pub(super) fn drag_over_text(&mut self, mouse: Mouse) {
        let Some((from, before)) = self.selecting.held else { return };
        if (before.col, before.row) == (mouse.col, mouse.row) {
            return;
        }
        self.selecting.held = Some((from, mouse));
        self.selecting.dragged_from.get_or_insert(before.row);
        self.selecting.moves_at = self.now;
        if let Some(to) = self.places.point(mouse) {
            self.selecting.marked = Some((from, to));
        }
    }

    /// The button is let go: what is marked is copied, once. Without a mark it was a click.
    pub(super) fn let_go(&mut self) {
        let Some((point, _)) = self.selecting.held.take() else { return };
        if self.selecting.marked.is_some() {
            if !self.look.copies_by_key {
                self.copy_marked();
            }
        } else if let Some(address) = self.transcript.link_at(point) {
            self.effects.push(Effect::Open(address));
        } else if self.transcript.opens(point) && self.questions.is_empty() {
            self.transcript.toggle(point.item);
        }
    }

    /// Is there a block or a link that a click here would open?
    pub(super) fn can_open(&self, col: usize, row: usize) -> bool {
        let mouse = Mouse { kind: MouseKind::Move, col, row };
        let point = self.places.point(mouse).filter(|_| self.places.is_on_conversation(mouse));
        point.is_some_and(|point| self.transcript.opens(point) && self.questions.is_empty())
    }

    /// False when nothing is marked.
    pub(super) fn copy_marked(&mut self) -> bool {
        let Some((from, to)) = self.selecting.marked else { return false };
        let text = self.transcript.text_between(from.min(to), from.max(to));
        if !text.trim().is_empty() {
            self.effects.push(Effect::Copy { text, what: "the selection".to_owned() });
        }
        true
    }

    /// The pointer stays at an edge with the button down, so the text goes on under it.
    pub(super) fn go_on_selecting(&mut self) {
        let by = self.selecting.at_edge(&self.places, self.transcript.is_scrolled());
        if let Some(by) = by.filter(|_| self.now >= self.selecting.moves_at) {
            self.transcript.scroll(by);
            self.selecting.moves_at = self.now + EDGE_MS;
        }
    }

    pub(super) fn selecting_wakes_at(&self) -> Option<u64> {
        let at_edge = self.selecting.at_edge(&self.places, self.transcript.is_scrolled());
        at_edge.map(|_| self.selecting.moves_at.max(self.now + 1))
    }
}
