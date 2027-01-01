//! `/agents`: the agents that can be started, whose each one is, and what it has.

use std::path::{Path, PathBuf};

use crate::{
    agent_form::{AgentCopy, AgentFolders, AgentForm, AgentWords, said_line},
    commands::Choice,
    look::frame,
    page::Sheet,
    style::{ACCENT, SOFT, TEXT, WARN},
    text::{self, Line, wrap},
};

/// Whose an agent is, in the order in which they stand on the page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AgentOf {
    /// The person's own, in every project.
    #[default]
    Mine,
    Project,
    /// Given at the start, with `--agents`.
    Start,
    /// Of the plugin with this name.
    Plugin(String),
    Company,
    /// It comes with the program.
    BuiltIn,
}

impl AgentOf {
    fn title(&self) -> String {
        match self {
            Self::Mine => "Yours".into(),
            Self::Project => "This project's".into(),
            Self::Start => "Given with --agents, for this session".into(),
            Self::Plugin(name) => format!("Of the plugin {name}"),
            Self::Company => "Your company's".into(),
            Self::BuiltIn => "Built-in".into(),
        }
    }

    fn place(&self) -> usize {
        match self {
            Self::Mine => 0,
            Self::Project => 1,
            Self::Start => 2,
            Self::Plugin(_) => 3,
            Self::Company => 4,
            Self::BuiltIn => 5,
        }
    }
}

/// One agent as it counts now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentRow {
    pub name: String,
    /// When the model starts it.
    pub about: String,
    pub whose: AgentOf,
    /// The file it stands in.
    pub file: Option<String>,
    /// `None`: those of whoever starts it.
    pub tools: Option<Vec<String>>,
    pub without_tools: Vec<String>,
    /// `None`: that of whoever starts it.
    pub model: Option<String>,
    /// What else its file says, each with a name.
    pub more: Vec<(String, String)>,
    /// Files with an agent of the same name, which don't count beside this one.
    pub hides: Vec<String>,
    /// Why it can't be started.
    pub problem: Option<String>,
    /// What it is told at the start.
    pub prompt: String,
    /// The file, when the person can change it here.
    pub at: Option<AgentFile>,
    /// What a file of the person's own would begin with, for one that can't be changed here.
    pub copy: Option<AgentCopy>,
}

/// A file of an agent, as it was read for the page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentFile {
    pub path: PathBuf,
    /// All of it. `None` when it can't be read.
    pub text: Option<String>,
    /// What it says, as far as it can be changed here.
    pub words: Option<AgentWords>,
    pub is_for_project: bool,
}

/// The agents at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentsNow {
    pub rows: Vec<AgentRow>,
    pub folders: AgentFolders,
}

/// What somebody does to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentOrder {
    /// Into this file, which they saw.
    Add {
        words: AgentWords,
        file: PathBuf,
        is_for_project: bool,
    },
    Change {
        row: Box<AgentRow>,
        words: AgentWords,
    },
    Delete(Box<AgentRow>),
    PutBack(Box<AgentRow>),
}

#[derive(Debug, Default)]
pub struct AgentsPage {
    rows: Vec<AgentRow>,
    /// The one that is shown whole. Two can have one name: one that waits for a yes, and the one that counts until then.
    open: Option<(String, AgentOf)>,
    pub folders: AgentFolders,
    /// A new one, or one that is changed.
    pub form: Option<Box<AgentForm>>,
    /// Deleted since the page was opened, the last one at the end.
    pub removed: Vec<AgentRow>,
    /// What went wrong with the last order.
    pub problem: Option<String>,
}

/// The widest column for names. A longer one pushes what stands beside it.
const LONGEST: usize = 28;

impl AgentsPage {
    pub fn new(now: AgentsNow) -> Self {
        let mut page = Self::default();
        page.take(now);
        page
    }

    /// The agents as they are now.
    pub fn take(&mut self, now: AgentsNow) {
        (self.rows, self.folders) = (now.rows, now.folders);
        let key = |row: &AgentRow| (row.whose.place(), row.whose.title(), row.name.to_lowercase());
        self.rows.sort_by_cached_key(key);
        if self.opened().is_none() {
            self.open = None;
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.name.clone()).collect()
    }

    fn opened(&self) -> Option<&AgentRow> {
        self.rows.iter().find(|row| Some(row.key()) == self.open)
    }

    /// The one that a key is for: the one that is open, or else the marked one.
    pub fn at_hand(&self, marked: usize) -> Option<&AgentRow> {
        self.opened().or_else(|| self.rows.get(marked))
    }

    pub fn place_of(&self, file: &Path) -> Option<usize> {
        self.rows.iter().position(|row| row.at.as_ref().is_some_and(|at| at.path == file))
    }

    /// Enter on a row of the list.
    pub fn choose(&mut self, at: usize) {
        if self.open.is_none() {
            self.open = self.rows.get(at).map(AgentRow::key);
        }
    }

    /// Back to the list. Gives the place of the one that was open, or nothing when none was.
    pub fn back(&mut self) -> Option<usize> {
        let open = self.open.take()?;
        Some(self.rows.iter().position(|row| row.key() == open).unwrap_or(0))
    }

