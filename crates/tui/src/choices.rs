//! One way to choose, everywhere: rows with a mark, and the key that acts named on the row.

use crate::{
    look::signs,
    style::{ACCENT, Paper, SOFT, TEXT},
    text::{self, Line},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    /// The key that takes this row without marking it first.
    pub key: &'static str,
}

impl Choice {
    pub fn new(label: impl Into<String>, key: &'static str) -> Self {
        Self { label: label.into(), key }
    }
}

/// Draw the rows. While `armed` is false nothing can be chosen, and it shows.
pub fn rows(choices: &[Choice], selected: usize, armed: bool, width: usize) -> Vec<Line> {
    let row = |(index, choice): (usize, &Choice)| {
        let is_marked = armed && index == selected;
        let style = match (armed, is_marked) {
            (true, true) => TEXT.bold(),
            (true, false) => TEXT,
            (false, _) => SOFT,
        };
        // Inside the band, a little away from its end.
        let (hint, key) = match (armed, is_marked) {
            (false, _) => (String::new(), SOFT),
            (true, true) if matches!(choice.key, "" | "enter") => ("enter  ".to_owned(), ACCENT.bold()),
            (true, true) => (format!("enter / {}  ", choice.key), ACCENT.bold()),
            (true, false) if choice.key.is_empty() => (String::new(), SOFT),
            (true, false) => (format!("{}  ", choice.key), ACCENT.bold()),
        };
        let mut line = Line::new(&text::shorten(&choice.label, width.saturating_sub(hint.len() + 1)), style);
        if !hint.is_empty() {
            line.push(&" ".repeat(width.saturating_sub(line.width() + hint.len())), TEXT);
            line.push(&hint, key);
        }
        let line = line.with_sign(signs::number(index, is_marked));
        if is_marked { line.with_fill(TEXT.on(Paper::Chosen)) } else { line }
    };
    choices.iter().enumerate().map(row).collect()
}

/// Give the rows of a choice its number at the left edge, and a band while Enter takes it.
pub fn number(rows: &mut [Line], at: usize, is_chosen: bool) {
    for (row, line) in rows.iter_mut().enumerate() {
        line.sign = (row == 0).then(|| signs::number(at, is_chosen));
        if is_chosen {
            line.fill = TEXT.on(Paper::Chosen);
        }
    }
}

/// The key stands at the end of the row that it takes.
pub fn with_enter(mut line: Line, width: usize) -> Line {
    let hint = "enter  ";
    line.push(&" ".repeat(width.saturating_sub(line.width() + hint.len())), TEXT);
    line.push(hint, ACCENT.bold());
    line
}
