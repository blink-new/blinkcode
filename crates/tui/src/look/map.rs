//! The context window as a block of cells. Each is the same share of it, and they are filled in the order in which
//! the model reads.

use std::ops::Range;

use crate::{
    areas::{Area, Hit},
    style::{FAINT, Ink, Paper, SOFT, Style, TEXT, Tint},
    text::Line,
    theme::Depth,
};

/// How a cell is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cells {
    /// A square of two columns, with a gap of one: two of them are three rows high.
    Large,
    /// The same at half the size, each in a row of its own.
    Small,
    /// Of signs that every terminal has.
    Basic,
    /// Where there are no colors a letter says what it is.
    Letters,
}

impl Cells {
    /// The small ones, as this terminal can show them.
    pub fn small(depth: Depth) -> Self {
        match depth {
            Depth::None => Self::Letters,
            Depth::Sixteen => Self::Basic,
            Depth::Many | Depth::True => Self::Small,
        }
    }
}

/// What a cell stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Filled(Tint),
    Free,
    /// Where the older part is summarized, so that the conversation never comes here.
    Kept,
}

#[derive(Debug, Clone, Copy)]
pub struct Map {
    pub cells: Cells,
    pub cols: usize,
    pub rows: usize,
}

impl Map {
    pub fn width(&self) -> usize {
        let each = if self.cells == Cells::Large { 3 } else { 2 };
        (self.cols * each).saturating_sub(1)
    }

    pub fn height(&self) -> usize {
        if self.cells == Cells::Large { (self.rows * 3).saturating_sub(1).div_ceil(2) } else { self.rows }
    }

    /// The rows of the map, and what a click on each part of them marks. `marked` lights up.
    pub fn draw(&self, parts: &[(Part, u64)], marked: Option<Tint>) -> (Vec<Line>, Vec<Area>) {
        let all = shared_out(parts, self.cols * self.rows);
        let cell = |col: usize, row: Option<usize>| all.get(row? * self.cols + col).copied();
        let (mut lines, mut areas) = (Vec::new(), Vec::new());
        for row in 0..self.height() {
            let (above, below) = self.cells_in(row);
            let (mut line, mut last): (Line, Option<(Tint, Range<usize>)>) = (Line::default(), None);
            for col in 0..self.cols {
                let halves = (cell(col, above), cell(col, below));
                let Some(part) = halves.0.or(halves.1) else { continue };
                line.push(if col > 0 { " " } else { "" }, TEXT);
                let from = line.width();
                let (sign, style) = self.cells.sign(part, (halves.0.is_some(), halves.1.is_some()), marked);
                line.push(sign, style);
                let Part::Filled(tint) = part else { continue };
                match &mut last {
                    Some((before, cols)) if *before == tint => cols.end = line.width(),
                    _ => areas.extend(last.replace((tint, from..line.width())).map(|last| area(row, last))),
                }
            }
            areas.extend(last.map(|last| area(row, last)));
            lines.push(line);
        }
        (lines, areas)
    }

    /// The rows of cells in the upper and the lower half of a row of the window.
    fn cells_in(&self, row: usize) -> (Option<usize>, Option<usize>) {
        if self.cells != Cells::Large {
            return (Some(row), Some(row));
        }
        let of_half = |half: usize| (half % 3 != 2 && half / 3 < self.rows).then_some(half / 3);
        (of_half(row * 2), of_half(row * 2 + 1))
    }
}

fn area(row: usize, (tint, cols): (Tint, Range<usize>)) -> Area {
    Area::new(row, cols, Hit::Choice(tint as usize + 1))
}

impl Cells {
    fn sign(
        self,
        part: Part,
        (is_above, is_below): (bool, bool),
        marked: Option<Tint>,
    ) -> (&'static str, Style) {
        let style = style(part, marked);
        let sign = match (self, part, is_above && is_below, is_above) {
            (Self::Large, Part::Kept, true, _) => "▀▄",
            (Self::Large, Part::Kept, false, true) => " ▀",
            (Self::Large, Part::Kept, false, false) => "▄ ",
            (Self::Large, _, true, _) => "██",
            (Self::Large, _, false, true) => "▀▀",
            (Self::Large, _, false, false) => "▄▄",
            (Self::Small, Part::Kept, ..) => "▖",
            (Self::Small, ..) => "▄",
            (Self::Basic | Self::Letters, Part::Kept, ..) => "/",
            (Self::Basic | Self::Letters, Part::Free, ..) => "·",
            (Self::Basic, Part::Filled(tint), ..) if marked == Some(tint) => "█",
            (Self::Basic, Part::Filled(_), ..) => "▄",
            (Self::Letters, Part::Filled(tint), ..) => letter(tint),
        };
        if self == Self::Letters && matches!(part, Part::Filled(tint) if marked == Some(tint)) {
            return (sign, style.on(Paper::Chosen));
        }
        (sign, style)
    }

    /// The same beside a name, in the middle of the row: always two columns.
    pub fn swatch(self, part: Part) -> Line {
        let (sign, style) = match (self, part) {
            (Self::Basic | Self::Letters, Part::Free | Part::Kept) | (Self::Letters, _) => {
                self.sign(part, (true, true), None)
            }
            (_, Part::Kept) => ("□", SOFT),
            _ => ("■", style(part, None)),
        };
        let mut line = Line::new(sign, style);
        line.push(" ", TEXT);
        line
    }
}