    /// `worked` is how many have worked in this session, and `said` what a key has just asked for.
    pub fn sheet(
        &mut self,
        (worked, models): (usize, &[Choice]),
        said: Option<&str>,
        marked: usize,
        width: usize,
    ) -> Sheet {
        if let Some(form) = &mut self.form {
            return form.sheet(models, said, width);
        }
        let mut sheet = match self.opened() {
            Some(row) => {
                let above = said.map(|said| [said_line(said, width), Line::default()]);
                let rows = above.into_iter().flatten().chain(row.whole(width)).collect();
                Sheet { rows, ..Sheet::default() }
            }
            None => self.list(worked, said.map(|said| (said, marked)), width),
        };
        if self.open.is_none() {
            sheet.keys.push(('n', "new"));
        }
        sheet.keys.extend(self.at_hand(marked).into_iter().flat_map(AgentRow::keys));
        sheet.keys.extend((!self.removed.is_empty()).then_some(('u', "put back")));
        sheet
    }

    fn list(&self, worked: usize, said: Option<(&str, usize)>, width: usize) -> Sheet {
        let mut sheet = Sheet { enter: "open", ..Sheet::default() };
        let none = Line::default();
        if let Some(problem) = &self.problem {
            wrap(&Line::new(&text::exact(problem), WARN), width, &none, &none, &mut sheet.rows);
            sheet.rows.push(Line::default());
        }
        for row in &self.removed {
            let words = format!("Deleted: {}, {}", row.name, row.file.as_deref().unwrap_or_default());
            wrap(&Line::new(&text::exact(&words), SOFT), width, &none, &none, &mut sheet.rows);
        }
        if !self.removed.is_empty() {
            sheet.rows.push(Line::default());
        }
        if worked > 0 {
            let words = match worked {
                1 => "One has worked in this session. `ctrl+t` shows it".to_owned(),
                count => format!("{count} have worked in this session. `ctrl+t` shows them"),
            };
            wrap(&Line::with_code(&words, TEXT), width, &none, &none, &mut sheet.rows);
            sheet.rows.push(Line::default());
        }
        let names = self.rows.iter().map(|row| text::width(&text::exact(&row.name)));
        let column = names.max().unwrap_or(0).min(LONGEST) + 3;
        let mut title = String::new();
        for row in &self.rows {
            if row.whose.title() != title {
                title = row.whose.title();
                let first = sheet.rows.len();
                sheet.rows.extend((first > 0).then(Line::default));
                wrap(&Line::new(&text::exact(&title), TEXT.bold()), width, &none, &none, &mut sheet.rows);
                sheet.apart.extend(first..sheet.rows.len());
            }
            sheet.choices.push(sheet.rows.len());
            sheet.rows.push(row.in_short(column, width));
            if let Some((said, _)) = said.filter(|(_, marked)| marked + 1 == sheet.choices.len()) {
                sheet.rows.push(said_line(said, width));
            }
        }
        sheet
    }
}

impl AgentRow {
    fn key(&self) -> (String, AgentOf) {
        (self.name.clone(), self.whose.clone())
    }

    /// What can be done to it here.
    fn keys(&self) -> Vec<(char, &'static str)> {
        let Some(file) = &self.at else {
            return self.copy.iter().map(|_| ('c', "own copy")).collect();
        };
        let can_change = file.words.is_some().then_some(('e', "change"));
        let can_go = file.text.is_some().then_some(('d', "delete"));
        can_change.into_iter().chain([('o', "open the file")]).chain(can_go).collect()
    }

    fn in_short(&self, column: usize, width: usize) -> Line {
        let mut line = Line::new(&text::shorten(&text::exact(&self.name), width), TEXT);
        line.push(&" ".repeat(column.saturating_sub(line.width()).max(3)), TEXT);
        let room = width.saturating_sub(line.width());
        let (words, style) = match &self.problem {
            Some(problem) => (problem, WARN),
            None => (&self.about, SOFT),
        };
        line.push(&text::shorten(&text::exact(words).replace('\n', " "), room), style);
        line
    }

    /// All there is to say about it. These words can be a stranger's, so they stand as they are.
    fn whole(&self, width: usize) -> Vec<Line> {
        let mut out = vec![Line::new(&text::shorten(&text::exact(&self.name), width), TEXT.bold())];
        let mut fact = |name: &str, words: &str, style| {
            let words = Line::new(&text::exact(words).replace('\n', " "), style);
            frame::fact(name, SOFT, &words, width, &mut out);
        };
        fact("Whose", &self.whose.title(), TEXT);
        if let Some(problem) = &self.problem {
            fact("Problem", problem, WARN);
        }
        fact("What for", &self.about, TEXT);
        let usual = "those of whoever starts it";
        let tools = match &self.tools {
            None => usual.to_owned(),
            Some(tools) if tools.is_empty() => "none".to_owned(),
            Some(tools) => tools.join(", "),
        };
        fact("Tools", &tools, TEXT);
        if !self.without_tools.is_empty() {
            fact("Without", &self.without_tools.join(", "), TEXT);
        }
        fact("Model", self.model.as_deref().unwrap_or("that of whoever starts it"), TEXT);
        for (name, words) in &self.more {
            fact(name, words, TEXT);
        }
        if let Some(file) = &self.file {
            fact("File", file, TEXT);
        }
        for (at, file) in self.hides.iter().enumerate() {
            fact(if at == 0 { "Goes before" } else { "" }, file, SOFT);
        }
        if !self.prompt.trim().is_empty() {
            out.extend([Line::default(), Line::new("What it is told", ACCENT.bold())]);
            for line in self.prompt.trim().lines() {
                wrap(
                    &Line::new(&text::exact(line), TEXT),
                    width,
                    &Line::default(),
                    &Line::default(),
                    &mut out,
                );
            }
        }
        out
    }
}
