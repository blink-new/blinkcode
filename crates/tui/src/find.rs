//! Looking for words in rows that are laid out already: where they stand, how many there are, and which of them
//! is shown.

use std::ops::Range;

use crate::{
    composer::Composer,
    search,
    text::{self, Line},
};

/// Where the words stand, from the first row to the last. A long line goes on in the next row, and so can they, so a
/// place can have more than one part. There can be a million places, so all parts lie in one list.
#[derive(Debug, Default)]
pub struct Places {
    /// Rows with their columns.
    parts: Vec<(usize, Range<usize>)>,
    /// Where in that list each place begins.
    begins: Vec<usize>,
}

impl Places {
    pub fn len(&self) -> usize {
        self.begins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.begins.is_empty()
    }

    /// The row in which this one begins.
    pub fn row(&self, at: usize) -> Option<usize> {
        self.begins.get(at).map(|begin| self.parts[*begin].0)
    }

    fn parts_of(&self, at: usize) -> Range<usize> {
        let begin = |at: usize| self.begins.get(at).copied().unwrap_or(self.parts.len());
        begin(at)..begin(at + 1)
    }

    /// The first part that isn't above this row.
    fn first_part_in(&self, row: usize) -> usize {
        self.parts.partition_point(|(of_part, _)| *of_part < row)
    }
}

#[derive(Debug, Default)]
pub struct Find {
    /// The line they are written in, and whether it has the keyboard.
    pub query: Composer,
    pub is_typing: bool,
    /// The same words, folded.
    wanted: String,
    found: Places,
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
        self.found = if self.wanted.is_empty() { Places::default() } else { places(rows, &self.wanted) };
        self.at = self.at.min(self.found.len().saturating_sub(1));
    }

    /// Show the first place from this row on.
    pub fn start_at(&mut self, row: usize) {
        let part = self.found.first_part_in(row);
        let at = self.found.begins.partition_point(|begin| *begin < part);
        self.at = if at < self.found.len() { at } else { 0 };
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
        self.found.row(self.at)
    }

    /// Every part of a place in these rows, its columns, and whether the place is the one that is shown.
    pub fn marks(&self, rows: Range<usize>) -> impl Iterator<Item = (usize, &Range<usize>, bool)> {
        let shown = self.found.parts_of(self.at);
        (self.found.first_part_in(rows.start)..self.found.first_part_in(rows.end)).map(move |part| {
            let (row, cols) = &self.found.parts[part];
            (*row, cols, shown.contains(&part))
        })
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

pub fn places(rows: &[Line], wanted: &str) -> Places {
    let mut found = Places::default();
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
        // They come in their order. A letter can stand in a line a million times, so no row before the
        // last place is looked at again, and none is measured twice.
        let mut first = 0;
        let mut measured = (usize::MAX, Vec::new());
        for (from, to) in search::fold(&line).each(wanted) {
            while starts.get(first + 1).is_some_and(|(_, start)| *start <= from) {
                first += 1;
            }
            let begin = found.parts.len();
            for &(row, start) in starts[first..].iter().take_while(|(_, start)| *start < to) {
                let (low, high) = (from.max(start), to.min(start + words_of(&rows[row]).len()));
                if low >= high {
                    continue;
                }
                if measured.0 != row {
                    measured = (row, columns(&rows[row]));
                }
                found.parts.push((row, measured.1[low - start].0..measured.1[high - start - 1].1));
            }
            if found.parts.len() > begin {
                found.begins.push(begin);
            }
        }
    }
    found
}

/// For each byte of a row without its margin, the columns where its character begins and ends.
fn columns(row: &Line) -> Vec<(usize, usize)> {
    let words = words_of(row);
    let margin = text::width(&row.text[..row.text.len() - words.len()]);
    // Tabs are counted from where the text begins.
    let (mut columns, mut column) = (Vec::with_capacity(words.len()), 0);
    for (cluster, width) in text::cells(words) {
        let end = column + text::advance(cluster, width, column);
        columns.resize(columns.len() + cluster.len(), (margin + column, margin + end));
        column = end;
    }
    columns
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
        let marks: Vec<_> =
            find.marks(0..rows.len()).map(|(row, cols, is_shown)| (row, cols.clone(), is_shown)).collect();
        assert_eq!((marks[0].0, marks[0].1.clone(), marks[0].2), (0, 5..10, true));
        let last: Vec<_> = marks.iter().rev().take(2).map(|(row, cols, _)| (*row, cols.clone())).collect();
        assert_eq!(last, [(rows.len() - 1, 2..4), (rows.len() - 2, 17..20)], "{rows:#?}");
        find.step(-1);
        assert_eq!((find.count().as_str(), find.row()), ("4 of 4", Some(rows.len() - 2)));
        find.step(1);
        assert_eq!(find.count(), "1 of 4");
        find.start_at(2);
        assert_eq!((find.count().as_str(), find.row()), ("3 of 4", Some(3)), "{rows:#?}");
        // A frame asks for the rows it shows, and one place can begin above them.
        find.step(1);
        let marks: Vec<_> = find.marks(rows.len() - 1..rows.len() + 9).collect();
        assert_eq!(marks, [(rows.len() - 1, &(2..4), true)]);
        find.start_at(rows.len() + 9);
        assert_eq!(find.count(), "1 of 4", "nothing stands below that");
        assert!(find.leave() && !find.leave());
    }

    /// Letters of all widths, joined ones and tabs, in windows of every width: a place begins and ends where a
    /// character does, and it is the one that was looked for.
    #[test]
    fn a_place_is_as_wide_as_what_stands_there() {
        let line = "a\tb\u{4e16}a \u{1f469}\u{200d}\u{1f469}\u{200d}\u{1f467}a e\u{301}a aa ".repeat(6);
        for width in 8..40 {
            let (mut rows, margin) = (Vec::new(), Line::new("  ", TEXT));
            wrap(&Line::new(&line, TEXT), width, &margin, &margin, &mut rows);
            for wanted in ["a", "e", "\u{4e16}", "\u{1f467}", "a a"] {
                let found = places(&rows, wanted);
                let times = search::fold(&line).find(wanted).len();
                assert_eq!(found.len(), times, "{wanted} in {width}");
                for (row, cols) in found.parts {
                    let words = words_of(&rows[row]);
                    let ends = words.char_indices().map(|(at, _)| at).chain([words.len()]);
                    let mut at_start = ends.clone().filter(|at| 2 + text::width(&words[..*at]) == cols.start);
                    let mut at_end = ends.filter(|at| 2 + text::width(&words[..*at]) == cols.end);
                    let (Some(low), Some(high)) = (at_start.next(), at_end.next_back()) else {
                        panic!("{wanted} in {width}: {cols:?} of {words:?}")
                    };
                    let seen = search::query(&words[low..high]);
                    let is_it = seen.contains(wanted) || wanted == "a a" && seen.contains('a');
                    assert!(is_it, "{wanted} in {width}: {seen:?} at {cols:?} of {words:?}");
                }
            }
        }
    }
}
