//! A new agent, or one that is changed, while somebody fills it in on the page of `/agents`. Nothing is written before
//! they have seen all of it and the file it goes into.

use std::path::PathBuf;

use crate::{
    agent_draft,
    agents_page::{AgentFile, AgentOrder, AgentRow},
    commands::Choice,
    composer::Composer,
    look::{frame, signs},
    page::Sheet,
    style::{ACCENT, SOFT, TEXT},
    text::{self, Line, wrap},
    words::Words,
};

/// What an agent consists of, as far as it can be written here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentWords {
    pub name: String,
    pub about: String,
    /// `None`: those of whoever starts it.
    pub tools: Option<Vec<String>>,
    /// `None`: that of whoever starts it.
    pub model: Option<String>,
    pub prompt: String,
}

/// A folder for files of agents.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentFolder {
    pub path: PathBuf,
    /// As people read it.
    pub shown: String,
}

/// Where new ones go.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentFolders {
    /// For one with the model of the session, and for one with a model that only we know.
    pub mine: [AgentFolder; 2],
    /// `None` where there is no project.
    pub project: Option<[AgentFolder; 2]>,
}

/// One that a file of the person can be made from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentCopy {
    pub words: AgentWords,
    /// What doesn't come along.
    pub left_out: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// What the model makes a draft from.
    Wish,
    Name,
    About,
    Prompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Whether the model makes a draft first.
    Begin,
    /// It is at it.
    Drafting,
    /// All parts, to go to one of them or to write the file.
    Parts,
    Words(Part),
    Tools,
    Model,
}

/// A row of the parts that can be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Words(Part),
    Tools,
    Model,
    Place,
    Write,
}

/// What Enter on the form leads to.
#[derive(Debug, PartialEq, Eq)]
pub enum Chosen {
    /// Another step, or a tick.
    Step,
    Order(Box<AgentOrder>),
    /// The model is asked this.
    Draft(String),
}

#[derive(Debug)]
pub struct AgentForm {
    /// The one that is changed, and what it said. `None` makes a new one.
    of: Option<(Box<AgentRow>, AgentFile)>,
    pub words: AgentWords,
    /// What it began with, to ask before something written is thrown away.
    first: AgentWords,
    is_for_project: bool,
    folders: AgentFolders,
    pub step: Step,
    /// What is being written, or what narrows the list of models down.
    pub text: Composer,
    /// Why it wasn't written.
    pub problem: Option<String>,
    left_out: Vec<String>,
    /// What the person wants it to do, in their words.
    wish: String,
    /// What was asked last. Another answer is for somebody who has gone back since.
    asked: String,
    /// The names of the agents there are.
    taken: Vec<String>,
}

/// None of them changes anything.
pub const READING: [&str; 5] = ["Read", "Glob", "Grep", "WebFetch", "WebSearch"];
pub const TOOLS: [(&str, &str); 8] = [
    ("Read", "read files"),
    ("Glob", "find files by name"),
    ("Grep", "search in files"),
    ("Edit", "change files"),
    ("Write", "write files"),
    ("Bash", "run commands"),
    ("WebFetch", "read web pages"),
    ("WebSearch", "search the web"),
];
/// The rows above the single tools.
const ALL_AND_READING: usize = 2;
/// The list of models is long. Typing makes it short.
const MOST_MODELS: usize = 40;

impl AgentForm {
    pub fn new(folders: AgentFolders, taken: Vec<String>, copy: Option<AgentCopy>) -> Self {
        let step = if copy.is_some() { Step::Parts } else { Step::Begin };
        let AgentCopy { words, left_out } = copy.unwrap_or_default();
        Self {
            of: None,
            first: words.clone(),
            words,
            is_for_project: false,
            folders,
            step,
            text: Composer::default(),
            problem: None,
            left_out,
            wish: String::new(),
            asked: String::new(),
            taken,
        }
    }

    /// `None` when its file is written in a way that only an editor can change.
    pub fn of(row: &AgentRow) -> Option<Self> {
        let file = row.at.clone()?;
        let words = file.words.clone()?;
        let form = Self::new(AgentFolders::default(), Vec::new(), None);
        Some(Self {
            step: Step::Parts,
            of: Some((Box::new(row.clone()), file)),
            first: words.clone(),
            words,
            ..form
        })
    }

