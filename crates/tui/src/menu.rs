//! The list over the prompt that completes what is being typed: files after `@`, commands
//! after `/`, earlier prompts after Ctrl+R.

use std::{borrow::Cow, cmp::Reverse};

use crate::{
    fuzzy::{self, Nearness},
    look::signs::GAP,
    style::{SOFT, TEXT},
    text::{self, Line},
};

/// No list shows more items at once.
pub const HEIGHT: usize = 8;
/// With the row that says how many more there are.
pub const MOST_ROWS: usize = HEIGHT + 1;
/// In fewer rows nobody finds anything.
pub const LEAST_ROWS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Command,
    /// What may follow a command.
    Argument,
    /// A command or skill of the person's own in the middle of a prompt.
    Skill,
    History,
    /// Prompts of this session, to go back to.
    Turn,
    /// What completes a command of the person's own.
    Own,
}

/// Of a path that makes these words too long, the middle goes: its end tells two folders apart, and what stands behind
/// it says something of its own.
fn fit_path(words: &str, room: usize) -> Option<String> {
    let over = text::width(words).checked_sub(room + 1)? + 1;
    let is_path = |part: &&str| {
        let is_start = part.starts_with('/') || part.starts_with("~/") || part.get(1..3) == Some(":\\");
        is_start && part.matches(['/', '\\']).count() > 1
    };
    let path = words.split(GAP).find(is_path)?;
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    // Two thirds of what stays are its end, so that name is whole.
    let least = text::width(name) * 3 / 2 + 2;
    let wanted = text::width(path).saturating_sub(over).max(least);
    Some(words.replacen(path, &text::shorten_middle(path, wanted), 1))
}

/// How well an item fits what was typed, the best last. The best stands on top, and Enter takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// The letters are there in order, with others between them. That can be anything.
    Scattered,
    /// What was typed stands within a word, as `voice` does in `invoice`.
    Within,
    /// A command that is none here, and there is nothing to say but that.
    Missing,
    /// What it is for says it, and the earlier the better.
    About(Reverse<usize>),
    /// A command that is none here, with what to use in its place.
    Elsewhere,
    Word,
    Start,
    Whole,
}

impl From<Nearness> for Fit {
    fn from(near: Nearness) -> Self {
        match near {
            Nearness::Scattered => Self::Scattered,
            Nearness::Within => Self::Within,
            Nearness::Word => Self::Word,
            Nearness::Start => Self::Start,
            Nearness::Whole => Self::Whole,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What is shown, and what is put into the prompt unless `value` says otherwise.
    pub label: String,
    pub value: Option<String>,
    pub detail: String,
    /// Only explanations written by the app can contain code markup.
    pub has_code: bool,
    /// More has to follow it, so choosing it doesn't send anything yet.
    pub wants_more: bool,
    /// The label together with another name that it is found by.
    pub also: Option<String>,
    /// How well it fits, where its name doesn't say that.
    pub fits: Option<Fit>,
    /// The head it stands under, in a list that has some. The same item can stand under two.
    pub group: String,
}

#[derive(Debug)]
pub struct Menu {
    pub kind: Kind,
    /// Where the word being completed begins, in bytes of the prompt.
    pub from: usize,
    pub query: String,
    pub items: Vec<Item>,
    pub selected: usize,
    /// The person moved the mark, so it stays on its item.
    has_moved: bool,
    /// The newest question that was asked for this list.
    pub asked: u64,
    pub is_searching: bool,
    /// Enter or Tab came before the list had what fits the words, and counts when that is there. With the end of those
    /// words in the prompt: what is written behind it since then is for what comes next.
    pub waits: Option<(crate::Key, usize)>,
    /// More items are on their way.
    grows: bool,
    /// The most items it has had since it was opened, so that nothing around it moves while it gets shorter.
    peak: usize,
    /// What an empty list says, where that is more than that nothing fits.
    pub nothing: Option<Cow<'static, str>>,
    /// A key that changes what is in the list.
    pub hint: Option<&'static str>,
}

impl Item {
    /// The same item in a newer list has the same one.
    pub fn id(&self) -> &str {
        self.value.as_deref().unwrap_or(&self.label)
    }

    pub fn new(label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: None,
            detail: detail.into(),
            has_code: false,
            wants_more: false,
            also: None,
            fits: None,
            group: String::new(),
        }
    }

    pub fn explained(mut self) -> Self {
        self.has_code = true;
        self
    }

    /// Choosing it doesn't send anything yet.
    pub fn that_wants_more(self, wants_more: bool) -> Self {
        Self { wants_more, ..self }
    }

    /// It is found by this name, too.
    pub fn that_is(self, other: &str) -> Self {
        let also = (!other.is_empty() && other != self.label).then(|| format!("{} {other}", self.label));
        Self { also, ..self }
    }

    pub fn that_fits(self, fit: Fit) -> Self {
        Self { fits: Some(fit), ..self }
    }

    /// Of a command, without its slash.
    pub fn sought_name(&self) -> &str {
        self.label.trim_start_matches('/')
    }

    pub fn fit(&self, query: &str) -> Option<Fit> {
        self.fits.or_else(|| fuzzy::nearness(query, self.sought()).map(Fit::from))
    }

    /// The person may mean this one with what they typed. Else its letters only happen to be there.
    pub fn is_meant(&self, query: &str) -> bool {
        self.fit(query) > Some(Fit::Scattered)
    }

    pub fn sought(&self) -> &str {
        self.also.as_deref().unwrap_or(&self.label).trim_start_matches('/')
    }
}

impl Menu {
    pub fn new(kind: Kind, from: usize) -> Self {
        Self {
            kind,
            from,
            query: String::new(),
            items: Vec::new(),
            selected: 0,
            has_moved: false,
            asked: 0,
            is_searching: false,
            waits: None,
            grows: false,
            peak: 0,
            nothing: None,
            hint: None,
        }
    }

