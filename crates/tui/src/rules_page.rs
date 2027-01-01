//! `/permissions`: what the mode does by itself, the rules that count beside it, and where each comes from. One can be
//! added there, taken away and put back.

use crate::{
    field::Field,
    look::signs,
    page::Sheet,
    style::{ACCENT, BAD, GOOD, SOFT, Style, TEXT, WARN},
    text::{self, Line, wrap},
};

/// What a rule does with the calls that fit it, in the order in which they win.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RuleDoes {
    Refuses,
    Asks,
    #[default]
    Allows,
}

impl RuleDoes {
    pub fn word(self) -> &'static str {
        self.look().0
    }

    fn look(self) -> (&'static str, Style) {
        match self {
            Self::Refuses => ("refuses", BAD),
            Self::Asks => ("asks", WARN),
            Self::Allows => ("allows", GOOD),
        }
    }
}

/// Where a new one is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulePlace {
    /// The person's own, in this project. "Don't ask again" writes there as well.
    Mine,
    /// This project's, for everybody who works on it.
    Project,
    /// The person's own, everywhere.
    Everywhere,
}

/// One rule as it counts now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleRow {
    /// Whose it is, and the file it stands in.
    pub from: String,
    /// The same file by its whole name. `None` for a yes that holds for this session.
    pub file: Option<String>,
    /// In that file. 0: nobody knows, or it stands in none.
    pub line: u32,
    pub does: RuleDoes,
    /// As it was written.
    pub rule: String,
    /// Why it doesn't do what it says.
    pub problem: Option<String>,
    /// It can be taken away from here.
    pub can_go: bool,
}

/// What somebody does to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleOrder {
    Add { does: RuleDoes, rule: String, place: RulePlace },
    TakeAway(RuleRow),
    PutBack(RuleRow),
}

/// Why an order wasn't carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleTrouble {
    Said(String),
    /// The new one would let anything run.
    TooWide,
}

impl RuleRow {
    /// `refuses Bash(rm:*)`
    pub fn in_short(&self) -> String {
        format!("{} {}", self.does.word(), text::exact(&self.rule).replace('\n', " "))
    }

    /// For lines that are read aloud.
    pub fn in_words(&self) -> String {
        let line = if self.line == 0 { String::new() } else { format!(", line {}", self.line) };
        let problem = self.problem.as_ref().map(|why| format!(", {why}")).unwrap_or_default();
        format!("{} {}: {}{line}{problem}", self.does.word(), self.rule, self.from)
    }
}

/// How far somebody is with a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Words,
    Does,
    Place,
}

#[derive(Debug)]
pub struct Adding {
    pub field: Field,
    pub step: Step,
    pub does: RuleDoes,
    /// Why it wasn't written.
    pub problem: Option<String>,
}

#[derive(Debug, Default)]
pub struct RulesPage {
    pub rows: Vec<RuleRow>,
    /// Taken away since the page was opened, the last one at the end.
    pub removed: Vec<RuleRow>,
    pub adding: Option<Adding>,
    /// What went wrong with the last order.
    pub problem: Option<String>,
}

const DOES: [(RuleDoes, &str); 3] = [
    (RuleDoes::Allows, "Allow it without asking"),
    (RuleDoes::Asks, "Ask each time"),
    (RuleDoes::Refuses, "Refuse it"),
];
const PLACES: [(RulePlace, &str); 3] = [
    (RulePlace::Mine, "For you in this project"),
    (RulePlace::Project, "For everybody in this project"),
    (RulePlace::Everywhere, "For you in every project"),
];
pub const HINT: &str = "Type a rule, such as Bash(npm test:*) or Edit(docs/**)";
/// `refuses` and two free columns.
const WORDS: usize = 9;

impl RulesPage {
    /// Enter on this row while a new one is made. The order, when that was the last thing to say.
    pub fn choose(&mut self, at: usize) -> Option<RuleOrder> {
        let adding = self.adding.as_mut()?;
        match adding.step {
            Step::Words => None,
            Step::Does => {
                (adding.does, adding.step) = (DOES.get(at)?.0, Step::Place);
                None
            }
            Step::Place => {
                let (rule, does) = (adding.field.text().trim().to_owned(), adding.does);
                Some(RuleOrder::Add { does, rule, place: PLACES.get(at)?.0 })
            }
        }
    }

