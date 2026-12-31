//! A page for a command that only shows something, such as the help or the state of the session. It lies over
//! the conversation and is no part of it, and Esc goes back to exactly where one was.
//!
//! Whoever brings a new page adds what it is about to [`About`], its content to `App::sheet`, and, when there
//! is something to do on it, that to `App::page_does`. The title, the keys, scrolling and choosing are here.

use crate::{
    app::Call,
    held_secrets::HeldSecrets,
    look::context::Context,
    markdown::Document,
    quiet::Quiet,
    server_page::ServerPage,
    settings::Settings,
    text::Line,
    transcript::{Direction, Tool},
    usage::{Status, Usage},
};

#[derive(Debug)]
pub enum About {
    /// Words that don't change while one reads, in Markdown.
    Words(Box<Document>),
    /// Changed files. One that is open shows its lines.
    Changes(Vec<Tool>),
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
    /// The keys, in as many columns as there is room for.
    Keys,
    /// All of one call of the conversation.
    Call(Box<Call>),
    /// What people change most.
    Settings(Settings),
    /// What fills the conversation.
    Context(Box<Context>),
    /// The keys and passwords the person gave, by their names.
    Secrets(HeldSecrets),
}

/// What stands on a page of a certain width. It is made anew for every frame, so it is always true.
#[derive(Debug, Default)]
pub struct Sheet {
    pub rows: Vec<Line>,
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
    /// More keys with what they do. Each is one letter.
    pub keys: Vec<(char, &'static str)>,
    /// A time or an amount on it moves, so it is drawn again every second.
    pub moves: bool,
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
    pub quiet: Quiet,
    /// From the last frame: rows that fit, rows there are, choices, the letters that mean something, and whether
    /// it moves.
    pub room: usize,
    pub height: usize,
    pub choices: usize,
    pub letters: Vec<char>,
    pub has_beside: bool,
    pub moves: bool,
}

impl Page {
    pub fn new(title: &str, about: About) -> Self {
        Self {
            about,
            title: title.to_owned(),
            scroll: 0,
            selected: 0,
            quiet: Quiet::default(),
            room: 0,
            height: 0,
            choices: 0,
            letters: Vec::new(),
            has_beside: false,
            moves: false,
        }
    }

    pub fn words(title: &str, markdown: &str) -> Self {
        Self::new(title, About::Words(Box::new(Document::new(markdown))))
    }

    /// The content is made for `room` rows now. Nothing below its end is shown, and the chosen one always.
    pub fn fit(&mut self, sheet: &Sheet, room: usize) {
        (self.room, self.height) = (room, sheet.rows.len());
        (self.choices, self.moves) = (sheet.choices.len(), sheet.moves);
        self.letters = sheet.keys.iter().map(|(letter, _)| *letter).collect();
        self.has_beside = !sheet.beside.is_empty();
        self.selected = self.selected.min(self.choices.saturating_sub(1));
        if let Some(first) = sheet.choices.get(self.selected) {
            let end = sheet.choices.get(self.selected + 1).copied().unwrap_or(self.height);
            // All of it when it fits, and else its beginning.
            self.scroll = self.scroll.max(end.saturating_sub(room)).min(*first);
        }
        self.scroll = self.scroll.min(self.height.saturating_sub(room));
    }

    pub fn scroll(&mut self, by: isize) {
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
    }

    /// Rows below the last one that is shown.
    pub fn below(&self) -> usize {
        self.height.saturating_sub(self.scroll + self.room)
    }
}
