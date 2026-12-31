//! Looking for words in rows that are laid out already: where they stand, how many there are, and which of them
//! is shown.

use std::ops::Range;

use crate::{
    composer::Composer,
    search,
    text::{self, Line},
};

/// Where the words stand once: a long line goes on in the next row, and so can they. Rows with their columns.
pub type Found = Vec<(usize, Range<usize>)>;

#[derive(Debug, Default)]
pub struct Find {
    /// The line they are written in, and whether it has the keyboard.
    pub query: Composer,
    pub is_typing: bool,
    /// The same words, folded.
    wanted: String,
    found: Vec<Found>,
    at: usize,
}

impl Find {
    pub fn with(words: &str) -> Self {
        let mut find = Self::default();
        find.query.type_text(words);
        find
    }

    pub fn begin(&mut self) {
        self.is_typing = true;
        self.query.clear();
        self.look(&[]);
    }

    /// Nothing is looked for any more. False when nothing was.
    pub fn leave(&mut self) -> bool {
        let was_on = self.is_on();
        *self = Self::default();
        was_on
    }

    pub fn is_on(&self) -> bool {
        self.is_typing || !self.wanted.is_empty()
    }

    /// The words or the rows are others now. The place that is shown stays the same one, as far as it can.
    pub fn look(&mut self, rows: &[Line]) {
        let wanted = search::query(&self.query.full_text());
        if wanted != self.wanted {
            (self.wanted, self.at) = (wanted, 0);
        }
        self.found = if self.wanted.is_empty() { Vec::new() } else { places(rows, &self.wanted) };
        self.at = self.at.min(self.found.len().saturating_sub(1));
    }

    /// Show the first place from this row on.
    pub fn start_at(&mut self, row: usize) {
        self.at = self.found.iter().position(|found| found[0].0 >= row).unwrap_or(0);
    }

    /// The next one or the one before. After the last comes the first.
    pub fn step(&mut self, by: isize) {
        let count = self.found.len() as isize;
        if count > 0 {
            self.at = (self.at as isize + by).rem_euclid(count) as usize;
        }
    }

    /// The row of the place that is shown.
    pub fn row(&self) -> Option<usize> {
        self.found.get(self.at).map(|found| found[0].0)
    }

    /// Every row with a part of a place, its columns, and whether it is the one that is shown.
    pub fn marks(&self) -> impl Iterator<Item = (usize, &Range<usize>, bool)> {
        self.found
            .iter()
            .enumerate()
            .flat_map(move |(at, found)| found.iter().map(move |(row, cols)| (*row, cols, at == self.at)))
    }

    /// `3 of 17`
    pub fn count(&self) -> String {
        match self.found.len() {
            0 if self.wanted.is_empty() => String::new(),
            0 => "not found".to_owned(),
            count => format!("{} of {count}", self.at + 1),
        }
    }
}

pub fn places(rows: &[Line], wanted: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let mut rest = 0..rows.len();
    while let Some(first) = rest.next() {
        // One line with all rows it takes, and where in it each of them begins.
        let (mut line, mut starts) = (String::new(), Vec::new());
        let mut row = first;
        loop {
            starts.push((row, line.len()));
            line.push_str(words_of(&rows[row]));
            let Some(spaces) = rows[row].wrapped else { break };
            let Some(next) = rest.next() else { break };
            line.push_str(&" ".repeat(spaces));
            row = next;
        }
        if !search::contains(&line, wanted) {
            continue;
        }
        for (from, to) in search::fold(&line).find(wanted) {
            let in_row = |&(row, start): &(usize, usize)| {
                let words = words_of(&rows[row]);
                let (low, high) = (from.max(start), to.min(start + words.len()));
                let before = &rows[row].text[..rows[row].text.len() - words.len()];
                let column = |at: usize| text::width(before) + text::width(&words[..at - start]);
                (low < high).then(|| (row, column(low)..column(high)))
            };
            let place: Found = starts.iter().filter_map(in_row).collect();
            if !place.is_empty() {
                found.push(place);
            }
        }
    }
    found
}

/// A row without its margin, which is no part of the text.
fn words_of(row: &Line) -> &str {
    &row.text[row.skip.min(row.text.len())..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{style::TEXT, text::wrap};

    /// Every place counts, also two in one line and one that goes on in the next row.
    #[test]
    fn every_place_is_found_wherever_a_line_breaks() {
        let (mut rows, margin) = (Vec::new(), Line::new("  ", TEXT));
        for line in
            ["no error here, Error there", "nothing", "an err\u{f3}r", &format!("{}error", "x".repeat(15))]
        {
            wrap(&Line::new(line, TEXT), 20, &margin, &margin, &mut rows);
        }
        let mut find = Find::with("ERROR");
        find.look(&rows);
        assert_eq!(find.count(), "1 of 4");
        let marks: Vec<_> = find.marks().map(|(row, cols, is_shown)| (row, cols.clone(), is_shown)).collect();
        assert_eq!((marks[0].0, marks[0].1.clone(), marks[0].2), (0, 5..10, true));
        let last: Vec<_> = marks.iter().rev().take(2).map(|(row, cols, _)| (*row, cols.clone())).collect();
        assert_eq!(last, [(rows.len() - 1, 2..4), (rows.len() - 2, 17..20)], "{rows:#?}");
        find.step(-1);
        assert_eq!((find.count().as_str(), find.row()), ("4 of 4", Some(rows.len() - 2)));
        find.step(1);
        assert_eq!(find.count(), "1 of 4");
        find.start_at(2);
        assert!(find.row().is_some_and(|row| row >= 2));
        assert!(find.leave() && !find.leave());
    }
}
