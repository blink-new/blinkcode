//! The sign of Blink Code: a B whose upper window holds two eyes, and whose lower one is a mouth. Tables of
//! cells, so that it can be drawn anew without touching anything else.

use crate::{
    style::{Ink, Paper, Style},
    text::Line,
};

const ROWS: usize = 6;
/// Cells from one side of the large sign to the other.
pub const WIDTH: usize = 12;

const OPEN: [&str; ROWS] =
    ["███████████ ", "███▛▀██▀▜██ ", "███▙▄██▄▟█▀ ", "███▀████▀█▄▄", "███▄    ▄███", "████████████"];
const CLOSED: [&str; ROWS] =
    ["███████████ ", "███████████ ", "███▄▄██▄▄█▀ ", "███▀████▀█▄▄", "███▄    ▄███", "████████████"];

/// It blinks once when it arrives: how long each look stays, in milliseconds since the start.
const BLINK: [(u64, &[&str; ROWS]); 2] = [(200, &OPEN), (330, &CLOSED)];

/// When it looks different next, `ms` after the start.
pub fn next_look(ms: u64) -> Option<u64> {
    BLINK.iter().map(|(until, _)| *until).find(|until| ms < *until)
}

/// The large sign as it looks `ms` after the start, or without a time as it stays.
pub fn mark(ms: Option<u64>) -> Vec<Line> {
    let now = ms.and_then(|ms| BLINK.iter().find(|(until, _)| ms < *until)).map_or(&OPEN, |(_, look)| look);
    now.iter().map(|row| Line::new(row, Style::ink(Ink::Brand))).collect()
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

/// The face at the top of the window, in five cells and two rows. `fine` is for terminals that draw sixths
/// of a cell themselves; a font may not have them.
pub fn small(face: Face, fine: bool) -> [Line; 2] {
    let blue = Style::ink(Ink::Brand);
    if fine {
        let (eyes, mouth) = match face {
            Face::Waiting => ("█🬴█🬸▌", "█🬲🬰🬷🬹"),
            Face::Working => ("█🬰█🬰▌", "█🬴🬰🬸🬹"),
            Face::Asking => ("█🬂█🬂▌", "██🬰█🬹"),
            Face::Content => ("█🬴█🬰▌", "█🬲🬰🬷🬹"),
            Face::Sorry => ("█🬴█🬸▌", "█🬶🬹🬳🬹"),
        };
        return [eyes, mouth].map(|row| Line::new(row, blue));
    }
    // Eyes and mouth are signs on the blue, and what is around them is made of blocks.
    let on_blue = Style::ink(Ink::Tag).on(Paper::Brand);
    let (left, right, mouth) = match face {
        Face::Waiting => ("▪", "▪", "┗━┛"),
        Face::Working => ("━", "━", "━━━"),
        Face::Asking => ("■", "■", " ■ "),
        Face::Content => ("▪", "━", "┗━┛"),
        Face::Sorry => ("▪", "▪", "┏━┓"),
    };
    let rows: [&[(&str, Style)]; 2] = [
        &[("█", blue), (left, on_blue), ("█", blue), (right, on_blue), ("▛", blue)],
        &[("█", blue), (mouth, on_blue), ("█", blue)],
    ];
    rows.map(|cells| {
        let mut line = Line::default();
        cells.iter().for_each(|(cell, style)| line.push(cell, *style));
        line
    })
}

/// Terminals that draw sixths of a cell without a font, by the name they give.
pub fn draws_sixths(name: &str) -> bool {
    ["kitty", "ghostty", "WezTerm", "foot"].iter().any(|known| name.starts_with(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each can be told from the others when nothing moves, and without colors.
    #[test]
    fn the_small_face_has_five_looks() {
        for fine in [false, true] {
            let looks = [Face::Waiting, Face::Working, Face::Asking, Face::Content, Face::Sorry]
                .map(|face| small(face, fine));
            assert!(looks.iter().flatten().all(|row| row.width() == 5));
            let looks = looks.map(|rows| rows.map(|row| row.text).join("\n"));
            insta::assert_snapshot!(format!("five_looks_{fine}"), looks.join("\n\n"));
            assert!((0..looks.len()).all(|at| !looks[..at].contains(&looks[at])));
        }
    }

    #[test]
    fn the_eyes_close_once_and_are_open_again() {
        let text = |ms| mark(ms).iter().map(|row| format!("{}\n", row.text.trim_end())).collect::<String>();
        let looks = [None, Some(0), Some(250), Some(400)].map(text);
        assert_eq!((&looks[0], &looks[1]), (&looks[3], &looks[3]));
        insta::assert_snapshot!(format!("{}\n{}", looks[0], looks[2]));
        assert!(mark(None).iter().all(|row| row.width() == WIDTH));
        assert_eq!([0, 250, 400].map(next_look), [Some(200), Some(330), None]);
    }
}
