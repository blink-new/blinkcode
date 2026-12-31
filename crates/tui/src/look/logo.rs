//! The B of Blink, as it is on blink.new: two bows, round at the right as far as whole cells can be round.

use crate::{
    style::{Ink, Paper, Style},
    text::Line,
};

/// `#` is the letter. All its edges lie between cells, and a cell is a space on a ground, so there is nothing
/// that a font or the space between two rows could tear apart.
const ROWS: [&str; 7] = [
    "##########..",
    "###....####.",
    "###....####.",
    "##########..",
    "###.....####",
    "###.....####",
    "###########.",
];
/// Cells from one side to the other.
pub const WIDTH: usize = 12;
pub const HEIGHT: usize = ROWS.len();

pub fn rows() -> [Line; HEIGHT] {
    let letter = Style::ink(Ink::Tag).on(Paper::Logo);
    ROWS.map(|row| {
        let mut line = Line::default();
        row.chars().for_each(|cell| line.push(" ", if cell == '#' { letter } else { Style::default() }));
        line
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_drawn_with_spaces_alone() {
        for (line, row) in rows().iter().zip(ROWS) {
            assert_eq!(line.text, " ".repeat(WIDTH));
            for (col, cell) in row.chars().enumerate() {
                let run = line.runs.iter().find(|run| col < run.end).unwrap();
                assert_eq!(run.style.paper == Paper::Logo, cell == '#', "{row} at {col}");
            }
        }
    }
}
