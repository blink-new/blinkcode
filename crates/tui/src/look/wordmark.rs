//! BLINK CODE in large letters, each cell a space on its own color: from white to Blink's blue, and on a light
//! ground from almost black. At the start the letters light up from left to right, once.

use crate::{
    style::{Paper, TEXT},
    text::Line,
};

/// `#` is a letter. Edges lie between cells, so no font and no space between two rows can tear it.
const ROWS: [&str; 5] = [
    "######...##......##..##...##..##..##.......######...#####...######...######",
    "##...##..##......##..###..##..##.##.......##.......##...##..##...##..##....",
    "######...##......##..##.#.##..####........##.......##...##..##...##..####..",
    "##...##..##......##..##..###..##.##.......##.......##...##..##...##..##....",
    "######...######..##..##...##..##..##.......######...#####...######...######",
];
pub const WIDTH: usize = ROWS[0].len();
pub const HEIGHT: usize = ROWS.len();

/// All of the movement, in milliseconds.
pub const MOVES_MS: u64 = 1_250;
/// Between two of its pictures.
pub const FRAME_MS: u64 = 40;

/// `since` it began to move, or `None` when it stands still.
pub fn rows(since: Option<u64>) -> [Line; HEIGHT] {
    let since = since.filter(|ms| *ms < MOVES_MS).map(|ms| ms as f32 / 1_000.0);
    std::array::from_fn(|row| {
        let mut line = Line::default();
        for (col, cell) in ROWS[row].chars().enumerate() {
            line.push(" ", if cell == '#' { TEXT.on(paper(col, row, since)) } else { TEXT });
        }
        line
    })
}

fn paper(col: usize, row: usize, since: Option<f32>) -> Paper {
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (last, row_part) = ((WIDTH - 1) as f32, row as f32 / (HEIGHT - 1) as f32);
    let at = byte(col as f32 / last * 0.85 + row_part * 0.15);
    let Some(time) = since else { return Paper::Name { at, lit: 255, hot: 0 } };
    // Each cell has its turn, a little later in a lower row.
    let place = col as f32 + row as f32 * 1.6;
    let lit = ((time - 0.06 - place / WIDTH as f32 * 0.42) / 0.10).clamp(0.0, 1.0);
    let bell = |x: f32| (-x * x).exp();
    let edge = if lit > 0.0 && lit < 1.0 { 0.8 * bell((lit - 0.55) / 0.35) } else { 0.0 };
    // When all of them are lit, one gleam runs through.
    let gleam = if time > 0.72 {
        let middle = (time - 0.72) / 0.5 * (WIDTH as f32 + 16.0) - 8.0;
        0.85 * bell((place - middle) / 3.2)
    } else {
        0.0
    };
    Paper::Name { at, lit: byte(lit), hot: byte(1.0 - (1.0 - edge) * (1.0 - gleam)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_begins_dark_and_ends_as_it_stands() {
        let cells = |since| -> Vec<Paper> {
            rows(since).iter().flat_map(|line| line.runs.iter().map(|run| run.style.paper)).collect()
        };
        assert!(ROWS.iter().all(|row| row.len() == WIDTH), "{WIDTH}");
        let is_dark = |paper: &Paper| matches!(paper, Paper::None | Paper::Name { lit: 0, hot: 0, .. });
        assert!(cells(Some(0)).iter().all(is_dark));
        let half = cells(Some(300));
        assert!(
            half.iter().any(|paper| matches!(paper, Paper::Name { lit: 255, .. }))
                && half.iter().any(is_dark)
        );
        assert_eq!(cells(Some(MOVES_MS)), cells(None));
        assert!(rows(None).iter().all(|line| line.text == " ".repeat(WIDTH)), "nothing but spaces");
    }
}
