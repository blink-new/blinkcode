//! A page for a command that only shows something, such as the help or the state of the session. It lies over
//! the conversation and is no part of it, and Esc goes back to exactly where one was.
//!
//! Whoever brings a new page adds what it is about to [`About`], its content to `App::sheet`, and, when there
//! is something to do on it, that to `App::page_does`. The title, the keys, scrolling and choosing are here.

use std::collections::HashMap;

use crate::{
    app::{Aside, Call},
    areas::Area,
    background::OneCommand,
    changes::Since,
    composer::Composer,
    look::context::Context,
    markdown::Document,
    quiet::Quiet,
    rules_page::RulesPage,
    server_page::ServerPage,
    settings::Settings,
    text::Line,
    transcript::{Detail, Direction, Tool},
    usage::{Status, Usage},
};

#[derive(Debug)]
pub enum About {
    /// Words that don't change while one reads, in Markdown.
    Words(Box<Document>),
    /// Changed files.
    Changes(Changes),
    /// The servers that bring more tools, and those that could be added.
    Servers(ServerPage),
    /// The goal, and how far it is.
    Goal,
    /// The prompts that will come by themselves.
    Planned {
        only_loops: bool,
        /// The one whose whole prompt is shown.
        open: Option<String>,
    },
    /// How much is left, and what it cost.
    Usage(Box<Usage>),
    /// What the session runs on.
    Status(Status),
    /// What doesn't work, from outside the screen, once it is there.
    Doctor(Option<Vec<String>>),
    /// The keys, in as many columns as there is room for.
    Keys,
    /// All calls of the conversation, to go to one of them.
    Calls,
    /// All of one call of the conversation.
    Call(Box<Call>),
    /// A question beside the work, and its answer.
    Beside(Box<Aside>),
    /// What one command in the background prints.
    InBackground(Box<OneCommand>),
    /// The skills of the person, and what is typed to find one.
    Skills(Composer),
    /// The rules, and a new one while it is written.
    Rules(Box<RulesPage>),
    /// What people change most.
    Settings(Settings),
    /// What fills the conversation.
    Context(Box<Context>),
}

/// What changed since some moment, with keys for the other moments.
#[derive(Debug)]
pub struct Changes {
    pub since: Since,
    /// One that is open shows its lines.
    pub files: Vec<Tool>,
    /// Why there are none.
    pub says: String,
    /// What there is beside them: sentences that stand in one row where they have room.
    pub beside: Vec<String>,
    pub has_git: bool,
}

impl Changes {
    /// The other moments one can ask for, each with its key.
    pub fn keys(&self) -> impl Iterator<Item = (char, &'static str, Since)> {
        let all = [
            ('s', "this session", Since::Session),
            ('c', "last commit", Since::Commit),
            ('b', "branch", Since::Branch),
            ('t', "last turn", Since::Turn(None)),
        ];
        let (here, has_git) = (self.since.clone(), self.has_git);
        let is_there = move |since: &Since| has_git || !matches!(since, Since::Commit | Since::Branch);
        all.into_iter().filter(move |(.., since)| *since != here && is_there(since))
    }

    /// What Enter does to this file. Nothing where there is no line to show.
    pub fn enter(&self, at: usize) -> &'static str {
        match self.files.get(at) {
            Some(Tool { detail: Detail::Diff(_), open, .. }) if *open == Some(true) => "fold",
            Some(Tool { detail: Detail::Diff(_), .. }) => "unfold",
            _ => "",
        }
    }
}

/// What stands on a page of a certain width. It is made anew for every frame, so it is always true.
#[derive(Debug, Default)]
pub struct Sheet {
    pub rows: Vec<Line>,
    /// How many rows a list has that can be very long. Then `rows` is empty, and only what is in sight is laid, by
    /// `App::rows_in_sight`.
    pub long: Option<usize>,
    /// At the right end of the title.
    pub aside: String,
    /// The first row of each thing that can be chosen. The arrows go from one to the next, and without any they
    /// scroll.
    pub choices: Vec<usize>,
    /// Rows between the choices that belong to none of them, such as a title. A click there does nothing.
    pub apart: Vec<usize>,
    /// What Enter does to the chosen one. Empty when it does nothing.
    pub enter: &'static str,
    /// What the arrows to the left and the right lead to, when there is anything.
    pub beside: &'static str,
    /// More keys with what they do. Each is one letter, and one without words has its own row on the page.
    pub keys: Vec<(char, &'static str)>,
    /// A time or an amount on it moves, so it is drawn again every second.
    pub moves: bool,
    /// Its rows show which one is marked, and `areas` what a click on them chooses, counted from its first row.
    pub marks_itself: bool,
    pub areas: Vec<Area>,
}

/// What somebody did on a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Did {
    /// Enter, or a click, on the choice with this number. Only after it could be read.
    Choice(usize),
    /// One of the keys of the sheet, and the choice that is marked. It can take something away, so it counts only
    /// after the page could be read, too.
    Key(char, usize),
    /// The arrow to the left goes up in the conversation, and the one to the right down.
    Beside(Direction),
}

