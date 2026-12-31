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

/// Draw the rows, with as many more between them as there is room for. While `armed` is false nothing can be
/// chosen, and it shows.
pub fn rows(choices: &[Choice], selected: usize, armed: bool, width: usize) -> Vec<Line> {
    let row = |(index, choice): (usize, &Choice)| {
        let is_marked = armed && index == selected;
        let style = match (armed, is_marked) {
            (true, true) => TEXT.bold(),
            (true, false) => TEXT,
            (false, _) => SOFT,
        };
        let mut row = [Line::new(&text::shorten(&choice.label, width), style)];
        number(&mut row, index, is_marked);
        let [row] = row;
        row
    };
    choices.iter().enumerate().map(row).collect()
}

/// `↑↓ move    enter choose    esc no`: how to answer, as soon as an answer counts. Parts that don't fit
/// are left out from the front, for the way out matters most.
pub fn keys(enter: &str, esc: &str, armed: bool, width: usize) -> Line {
    if armed {
        keys_of(&[("↑↓", "move"), ("enter", enter), ("esc", esc)], width)
    } else {
        Line::default()
    }
}

/// Keys with what they do.
pub fn keys_of(parts: &[(&str, &str)], width: usize) -> Line {
    let mut line = Line::default();
    let wide = |(key, does): &(&str, &str)| text::width(key) + 1 + text::width(does) + 4;
    let first = (0..parts.len()).find(|at| parts[*at..].iter().map(wide).sum::<usize>() <= width + 4);
    for (key, does) in &parts[first.unwrap_or(parts.len())..] {
        line.push(if line.is_empty() { "" } else { "    " }, TEXT);
        line.push(key, ACCENT.bold());
        line.push(&format!(" {does}"), SOFT);
    }
    line
}

/// From this height on a card has a row with its keys.
pub const FOR_KEYS: usize = 14;

/// That row at the foot of a card of `height` rows, when there is room for it.
pub fn end(out: &mut Vec<Line>, keys: Line, height: usize) {
    if height >= FOR_KEYS && out.len() + 2 <= height {
        out.extend([Line::default(), keys]);
    }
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