    /// What it is, for a list that has the whole prompt to itself.
    pub fn title(&self) -> Option<&'static str> {
        match self.kind {
            Kind::History => Some("Prompts in this folder"),
            Kind::Turn => Some("Go back to before a prompt"),
            _ => None,
        }
    }

    /// The words from its beginning on are only there to find something.
    pub fn is_search(&self) -> bool {
        matches!(self.kind, Kind::Argument | Kind::History | Kind::Turn)
    }

    /// How many fit what was typed.
    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn grows(&mut self, more_come: bool) {
        self.grows = more_come;
    }

    pub fn has_moved(&self) -> bool {
        self.has_moved
    }

    /// The one that would be taken. None while what the list shows was found for other words than those that stand
    /// there now.
    pub fn marked(&self) -> Option<&Item> {
        self.items.get(self.selected).filter(|_| !self.is_searching)
    }

    /// Other words are looked for now, and what fits them comes later. What was marked was marked for the old ones.
    pub fn searches(&mut self) {
        (self.is_searching, self.has_moved) = (true, false);
    }

    /// The person marks this one.
    pub fn mark(&mut self, at: usize) {
        (self.selected, self.has_moved) = (at, true);
    }

    pub fn go(&mut self, down: bool) {
        self.has_moved = true;
        let last = self.items.len().saturating_sub(1);
        self.selected = match (down, self.selected) {
            (true, at) if at >= last => 0,
            (true, at) => at + 1,
            (false, 0) => last,
            (false, at) => at - 1,
        };
    }

    /// A list further, and no further than its end.
    pub fn page(&mut self, down: bool) {
        self.has_moved = true;
        let last = self.items.len().saturating_sub(1);
        self.selected =
            if down { (self.selected + HEIGHT).min(last) } else { self.selected.saturating_sub(HEIGHT) };
    }

    /// So many items on or back, and no further than the ends.
    pub fn go_by(&mut self, by: isize) {
        self.has_moved = true;
        self.selected = self.selected.saturating_add_signed(by).min(self.items.len().saturating_sub(1));
    }

    /// New results. A mark that was moved stays on its item, wherever that is now.
    pub fn show(&mut self, items: Vec<Item>, is_new_query: bool) {
        let keeps = self.has_moved && !is_new_query;
        let marked = self.items.get(self.selected).filter(|_| keeps).cloned();
        self.peak = self.peak.max(items.len());
        self.items = items;
        let place = |marked: Item| {
            let is_it = |item: &Item| item.id() == marked.id();
            let same = self.items.iter().position(|item| is_it(item) && item.group == marked.group);
            same.or_else(|| self.items.iter().position(is_it))
        };
        self.selected = marked.and_then(place).unwrap_or(0);
        self.has_moved = keeps;
        self.is_searching = false;
    }

    /// Something stands below the items, however few they are.
    fn has_foot(&self) -> bool {
        self.grows || self.hint.is_some()
    }