    pub fn title(&self) -> &'static str {
        match (self.step, &self.of) {
            (Step::Words(Part::Wish), _) => "What should it do?",
            (Step::Words(Part::Name), _) => "Its name",
            (Step::Words(Part::About), _) => "What it is for",
            (Step::Words(Part::Prompt), _) => "What it is told",
            (Step::Tools, _) => "Its tools",
            (Step::Model, _) => "Its model",
            (Step::Parts | Step::Begin | Step::Drafting, None) => "New agent",
            (Step::Parts | Step::Begin | Step::Drafting, Some(_)) => "Change agent",
        }
    }

    pub fn is_changed(&self) -> bool {
        self.words != self.first
    }

    /// Letters go into a text now.
    pub fn is_writing(&self) -> bool {
        matches!(self.step, Step::Words(_) | Step::Model)
    }

    /// The same, and nothing can be chosen.
    pub fn is_writing_words(&self) -> bool {
        matches!(self.step, Step::Words(_))
    }

    pub fn enter_does(&self) -> &'static str {
        if self.step == Step::Words(Part::Wish) { "write a draft" } else { "done" }
    }

    fn parts(&self) -> Vec<Row> {
        let mut rows = vec![Row::Words(Part::About), Row::Words(Part::Prompt), Row::Tools, Row::Model];
        if self.of.is_none() {
            rows.insert(0, Row::Words(Part::Name));
            rows.extend(self.folders.project.is_some().then_some(Row::Place));
        }
        rows.push(Row::Write);
        rows
    }

    /// Back from a part to all of them. What was written stays. Gives the row of that part, or nothing when this was
    /// the form itself.
    pub fn back(&mut self) -> Option<usize> {
        let step = self.step;
        match step {
            Step::Parts | Step::Begin => return None,
            Step::Drafting => return self.writes_wish(),
            Step::Words(part) => self.take_words(part),
            Step::Tools | Step::Model => {}
        }
        if step == Step::Words(Part::Wish) {
            self.step = Step::Begin;
            return Some(0);
        }
        self.step = Step::Parts;
        Some(self.row_of(step))
    }

    /// To the sentence again, as it was.
    fn writes_wish(&mut self) -> Option<usize> {
        self.asked.clear();
        self.text = composer(&self.wish);
        self.step = Step::Words(Part::Wish);
        Some(0)
    }

    /// Enter behind the sentence.
    pub fn asks(&mut self) -> Option<Chosen> {
        self.take_words(Part::Wish);
        if self.wish.is_empty() {
            return None;
        }
        (self.step, self.problem) = (Step::Drafting, None);
        self.asked = agent_draft::question(&self.wish, &self.taken);
        Some(Chosen::Draft(self.asked.clone()))
    }

    /// The model has answered. Says whether that was to what this form waits for.
    pub fn drafted(&mut self, question: &str, answer: Result<&str, &str>) -> bool {
        if self.step != Step::Drafting || self.asked != question {
            return false;
        }
        let draft = match answer {
            Ok(answer) => agent_draft::read(answer, &self.taken).ok_or_else(|| {
                "The model wrote no draft. Say it in other words, or write it yourself".to_owned()
            }),
            Err(why) => Err(why.to_owned()),
        };
        match draft {
            Ok(draft) => (self.words, self.problem, self.step) = (draft.words, draft.note, Step::Parts),
            Err(why) => {
                self.writes_wish();
                self.problem = Some(why);
            }
        }
        true
    }

    /// The row that led to this step.
    pub fn row_of(&self, step: Step) -> usize {
        let row = match step {
            Step::Words(part) => Row::Words(part),
            Step::Tools => Row::Tools,
            Step::Model => Row::Model,
            Step::Parts | Step::Begin | Step::Drafting => return 0,
        };
        self.parts().iter().position(|other| *other == row).unwrap_or(0)
    }

    fn take_words(&mut self, part: Part) {
        let text = self.text.full_text();
        let one_line = || text.split_whitespace().collect::<Vec<_>>();
        match part {
            Part::Name => self.words.name = one_word(&text),
            Part::Wish => text.trim().clone_into(&mut self.wish),
            Part::About => self.words.about = one_line().join(" "),
            Part::Prompt => text.trim().clone_into(&mut self.words.prompt),
        }
    }

    /// Enter on this row.
    pub fn choose(&mut self, at: usize, models: &[Choice]) -> Option<Chosen> {
        match self.step {
            Step::Words(_) | Step::Drafting => None,
            Step::Begin => {
                self.step = Step::Parts;
                if at == 0 {
                    self.writes_wish();
                }
                Some(Chosen::Step)
            }
            Step::Parts => self.choose_part(at),
            Step::Tools => {
                match at {
                    0 => self.words.tools = None,
                    1 => self.words.tools = Some(READING.map(str::to_owned).to_vec()),
                    _ => self.tick(at - ALL_AND_READING),
                }
                if at < ALL_AND_READING {
                    self.step = Step::Parts;
                }
                Some(Chosen::Step)
            }
            Step::Model => {
                self.words.model = match at {
                    0 => None,
                    at => Some(self.models(models).nth(at - 1)?.value.clone()),
                };
                self.step = Step::Parts;
                Some(Chosen::Step)
            }
        }
    }

    fn choose_part(&mut self, at: usize) -> Option<Chosen> {
        let row = self.parts().get(at).copied()?;
        match row {
            Row::Words(part) => {
                self.text = composer(match part {
                    Part::Wish => &self.wish,
                    Part::Name => &self.words.name,
                    Part::About => &self.words.about,
                    Part::Prompt => &self.words.prompt,
                });
                self.step = Step::Words(part);
            }
            Row::Tools => self.step = Step::Tools,
            Row::Model => (self.step, self.text) = (Step::Model, Composer::default()),
            Row::Place => self.is_for_project = !self.is_for_project,
            Row::Write => return self.order().map(Box::new).map(Chosen::Order),
        }
        Some(Chosen::Step)
    }

    /// What is to be done, or nothing when something is missing. That is said on the form then.
    fn order(&mut self) -> Option<AgentOrder> {
        let missing = [
            (&self.words.name, "It needs a name"),
            (&self.words.about, "Say what it is for. The model starts it by these words"),
            (&self.words.prompt, "Say what it is told"),
        ];
        // One that is there has the name of its file when it says none.
        let missing = missing.into_iter().skip(usize::from(self.of.is_some()));
        let missing = missing.into_iter().find(|(words, _)| words.trim().is_empty());
        self.problem = missing.map(|(_, why)| why.to_owned());
        if self.problem.is_some() {
            return None;
        }
        let words = self.words.clone();
        Some(match &self.of {
            Some((row, _)) => AgentOrder::Change { row: row.clone(), words },
            None => {
                let (file, _) = self.file();
                AgentOrder::Add { words, file, is_for_project: self.is_for_project }
            }
        })
    }

    /// The file it goes into, and how people read that.
    fn file(&self) -> (PathBuf, String) {
        if let Some((row, file)) = &self.of {
            return (file.path.clone(), row.file.clone().unwrap_or_default());
        }
        let folders = match (&self.folders.project, self.is_for_project) {
            (Some(project), true) => project,
            _ => &self.folders.mine,
        };
        let folder = &folders[usize::from(self.words.model.is_some())];
        let name = format!("{}.md", if self.words.name.is_empty() { "name" } else { &self.words.name });
        let between = if folder.shown.contains('\\') { '\\' } else { '/' };
        let shown = format!("{}{between}{name}", folder.shown);
        (folder.path.join(name), shown)
    }

    fn all_tools(&self) -> Vec<(String, &'static str)> {
        let mut all: Vec<_> = TOOLS.iter().map(|(name, does)| ((*name).to_owned(), *does)).collect();
        // Rules and tools of servers that somebody wrote into the file by hand.
        let own = self.words.tools.iter().chain(&self.first.tools).flatten();
        for name in own {
            if !all.iter().any(|(known, _)| known == name) {
                all.push((name.clone(), ""));
            }
        }
        all
    }

    fn tick(&mut self, at: usize) {
        let all = self.all_tools();
        let Some((name, _)) = all.get(at) else { return };
        // Who had all of them begins to take some away.
        let usual = || TOOLS.iter().map(|(name, _)| (*name).to_owned()).collect();
        let mut tools: Vec<String> = self.words.tools.take().unwrap_or_else(usual);
        if tools.contains(name) {
            tools.retain(|tool| tool != name);
        } else {
            tools.push(name.clone());
        }
        self.words.tools = Some(tools);
    }

    fn models<'a>(&self, models: &'a [Choice]) -> impl Iterator<Item = &'a Choice> + use<'a> {
        let wanted = self.text.text().trim().to_lowercase();
        let fits = move |choice: &&Choice| {
            let label = choice.label.as_deref().unwrap_or_default().to_lowercase();
            choice.model.is_some()
                && (choice.value.to_lowercase().contains(&wanted) || label.contains(&wanted))
        };
        models.iter().filter(fits).take(MOST_MODELS)
    }

    /// `said` is what a key has just asked for.
    pub fn sheet(&mut self, models: &[Choice], said: Option<&str>, width: usize) -> Sheet {
        match self.step {
            Step::Begin => begin(width),
            Step::Drafting => self.drafting(width),
            Step::Parts => self.all_parts(said, width),
            Step::Words(part) => self.writing(part, width),
            Step::Tools => self.tools(width),
            Step::Model => self.models_sheet(models, width),
        }
    }

    fn all_parts(&self, said: Option<&str>, width: usize) -> Sheet {
        let mut sheet = Sheet { enter: "choose", ..Sheet::default() };
        if let Some(said) = said {
            sheet.rows.extend([said_line(said, width), Line::default()]);
        } else {
            self.say_problem(width, &mut sheet.rows);
        }
        for row in self.parts() {
            let (name, words, hint) = self.part(row);
            let value =
                if words.is_empty() { Line::new(hint, SOFT) } else { Line::new(&text::exact(&words), TEXT) };
            if row == Row::Write {
                let (_, file) = self.file();
                let first = sheet.rows.len();
                frame::fact("File", SOFT, &Line::new(&text::exact(&file), TEXT), width, &mut sheet.rows);
                for note in self.notes() {
                    frame::fact("", SOFT, &Line::new(&text::exact(&note), SOFT), width, &mut sheet.rows);
                }
                sheet.rows.push(Line::default());
                sheet.apart.extend(first..sheet.rows.len());
                sheet.choices.push(sheet.rows.len());
                sheet.rows.push(Line::new(name, TEXT.bold()));
            } else {
                sheet.choices.push(sheet.rows.len());
                frame::fact(name, SOFT, &value, width, &mut sheet.rows);
            }
        }
        if !self.words.prompt.is_empty() {
            let first = sheet.rows.len();
            sheet.rows.extend([Line::default(), Line::new("What it is told", ACCENT.bold())]);
            let none = Line::default();
            for line in self.words.prompt.lines() {
                wrap(&Line::new(&text::exact(line), TEXT), width, &none, &none, &mut sheet.rows);
            }
            sheet.apart.extend(first..sheet.rows.len());
        }
        sheet
    }

    fn say_problem(&self, width: usize, out: &mut Vec<Line>) {
        if let Some(problem) = &self.problem {
            let first = Line::new(&format!("{} ", signs::NEEDS_YOU.0), signs::NEEDS_YOU.1);
            let problem = Line::new(&text::exact(problem), TEXT);
            wrap(&problem, width, &first, &Line::new("  ", TEXT), out);
            out.push(Line::default());
        }
    }

    fn drafting(&self, width: usize) -> Sheet {
        let mut sheet = Sheet { moves: true, ..Sheet::default() };
        let none = Line::default();
        for line in self.wish.lines() {
            wrap(&Line::new(&text::exact(line), TEXT), width, &none, &none, &mut sheet.rows);
        }
        sheet.rows.extend([Line::default(), Line::new("Your model writes a draft", ACCENT.bold())]);
        sheet
    }

    /// The name of a row, what it says, and what stands there while it says nothing.
    fn part(&self, row: Row) -> (&'static str, String, &'static str) {
        let words = &self.words;
        match row {
            Row::Words(Part::Wish) => ("", String::new(), ""),
            Row::Words(Part::Name) => ("Name", words.name.clone(), "One word, such as reviewer"),
            Row::Words(Part::About) => (
                "What for",
                words.about.clone(),
                "When to start it, such as: Reviews a change before a commit",
            ),
            Row::Words(Part::Prompt) => {
                let lines = words.prompt.lines().count();
                let count = crate::format::plural(lines, "line", "lines");
                let told = if lines == 0 { String::new() } else { format!("{count}, below") };
                ("Told", told, "What it has to do, and how")
            }
            Row::Tools => ("Tools", words.tools.as_deref().map(in_words).unwrap_or_default(), "All"),
            Row::Model => ("Model", words.model.clone().unwrap_or_default(), "The one of the session"),
            Row::Place if self.is_for_project => ("For", "Everybody in this project".into(), ""),
            Row::Place => ("For", "You, in every project".into(), ""),
            Row::Write => (if self.of.is_some() { "Save it" } else { "Write it" }, String::new(), ""),
        }
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.of.is_none() && self.is_for_project {
            notes.push("The others get it with your next commit".into());
        }
        if self.of.is_none() && self.words.model.is_some() {
            notes.push("With a model of its own, only Blink Code can use it".into());
        }
        if !self.left_out.is_empty() {
            notes.push(format!("The copy has no {}", self.left_out.join(" and no ")));
        }
        notes
    }

    fn writing(&mut self, part: Part, width: usize) -> Sheet {
        let mut sheet = Sheet::default();
        if part == Part::Wish {
            self.say_problem(width, &mut sheet.rows);
        }
        let hint = match part {
            Part::Wish => {
                "A sentence or two, such as: Checks the links in my documents and lists the broken ones"
            }
            Part::Name => "One word, such as reviewer. `@reviewer` starts it, and the model can, too",
            Part::About => "The model reads this to know when to start it",
            Part::Prompt => {
                "What it has to do, how, and what it reports. `shift+enter` or `ctrl+j` begins a new line"
            }
        };
        let none = Line::default();
        wrap(&Line::with_code(hint, SOFT), width, &none, &none, &mut sheet.rows);
        sheet.rows.push(Line::default());
        let above = sheet.rows.len();
        let rows = self.text.rows(width.saturating_sub(1).max(1));
        let (col, row) = self.text.place(&rows);
        sheet.rows.extend(rows.into_iter().map(|row| row.line));
        sheet.cursor = Some((col, above + row));
        sheet
    }

    fn tools(&self, width: usize) -> Sheet {
        let mut sheet = Sheet { enter: "choose", ..Sheet::default() };
        for (name, does) in
            [("All", "whatever the one who starts it has"), ("Only reading", "it can't change anything")]
        {
            sheet.choices.push(sheet.rows.len());
            sheet.rows.push(two(name, does, width));
        }
        sheet.apart.push(sheet.rows.len());
        sheet.rows.push(Line::default());
        for (name, does) in self.all_tools() {
            let is_on = self.words.tools.as_ref().is_none_or(|tools| tools.contains(&name));
            let mark = if is_on { signs::DONE } else { signs::TO_DO };
            let mut line = Line::new(&format!("{} ", mark.0), mark.1);
            line.push_line(&two(&name, does, width.saturating_sub(2)));
            sheet.choices.push(sheet.rows.len());
            sheet.rows.push(line);
        }
        sheet
    }

    fn models_sheet(&mut self, models: &[Choice], width: usize) -> Sheet {
        let mut sheet = Sheet { enter: "choose", ..Sheet::default() };
        let rows = self.text.rows(width.saturating_sub(1).max(1));
        let (col, row) = self.text.place(&rows);
        sheet.rows.push(match rows.into_iter().nth(row) {
            Some(row) if !self.text.is_empty() => row.line,
            _ => Line::new("Type to search", SOFT),
        });
        sheet.cursor = Some((col, 0));
        sheet.rows.push(Line::default());
        sheet.choices.push(sheet.rows.len());
        sheet.rows.push(Line::new("The one of the session", TEXT));
        for choice in self.models(models) {
            sheet.choices.push(sheet.rows.len());
            let label = choice.label.as_deref().unwrap_or(&choice.value);
            let id = if label == choice.value { "" } else { &choice.value };
            sheet.rows.push(two(label, id, width));
        }
        sheet
    }
}

