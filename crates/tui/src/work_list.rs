//! A list of what goes on beside the conversation: agents, commands, and whoever else does a part of the work. Each has
//! its state, its name, what it did last and how long it has been at it.

use crate::{
    composer::Composer,
    format,
    look::signs::Mark,
    style::{SOFT, Style, TEXT},
    text::{self, Line},
};

/// From this width on the list says who works, in so many cells at most.
const WORKERS_FROM: usize = 90;
const MOST_OF_WORKER: usize = 36;
/// In fewer cells there is room for the name and the time only.
const TIGHT: usize = 40;

#[derive(Debug, Clone)]
pub struct Row {
    pub id: String,
    /// The line over it, such as `Working`. Rows with the same one stand together.
    pub head: &'static str,
    /// Which line comes first.
    pub rank: u8,
    pub mark: Mark,
    pub name: String,
    /// Who does it, where that has room.
    pub worker: String,
    /// What it did last, and a color when that needs attention.
    pub last: (String, Style),
    /// How long it has been at it.
    pub took: u64,
    /// What it cost, for those who want to see it all the time.
    pub spent: Option<String>,
}

/// The list while it is on screen.
#[derive(Debug, Default)]
pub struct WorkList {
    pub filter: Composer,
    /// The mark is on one of them, not on a row: what comes and goes doesn't move it.
    pub marked: Option<String>,
}

impl WorkList {
    /// Move the mark by rows, or put it on the first one when it has none.
    pub fn step(&mut self, rows: &[Row], by: isize) {
        let at = self.marked.as_ref().and_then(|id| rows.iter().position(|row| row.id == *id));
        let at = at.map_or(0, |at| at.saturating_add_signed(by).min(rows.len().saturating_sub(1)));
        self.marked = rows.get(at).map(|row| row.id.clone());
    }
}

/// The list as it is drawn.
#[derive(Debug, Default)]
pub struct Drawn {
    pub rows: Vec<Line>,
    /// The state of the one on a row.
    pub marks: Vec<(usize, Mark)>,
    pub marked: Option<usize>,
    /// Which one is on a row.
    pub ids: Vec<(usize, String)>,
}

/// `title` stands above all of them. Without any row there is `nothing`.
pub fn draw(
    title: Line,
    list: &[Row],
    nothing: &str,
    marked: Option<&str>,
    (width, height): (usize, usize),
) -> Drawn {
    // Who works there has a column of its own where there is room for it.
    let workers = if width < WORKERS_FROM {
        0
    } else {
        list.iter().map(|row| text::width(&row.worker)).max().unwrap_or(0).min(MOST_OF_WORKER)
    };
    let longest = list.iter().map(|row| text::width(&row.name)).max().unwrap_or(0);
    let names = longest.clamp(10, (width / 3).saturating_sub(2).max(10));
    let mut out = Drawn { rows: vec![title, Line::default()], ..Drawn::default() };
    let mut body: Vec<(Line, Option<&Row>)> = Vec::new();
    let mut head = None;
    for row in list {
        if head != Some(row.head) {
            body.extend(head.is_some().then(|| (Line::default(), None)));
            body.push((Line::new(row.head, SOFT), None));
            head = Some(row.head);
        }
        body.push((row.line((names, workers), width, Some(&*row.id) == marked), Some(row)));
    }
    if list.is_empty() {
        body.push((Line::new(nothing, SOFT), None));
    }
    let at_mark = body.iter().position(|(_, row)| row.is_some_and(|row| Some(&*row.id) == marked));
    let above = out.rows.len();
    let room = height.saturating_sub(above).max(1);
    // The mark stays in the middle third, so that what comes next can be seen.
    let last_start = body.len().saturating_sub(room);
    let skipped = at_mark.map_or(0, |at| at.saturating_sub(room / 2)).min(last_start);
    out.marked = at_mark.and_then(|at| Some(at.checked_sub(skipped)? + above));
    for (at, (line, row)) in body.into_iter().skip(skipped).take(room).enumerate() {
        if let Some(row) = row {
            out.marks.push((above + at, row.mark));
            out.ids.push((above + at, row.id.clone()));
        }
        out.rows.push(line);
    }
    out
}

impl Row {
    /// `names` and `workers` are as wide as the longest of the list, as far as there is room.
    fn line(&self, (names, workers): (usize, usize), width: usize, is_marked: bool) -> Line {
        let is_tight = width < TIGHT;
        let mut right = format!("{:>7}", format::elapsed(self.took));
        if let Some(spent) = self.spent.as_ref().filter(|_| !is_tight) {
            right.push_str(&format!("  {spent:>7}"));
        }
        let name = if is_tight { width.saturating_sub(right.len()) } else { names };
        // Also where no color shows the band.
        let style = if is_marked { TEXT.bold() } else { TEXT };
        let mut line = Line::new(&text::shorten(&self.name, name), style);
        if !is_tight {
            line.push(&" ".repeat((names + 2).saturating_sub(line.width()).max(1)), TEXT);
            if workers > 0 {
                line.push(&text::shorten(&self.worker, workers), SOFT);
                line.push(&" ".repeat((names + workers + 4).saturating_sub(line.width()).max(1)), TEXT);
            }
            let room = width.saturating_sub(line.width() + right.len() + 1);
            let (words, style) = &self.last;
            line.push(&text::shorten(words, room), *style);
        }
        line.push(&" ".repeat(width.saturating_sub(line.width() + right.len())), TEXT);
        line.push(&right, SOFT);
        line
    }
}

#[cfg(test)]
pub fn named(id: &str, head: &'static str, rank: u8) -> Row {
    use crate::look::signs;
    Row {
        id: id.into(),
        head,
        rank,
        mark: signs::DOING,
        name: id.into(),
        worker: String::new(),
        last: (format!("what {id} did"), SOFT),
        took: 5_000,
        spent: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_hundred_fit_any_screen() {
        let all: Vec<Row> = (0..200).map(|n| named(&format!("a{n}"), ["One", "Two"][n / 100], 0)).collect();
        for (width, height) in [(100, 40), (40, 10), (20, 5)] {
            let mut list = WorkList::default();
            list.step(&all, 0);
            for _ in 0..200 {
                let drawn =
                    draw(Line::new("200", TEXT), &all, "none", list.marked.as_deref(), (width, height));
                assert!(drawn.rows.len() <= height && drawn.marked.is_some());
                assert!(drawn.rows.iter().all(|row| row.width() <= width), "{width}x{height}");
                list.step(&all, 1);
            }
            assert_eq!(list.marked.as_deref(), Some("a199"));
        }
    }

    /// TUI-321, TUI-322
    #[test]
    fn the_mark_stays_where_it_is() {
        let (one, two) = (named("one", "Working", 1), named("two", "Working", 1));
        let mut list = WorkList::default();
        list.step(&[one.clone(), two.clone()], 0);
        list.step(&[one.clone(), two.clone()], 1);
        assert_eq!(list.marked.as_deref(), Some("two"));
        let all = [named("new", "Needs you", 0), one, two];
        let drawn = draw(Line::default(), &all, "none", list.marked.as_deref(), (80, 20));
        assert!(drawn.rows[drawn.marked.unwrap()].text.starts_with("two"), "{drawn:?}");
        list.step(&[], 1);
        assert_eq!(list.marked, None);
        assert_eq!(draw(Line::default(), &[], "none", None, (80, 20)).rows.len(), 3);
    }
}
