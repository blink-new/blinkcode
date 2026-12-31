//! The sign of Blink Code in large: a B whose upper window is an eye that looks at the work, and whose lower
//! one is a smile. A table of cells, so that it can be drawn anew without touching anything else.

use crate::{
    style::{Ink, Paper, Style, TEXT},
    text::Line,
};

/// One look of the B: its rows, and in which cells the light in the eye stands, as row and columns.
struct Drawing {
    rows: [&'static str; ROWS],
    light: &'static [(usize, std::ops::Range<usize>)],
}

const ROWS: usize = 6;
/// Cells from one side to the other.
pub const WIDTH: usize = 12;

const OPEN: Drawing = Drawing {
    rows: ["███████████ ", "███  ▄▄ ███ ", "███▄▄▀▀▄██▀ ", "███▀████▀█▄▄", "███▄    ▄███", "████████████"],
    light: &[(1, 5..7), (2, 5..7)],
};

/// The eye is half closed.
const HALF: Drawing = Drawing {
    rows: ["███████████ ", "███▄▄▄▄▄███ ", "███▄▄▀▀▄██▀ ", "███▀████▀█▄▄", "███▄    ▄███", "████████████"],
    light: &[(2, 5..7)],
};

const CLOSED: Drawing = Drawing {
    rows: ["███████████ ", "███████████ ", "███▄▄▄▄▄██▀ ", "███▀████▀█▄▄", "███▄    ▄███", "████████████"],
    light: &[],
};

/// It blinks once when it arrives: how long each look stays, in milliseconds since the start.
const BLINK: [(u64, &Drawing); 4] = [(160, &OPEN), (230, &HALF), (300, &CLOSED), (395, &HALF)];

/// When it looks different next, `ms` after the start.
pub fn next_look(ms: u64) -> Option<u64> {
    BLINK.iter().map(|(until, _)| *until).find(|until| ms < *until)
}

/// How the small face looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Waiting,
    /// Its eyes narrow.
    Working,
    /// They are wide open.
    Asking,
    /// It winks: the work is done.
    Content,
    Sorry,
}

/// The face at the top of the window, in two rows.
pub fn small(face: Face) -> [Line; 2] {
    let (left, right) = match face {
        Face::Waiting | Face::Sorry => ("▗", "▖"),
        Face::Working => ("▂", "▂"),
        Face::Asking => ("▄", "▄"),
        Face::Content => ("▗", "▂"),
    };
    let mouth = if face == Face::Sorry { "██▆█▙" } else { "█▆▄▆▙" };
    let (blue, eye) = (Style::ink(Ink::Brand), TEXT.on(Paper::Brand));
    let mut top = Line::default();
    for (cell, style) in [("█", blue), (left, eye), ("█", blue), (right, eye), ("▛", blue)] {
        top.push(cell, style);
    }
    [top, Line::new(mouth, blue)]
}

/// The B as it looks `ms` after the start, or without a time as it stays.
pub fn mark(ms: Option<u64>) -> Vec<Line> {
    let now = ms.and_then(|ms| BLINK.iter().find(|(until, _)| ms < *until)).map_or(&OPEN, |(_, look)| look);
    now.rows.iter().enumerate().map(|(row, cells)| draw(now, row, cells)).collect()
}

fn draw(look: &Drawing, row: usize, cells: &str) -> Line {
    let blue = Style::ink(Ink::Brand);
    let mut line = Line::default();
    for (col, cell) in cells.chars().enumerate() {
        let is_light = look.light.iter().any(|(at, cols)| *at == row && cols.contains(&col));
        // The lower half of a light cell on the row of the lid is the B again.
        let style = match (is_light, cell) {
            (true, '▀') => TEXT.on(Paper::Brand),
            (true, _) => TEXT,
            _ => blue,
        };
        line.push(cell.encode_utf8(&mut [0; 4]), style);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each can be told from the others when nothing moves, and without colors.
    #[test]
    fn the_small_face_has_five_looks() {
        let looks = [Face::Waiting, Face::Working, Face::Asking, Face::Content, Face::Sorry]
            .map(|face| small(face).map(|row| row.text).join("\n"));
        insta::assert_snapshot!(looks.join("\n\n"));
        assert!((0..looks.len()).all(|at| !looks[..at].contains(&looks[at])));
    }

    #[test]
    fn the_eye_closes_once_and_is_open_again() {
        let text = |ms| mark(ms).iter().map(|row| format!("{}\n", row.text.trim_end())).collect::<String>();
        let looks = [None, Some(0), Some(200), Some(260), Some(350), Some(400)].map(text);
        assert_eq!((&looks[0], &looks[1]), (&looks[5], &looks[5]));
        assert!(looks[2] != looks[0] && looks[3] != looks[2] && looks[4] == looks[2]);
        insta::assert_snapshot!(format!("{}\n{}\n{}", looks[0], looks[2], looks[3]));
        assert!(mark(None).iter().all(|row| row.width() == WIDTH));
    }
}