fn style(part: Part, marked: Option<Tint>) -> Style {
    match part {
        Part::Filled(tint) => {
            Style::ink(Ink::Filled { tint, is_quiet: marked.is_some_and(|marked| marked != tint) })
        }
        Part::Free => Style::ink(Ink::Unfilled),
        Part::Kept => FAINT,
    }
}

fn letter(tint: Tint) -> &'static str {
    match tint {
        Tint::Program => "B",
        Tint::Tools => "T",
        Tint::Servers => "M",
        Tint::Instructions => "I",
        Tint::Skills => "S",
        Tint::Conversation => "C",
        Tint::Results => "R",
        Tint::Pictures => "P",
    }
}

/// What each cell stands for. Whatever is there has one, and what is left over is free.
fn shared_out(parts: &[(Part, u64)], cells: usize) -> Vec<Part> {
    let all: u64 = parts.iter().map(|(_, tokens)| tokens).sum();
    let share = |tokens: u64| (tokens as f64 * cells as f64 / all.max(1) as f64).round() as usize;
    let mut counts: Vec<usize> =
        parts.iter().map(|(_, tokens)| if *tokens > 0 { share(*tokens).max(1) } else { 0 }).collect();
    let is_free = |at: &usize| parts[*at].0 == Part::Free;
    let sum = |counts: &[usize]| counts.iter().sum::<usize>();
    // What was rounded up is taken from where nobody sees it: the free room, and then the largest.
    while sum(&counts) > cells {
        let free = (0..counts.len()).find(|at| is_free(at) && counts[*at] > 1);
        let largest = (0..counts.len()).max_by_key(|at| counts[*at]);
        let Some(at) = free.or(largest).filter(|at| counts[*at] > 0) else { break };
        counts[at] -= 1;
    }
    if let Some(free) = (0..counts.len()).find(is_free) {
        counts[free] += cells - sum(&counts).min(cells);
    }
    parts.iter().zip(counts).flat_map(|((part, _), count)| std::iter::repeat_n(*part, count)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(tokens: [u64; 10], cells: usize) -> [usize; 10] {
        let kinds = Tint::ALL.map(Part::Filled);
        let parts: Vec<Part> = kinds.into_iter().chain([Part::Free, Part::Kept]).collect();
        let whole: Vec<(Part, u64)> = parts.iter().copied().zip(tokens).collect();
        let all = shared_out(&whole, cells);
        assert_eq!(all.len(), cells, "{tokens:?}");
        let order = all.iter().map(|part| parts.iter().position(|other| other == part));
        assert!(order.is_sorted(), "in the order in which the model reads");
        std::array::from_fn(|at| all.iter().filter(|part| **part == parts[at]).count())
    }

    /// Each cell is the same share of the window, and what is there at all has one.
    #[test]
    fn a_little_has_a_cell_and_much_has_many() {
        let even = counted([10, 10, 0, 20, 0, 40, 20, 0, 80, 20], 200);
        assert_eq!(even, [10, 10, 0, 20, 0, 40, 20, 0, 80, 20]);
        let little = counted([1, 1, 1, 1, 1, 1, 1, 1, 900_000, 100_000], 200);
        assert_eq!(little, [1, 1, 1, 1, 1, 1, 1, 1, 172, 20]);
        // Full to the brim: nothing is free, and everybody still has one.
        let full = counted([1, 1, 1, 1, 1, 1, 999_000, 1, 0, 0], 60);
        assert_eq!(full, [1, 1, 1, 1, 1, 1, 53, 1, 0, 0]);
        // More kinds than cells, and nothing at all.
        assert_eq!(counted([5; 10], 4).iter().sum::<usize>(), 4);
        assert_eq!(counted([0; 10], 30)[8], 30);
    }

    /// Every row is as wide as the map, and a click on a cell means what the cell is made of.
    #[test]
    fn a_cell_is_drawn_where_it_can_be_clicked() {
        let parts = [
            (Part::Filled(Tint::Program), 3),
            (Part::Filled(Tint::Results), 3),
            (Part::Free, 3),
            (Part::Kept, 3),
        ];
        for cells in [Cells::Large, Cells::Small, Cells::Basic, Cells::Letters] {
            let map = Map { cells, cols: 4, rows: 3 };
            let (rows, areas) = map.draw(&parts, Some(Tint::Results));
            assert_eq!(rows.len(), map.height());
            assert!(rows.iter().all(|row| row.width() == map.width()), "{cells:?}");
            let hit = |row: usize, col: usize| areas.iter().find(|area| area.covers(col, row));
            let choice = |tint: Tint| Hit::Choice(tint as usize + 1);
            assert_eq!(hit(0, 0).map(|area| &area.hit), Some(&choice(Tint::Program)));
            let last = map.width() - 1;
            assert_eq!(hit(0, last).map(|area| &area.hit), Some(&choice(Tint::Results)));
            assert_eq!(hit(map.height() - 1, last), None);
        }
    }
}