#[derive(Debug)]
pub struct Page {
    pub about: About,
    pub title: String,
    /// Rows above the first one that is shown.
    pub scroll: usize,
    pub selected: usize,
    /// It was scrolled last, so the mark follows what is shown. After an arrow or Enter it is the other way round.
    pub was_scrolled: bool,
    pub quiet: Quiet,
    /// From the last frame: rows that fit, rows there are, choices, the letters that mean something, and whether
    /// it moves.
    pub room: usize,
    pub height: usize,
    pub choices: usize,
    pub letters: Vec<char>,
    pub has_beside: bool,
    /// Enter does something to the marked one.
    pub has_enter: bool,
    pub moves: bool,
}

impl Page {
    pub fn new(title: &str, about: About) -> Self {
        Self {
            about,
            title: title.to_owned(),
            scroll: 0,
            selected: 0,
            was_scrolled: false,
            quiet: Quiet::default(),
            room: 0,
            height: 0,
            choices: 0,
            letters: Vec::new(),
            has_beside: false,
            has_enter: false,
            moves: false,
        }
    }

    /// What the session changed, which the start of the conversation counts.
    pub fn shows_the_work(&self) -> bool {
        matches!(&self.about, About::Changes(changes) if changes.since == Since::Session)
    }

    /// The same changes with others among them. Whoever reads stays at the same file, and what was folded stays so.
    pub fn goes_on_from(mut self, before: Self) -> Self {
        let (About::Changes(now), About::Changes(was)) = (&mut self.about, before.about) else { return self };
        now.beside = was.beside;
        if let Some(marked) = was.files.get(before.selected) {
            let at = now.files.iter().position(|file| file.object == marked.object);
            self.selected = at.unwrap_or(before.selected);
        }
        let open: HashMap<String, Option<bool>> =
            was.files.into_iter().map(|file| (file.object, file.open)).collect();
        for file in &mut now.files {
            file.open = open.get(&file.object).copied().unwrap_or(file.open);
        }
        (self.scroll, self.was_scrolled) = (before.scroll, before.was_scrolled);
        self
    }

    pub fn words(title: &str, markdown: &str) -> Self {
        Self::new(title, About::Words(Box::new(Document::new(markdown))))
    }

    /// Lists below each other, whose columns stand in one line. What is emphasized there needs attention.
    pub fn in_columns(title: &str, markdown: &str) -> Self {
        Self::new(title, About::Words(Box::new(Document::in_columns(markdown))))
    }

    /// The content is made for `room` rows now. Nothing below its end is shown, and of the chosen one always
    /// something.
    pub fn fit(&mut self, sheet: &Sheet, room: usize) {
        (self.room, self.height) = (room, sheet.long.unwrap_or(sheet.rows.len()));
        (self.choices, self.moves) = (sheet.choices.len(), sheet.moves);
        self.letters = sheet.keys.iter().map(|(letter, _)| *letter).collect();
        self.has_beside = !sheet.beside.is_empty();
        self.has_enter = !sheet.enter.is_empty();
        self.selected = self.selected.min(self.choices.saturating_sub(1));
        // The rows of a long list aren't in the sheet.
        let height = self.height;
        let end = |at: usize| sheet.choices.get(at + 1).copied().unwrap_or(height);
        if self.was_scrolled {
            self.scroll = self.scroll.min(self.height.saturating_sub(room));
            let is_above = |at: usize| end(at) <= self.scroll;
            let is_below = |at: usize| sheet.choices[at] >= self.scroll + room;
            while self.selected + 1 < self.choices && is_above(self.selected) {
                self.selected += 1;
            }
            while self.selected > 0 && is_below(self.selected) {
                self.selected -= 1;
            }
        } else if let Some(first) = sheet.choices.get(self.selected) {
            // All of it when it fits, and else its beginning.
            self.scroll = self.scroll.max(end(self.selected).saturating_sub(room)).min(*first);
        }
        self.scroll = self.scroll.min(self.height.saturating_sub(room));
    }

    /// Something else stands on it now, so it is read from its first row.
    pub fn begin(&mut self) {
        (self.scroll, self.selected, self.was_scrolled) = (0, 0, false);
    }

    pub fn scroll(&mut self, by: isize) {
        self.was_scrolled = true;
        self.scroll = self.scroll.saturating_add_signed(by).min(self.height.saturating_sub(self.room));
    }

    /// Scroll to a row, unless it can be read already. A little of what stands before it is there too.
    pub fn show(&mut self, row: usize) {
        if !(self.scroll..self.scroll + self.room).contains(&row) {
            self.scroll = row.saturating_sub(self.room / 3).min(self.height.saturating_sub(self.room));
        }
    }

    /// Up or down by one: the next choice, or the next row where there is none.
    pub fn step(&mut self, by: isize) {
        if self.choices == 0 {
            return self.scroll(by);
        }
        self.selected = self.selected.saturating_add_signed(by).min(self.choices - 1);
        self.was_scrolled = false;
    }

    /// Rows below the last one that is shown.
    pub fn below(&self) -> usize {
        self.height.saturating_sub(self.scroll + self.room)
    }
}