    /// Rows for its keys in `room`: all there is to choose from goes first. With `2` a blank row stands above them.
    pub fn rows_for_keys(&self, room: usize) -> usize {
        let is_long = self.has_foot() || self.peak > HEIGHT;
        let all = self.peak.clamp(1, HEIGHT) + usize::from(is_long);
        match room.checked_sub(all) {
            Some(left) => left.min(2),
            // Not all of it can be seen anyway.
            None => usize::from(room > LEAST_ROWS),
        }
    }

    /// The place of the first item in sight.
    pub fn first(&self) -> usize {
        (self.selected + 1).saturating_sub(HEIGHT)
    }

    pub fn shown(&self) -> &[Item] {
        let first = self.first();
        &self.items[first..self.items.len().min(first + HEIGHT)]
    }

    /// As many rows as there is something to say, and which one is marked.
    /// In a low window that is less than usual: at most `most` rows, with the one that counts.
    pub fn rows(&self, width: usize, most: usize) -> (Vec<Line>, Option<usize>) {
        let is_all = self.items.len() <= most && !self.has_foot();
        let height = HEIGHT.min(if is_all { most } else { most.saturating_sub(1) }).max(1);
        let first = (self.selected + 1).saturating_sub(height);
        let mut rows: Vec<Line> = Vec::new();
        let shown = self.items.iter().enumerate().skip(first).take(height);
        let widest =
            shown.clone().map(|(_, item)| text::width(&item.label)).max().unwrap_or(0).min(width / 2);
        for (index, item) in shown {
            let style = if index == self.selected { TEXT.bold() } else { TEXT };
            let room = if item.detail.is_empty() { width } else { widest };
            let label = text::exact(&item.label).replace('\n', " ");
            let label = match self.kind {
                Kind::File => text::shorten_middle(&label, room),
                // `(fork 2)` is all that tells a copy from its original.
                _ if label.ends_with(')') => text::shorten_middle(&label, room),
                _ => text::shorten(&label, room),
            };
            let mut line = Line::new(&label, style);
            if !item.detail.is_empty() {
                let words = text::exact(&item.detail).replace('\n', " ");
                let detail =
                    if item.has_code { Line::with_code(&words, SOFT) } else { Line::new(&words, SOFT) };
                // A long name beside it takes no words from one that fits behind its own.
                let room = width.saturating_sub(detail.width());
                let column = if line.width() + 3 <= room { room.min(widest + 3) } else { widest + 3 };
                line.push(&" ".repeat(column.saturating_sub(line.width())), TEXT);
                let left = width.saturating_sub(line.width());
                let detail = match fit_path(&words, left) {
                    Some(words) if item.has_code => Line::with_code(&words, SOFT),
                    Some(words) => Line::new(&words, SOFT),
                    None => detail,
                };
                line.push_line(&detail.shortened(left, SOFT));
            }
            rows.push(line);
        }
        if rows.is_empty() {
            let what = match (self.is_searching, self.kind) {
                (true, _) => "Looking …",
                _ if self.nothing.is_some() => self.nothing.as_deref().unwrap_or_default(),
                (false, Kind::File) => "No file fits",
                (false, Kind::Command) => "No command fits. It would be sent as a message",
                (false, Kind::Argument) if self.grows => "Nothing that is known fits yet",
                (false, Kind::Argument) => "Nothing known fits. Enter takes it as it is typed",
                (false, Kind::History) => "No prompt in this folder has this",
                (false, Kind::Turn) => "No prompt of this session fits",
                (false, Kind::Skill) => "No skill fits",
                (false, Kind::Own) => "Nothing begins like this",
            };
            rows.push(Line::new(what, SOFT));
        }
        rows.extend((self.has_foot() || self.items.len() > height).then(|| self.foot(first, height)));
        let mark = (!self.items.is_empty()).then(|| self.selected - first);
        (rows, mark)
    }

    /// `12 more ↓`, counted from the first one that is shown.
    fn foot(&self, first: usize, height: usize) -> Line {
        let below = self.items.len().saturating_sub(first + height);
        let mut parts = Vec::new();
        parts.extend((first > 0).then(|| format!("{first} more ↑")));
        parts.extend((below > 0).then(|| format!("{below} more ↓")));
        parts.extend(self.grows.then(|| "Loading models for your account".to_owned()));
        parts.extend(self.hint.map(str::to_owned));
        Line::new(&parts.join(GAP), SOFT)
    }
}
