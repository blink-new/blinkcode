//! Other sessions, as the list of agents and sessions shows them.

use crate::{
    agents::Group,
    format::{self, Spent},
    style::{SOFT, TEXT, WARN},
    text::{self, Line},
};

/// What a row of the list leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    Agent(String),
    /// A command that runs, by its id.
    Task(String),
    /// A session that is open in this window, by its place.
    Here(usize),
    /// One from the files, by its id.
    Stored(String),
    /// A new session.
    New,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Beside {
    pub who: Who,
    /// The name somebody gave it, or its first prompt.
    pub title: String,
    pub state: Group,
    /// What it needs, does, or said last.
    pub line: String,
    /// Since when it is like that, in milliseconds since 1970.
    pub since: u64,
    pub spent: Spent,
    /// It ended, and nobody has looked since.
    pub is_new: bool,
    /// Another window has it open.
    pub is_elsewhere: bool,
}

impl Beside {
    pub fn texts(&self) -> [&str; 2] {
        [&self.title, &self.line]
    }

    /// Title, what it does, since when, what it cost.
    pub fn row(&self, name: usize, width: usize, now: u64) -> Line {
        let since = now.saturating_sub(self.since);
        let ago = match self.state {
            Group::NeedsYou | Group::Working => format::elapsed(since),
            _ => format::ago(since),
        };
        let right = if width < 60 {
            format!(" {ago:>8}")
        } else {
            format!("  session{ago:>9}{:>9}", self.spent.text())
        };
        let room = width.saturating_sub(right.len());
        let name = if width < 60 { room } else { name };
        let title = text::exact(&self.title).replace('\n', " ");
        let style = if self.is_new { TEXT.bold() } else { TEXT };
        let mut line = Line::new(&text::shorten(&title, name.saturating_sub(2)), style);
        if width >= 60 {
            line.push(&" ".repeat(name.saturating_sub(line.width()).max(1)), TEXT);
            let (what, style) = match self {
                Self { is_new: true, .. } => (format!("new: {}", self.line), SOFT),
                Self { is_elsewhere: true, .. } => (format!("in another window: {}", self.line), SOFT),
                Self { state: Group::NeedsYou, .. } => (self.line.clone(), WARN),
                _ => (self.line.clone(), SOFT),
            };
            let what = text::prose(what.trim()).replace('\n', " ");
            line.push(&text::shorten(&what, room.saturating_sub(line.width() + 1)), style);
        }
        line.push(&" ".repeat(room.saturating_sub(line.width())), TEXT);
        line.push(&right, SOFT);
        line
    }
}

/// The next one that needs somebody after `from`, and when nobody does, one that has ended and
/// that nobody has looked at. Only those of this window: it can go nowhere else.
pub fn next(all: &[Beside], from: usize) -> Option<usize> {
    let place = |beside: &Beside| if let Who::Here(at) = beside.who { Some(at) } else { None };
    let first_of = |fits: &dyn Fn(&Beside) -> bool| {
        let mut places: Vec<usize> = all.iter().filter(|beside| fits(beside)).filter_map(place).collect();
        places.sort_by_key(|at| (*at <= from, *at));
        places.first().copied()
    };
    first_of(&|beside| beside.state == Group::NeedsYou).or_else(|| first_of(&|beside| beside.is_new))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beside(at: usize, state: Group, is_new: bool) -> Beside {
        Beside {
            who: Who::Here(at),
            title: format!("session {at}"),
            state,
            line: "said so".into(),
            since: 0,
            spent: Spent { usd: 0.1, has_unknown: false },
            is_new,
            is_elsewhere: false,
        }
    }

    #[test]
    fn the_next_one_is_who_needs_you_and_then_who_is_done() {
        let mut all = vec![
            beside(0, Group::Done, true),
            beside(1, Group::NeedsYou, false),
            beside(3, Group::NeedsYou, false),
            beside(4, Group::Working, false),
        ];
        assert_eq!(next(&all, 2), Some(3));
        assert_eq!(next(&all, 3), Some(1), "round and round");
        all.retain(|beside| beside.state != Group::NeedsYou);
        assert_eq!(next(&all, 2), Some(0));
        all.remove(0);
        assert_eq!(next(&all, 2), None);
    }

    #[test]
    fn a_row_fits_any_width() {
        for width in [20, 40, 59, 60, 100] {
            let row = beside(0, Group::NeedsYou, false).row(28.min(width / 3), width, 125_000);
            assert_eq!(row.width(), width, "{}", row.text);
        }
    }
}