    /// The mode with what it does, and what was said about the last key, which stands below the marked rule.
    pub fn sheet(
        &self,
        (mode, does, mode_key): (&str, &str, &str),
        said: Option<&str>,
        marked: usize,
        width: usize,
    ) -> Sheet {
        if let Some(adding) = &self.adding {
            return adding.sheet(width);
        }
        let mut sheet = Sheet::default();
        let none = Line::default();
        let say = |rows: &mut Vec<Line>, words: &str, style: Style| {
            wrap(&Line::new(words, style), width, &none, &none, rows);
        };
        say(&mut sheet.rows, mode, TEXT.bold());
        say(&mut sheet.rows, &format!("{does}. {mode_key} changes the mode"), TEXT);
        sheet.rows.push(Line::default());
        if let Some(problem) = &self.problem {
            say(&mut sheet.rows, &text::exact(problem), WARN);
            sheet.rows.push(Line::default());
        }
        for row in &self.removed {
            say(
                &mut sheet.rows,
                &format!("Removed: {}, from {}", row.in_short(), text::exact(&row.from)),
                SOFT,
            );
        }
        if !self.removed.is_empty() {
            sheet.rows.push(Line::default());
        }
        let about = if self.rows.is_empty() {
            "No rules yet. A question that offers \"don't ask again\" adds one"
        } else {
            "Rules come first. One that refuses beats one that asks, and that beats one that allows"
        };
        say(&mut sheet.rows, about, TEXT);
        let mut from = "";
        for (at, row) in self.in_order().enumerate() {
            if row.from != from {
                from = &row.from;
                let first = sheet.rows.len();
                sheet.rows.push(Line::default());
                say(&mut sheet.rows, &text::exact(from), TEXT.bold());
                sheet.rows.push(Line::default());
                sheet.apart.extend(first..sheet.rows.len());
            }
            sheet.choices.push(sheet.rows.len());
            row.rows(width, &mut sheet.rows);
            if let Some(said) = said.filter(|_| at == marked) {
                let indent = Line::new(&" ".repeat(WORDS), TEXT);
                wrap(&Line::new(&text::exact(said), ACCENT.bold()), width, &indent, &indent, &mut sheet.rows);
            }
            if at == marked && row.can_go {
                sheet.keys.push(('x', "remove"));
            }
        }
        sheet.keys.insert(0, ('a', "add"));
        sheet.keys.extend((!self.removed.is_empty()).then_some(('u', "put back")));
        sheet
    }

    /// Those of one file together, the files as their first rule comes.
    pub fn in_order(&self) -> impl Iterator<Item = &RuleRow> {
        let mut files: Vec<&str> = Vec::new();
        for row in &self.rows {
            if !files.contains(&&*row.from) {
                files.push(&row.from);
            }
        }
        files.into_iter().flat_map(|from| self.rows.iter().filter(move |row| row.from == from))
    }
}

impl RuleRow {
    fn rows(&self, width: usize, out: &mut Vec<Line>) {
        let (word, style) = self.does.look();
        let first = Line::new(&format!("{word:<WORDS$}"), style);
        let indent = Line::new(&" ".repeat(WORDS), TEXT);
        let mut line = Line::new(&text::exact(&self.rule), TEXT);
        if self.line > 0 {
            line.push(&format!("   line {}", self.line), SOFT);
        }
        wrap(&line, width, &first, &indent, out);
        if let Some(problem) = &self.problem {
            wrap(&Line::new(&text::exact(problem), WARN), width, &indent, &indent, out);
        }
    }
}

impl Adding {
    pub fn new() -> Self {
        Self { field: Field::default(), step: Step::Words, does: RuleDoes::Allows, problem: None }
    }

    fn sheet(&self, width: usize) -> Sheet {
        let mut sheet = Sheet::default();
        let none = Line::default();
        let say = |rows: &mut Vec<Line>, words: &str, style: Style| {
            wrap(&Line::new(words, style), width, &none, &none, rows);
        };
        if let Some(problem) = &self.problem {
            let first = Line::new(&format!("{} ", signs::NEEDS_YOU.0), signs::NEEDS_YOU.1);
            wrap(
                &Line::new(&text::exact(problem), TEXT),
                width,
                &first,
                &Line::new("  ", TEXT),
                &mut sheet.rows,
            );
            sheet.rows.push(Line::default());
        }
        let labels: Vec<&str> = match self.step {
            Step::Words => {
                say(&mut sheet.rows, "A rule names a tool, and in brackets what it is about:", TEXT);
                sheet.rows.push(Line::default());
                for (rule, about) in [
                    ("Bash(npm test:*)", "commands that start with npm test"),
                    ("Edit(docs/**)", "changes to files in docs"),
                    ("Read(~/notes/**)", "reading in a folder outside the project"),
                    ("WebFetch(domain:example.com)", "pages of a site"),
                ] {
                    let mut line = Line::new(&format!("{rule:<31}"), TEXT);
                    line.push(about, SOFT);
                    wrap(&line, width, &none, &Line::new("  ", TEXT), &mut sheet.rows);
                }
                return sheet;
            }
            Step::Does => DOES.iter().map(|(_, label)| *label).collect(),
            Step::Place => PLACES.iter().map(|(_, label)| *label).collect(),
        };
        // All of it, because this is what will count.
        let mut line = Line::new(&text::exact(self.field.text().trim()), TEXT.bold());
        if self.step == Step::Place {
            line.push(&format!("   {}", self.does.word()), self.does.look().1);
        }
        wrap(&line, width, &none, &none, &mut sheet.rows);
        sheet.rows.push(Line::default());
        for label in labels {
            sheet.choices.push(sheet.rows.len());
            sheet.rows.push(Line::new(&text::shorten(label, width), TEXT));
        }
        sheet.enter = if self.step == Step::Place { "write it" } else { "choose" };
        sheet
    }
}
