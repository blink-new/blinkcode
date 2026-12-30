//! One way to choose, everywhere: rows with a mark, and the key that acts named on the row.

use crate::{
    style::{SOFT, TEXT},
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
        let is_marked = index == selected;
        let style = match (armed, is_marked) {
            (true, true) => TEXT.bold(),
            (true, false) => TEXT,
            (false, _) => SOFT,
        };
        let hint = match (armed, is_marked) {
            (false, _) => "",
            (true, true) => "enter",
            (true, false) => choice.key,
        };
        let mut line = Line::new(&format!("{}  ", index + 1), SOFT);
        let room = width.saturating_sub(line.width() + hint.len() + 1);
        line.push(&text::shorten(&choice.label, room), style);
        if !hint.is_empty() {
            line.push(&" ".repeat(width.saturating_sub(line.width() + hint.len())), TEXT);
            line.push(hint, SOFT);
        }
        line
    };
    choices.iter().enumerate().map(row).collect()
}