/// The first page of a new one.
fn begin(width: usize) -> Sheet {
    let mut sheet = Sheet { enter: "choose", ..Sheet::default() };
    for (name, about) in [
        ("Describe it", "say what it should do, and your model writes a draft"),
        ("Write it yourself", "fill in each part"),
    ] {
        sheet.choices.push(sheet.rows.len());
        sheet.rows.push(two(name, about, width));
    }
    sheet
}

fn composer(text: &str) -> Composer {
    let mut composer = Composer::default();
    composer.set(&Words::from(text));
    composer
}

/// A name is typed after `@`, so it is one word.
pub fn one_word(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join("-").to_lowercase()
}

/// What a second press of the same key does.
pub fn said_line(said: &str, width: usize) -> Line {
    Line::new(&text::shorten_middle(&text::exact(said), width), ACCENT.bold())
}

/// `Only reading`, or their names.
fn in_words(tools: &[String]) -> String {
    let is_reading =
        tools.len() == READING.len() && READING.iter().all(|name| tools.iter().any(|tool| tool == name));
    match tools {
        [] => "None".to_owned(),
        _ if is_reading => "Only reading".to_owned(),
        _ => tools.join(", "),
    }
}

fn two(name: &str, about: &str, width: usize) -> Line {
    const COLUMN: usize = 24;
    let mut line = Line::new(&text::shorten(&text::exact(name), width), TEXT);
    let gap = COLUMN.saturating_sub(line.width()).max(3);
    let room = width.saturating_sub(line.width() + gap);
    if !about.is_empty() && room > 0 {
        line.push(&" ".repeat(gap), TEXT);
        line.push(&text::shorten(&text::exact(about), room), SOFT);
    }
    line
}
