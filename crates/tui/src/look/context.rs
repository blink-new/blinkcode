//! What fills the context window: a map of it, what each color is, what is in the marked part, and what can be done
//! about it.

use std::cmp::Reverse;

use blinkcode_protocol::{
    ToolCall,
    report::{ContextHint, ContextKind, ContextPart, ContextReport},
};

use super::{
    bar::{NEARLY, percent},
    map::{Cells, Map, Part},
    signs::{GAP, POINT},
};
use crate::{
    areas::{Area, Hit},
    format,
    meter::Meter,
    page::Sheet,
    style::{ACCENT, Paper, SOFT, TEXT, Tint, WARN},
    text::{self, Line},
    theme::Depth,
    transcript,
};

/// `9.1k`, and the longest one there is.
const NUMBER: usize = 5;
/// The largest map: so many squares say which share something has, and are still squares.
const LARGE: Map = Map { cells: Cells::Large, cols: 20, rows: 10 };
/// Of small cells more stand in a row, and fewer than these are no map.
const MOST_COLS: usize = 24;
const LEAST_COLS: usize = 5;
/// From the map to the names. The ground of the marked one begins there.
const BETWEEN: usize = 2;
/// Below this width names are short, and below the other one the map stands over them.
const NARROW: usize = 60;
const TINY: usize = 42;
/// More of the largest parts than this is a list, which is one key away.
const LARGEST: usize = 6;
const LEAST: usize = 3;
/// More advice than this is no advice.
const ADVICE: usize = 2;
/// More parts than this say nothing more.
const PARTS: usize = 200;

/// What stands on the page. The numbers of the last time are there at once, and the new ones when the agent has looked.
#[derive(Debug, Default)]
pub struct Context {
    pub report: Option<ContextReport>,
    /// The choice whose parts are all shown, in place of the map.
    pub list: Option<usize>,
    /// The agent was asked, and hasn't answered yet.
    pub is_asked: bool,
    /// The conversation is being summarized.
    pub is_summarizing: bool,
    /// Why the last summary didn't work.
    pub why_not: Option<String>,
}

/// What `c` says before it does it.
pub const SURE: &str = "c again summarizes the conversation. To undo it later: esc esc";

/// What the page needs to know besides its report.
pub struct Around<'a> {
    pub meter: &'a Meter,
    /// The names of the folder where the session works.
    pub folders: [&'a str; 2],
    /// The agent looks only before its next step.
    pub is_busy: bool,
    /// `c` was pressed once, and the next one summarizes.
    pub is_sure: bool,
    pub depth: Depth,
    /// Signs in two rows touch each other, so that a cell can go over both.
    pub rows_join: bool,
    /// Columns and rows.
    pub room: (usize, usize),
}

/// All of the page below its title. Choice 0 is the whole window, and the others are the kinds.
pub fn sheet(context: &Context, marked: usize, around: &Around<'_>) -> Sheet {
    let (width, height) = around.room;
    let none;
    let report = match &context.report {
        Some(report) => report,
        None => {
            none = ContextReport {
                model: String::new(),
                window: around.meter.window,
                summary_at: None,
                used: around.meter.context,
                is_estimate: false,
                parts: Vec::new(),
                starting: Vec::new(),
                advice: Vec::new(),
            };
            &none
        }
    };
    let page = Page {
        report,
        is_known: context.report.is_some(),
        folders: around.folders,
        cells: Cells::small(around.depth),
        width,
    };
    match context.list {
        Some(choice) => Sheet { rows: page.whole_list(tint_of(choice)), ..Sheet::default() },
        None => page.overview(context, tint_of(marked), around, height),
    }
}

/// The kind behind a choice. `None` is all of them.
fn tint_of(choice: usize) -> Option<Tint> {
    Tint::ALL.get(choice.checked_sub(1)?).copied()
}

fn name_of(tint: Tint) -> &'static str {
    match tint {
        Tint::Program => "Blink Code",
        Tint::Tools => "Tools",
        Tint::Servers => "MCP servers",
        Tint::Instructions => "Instructions",
        Tint::Skills => "Skills",
        Tint::Conversation => "Conversation",
        Tint::Results => "Tool results",
        Tint::Pictures => "Pictures",
    }
}

fn kind_of(kind: ContextKind) -> Tint {
    match kind {
        ContextKind::Program | ContextKind::Facts => Tint::Program,
        ContextKind::Tool => Tint::Tools,
        ContextKind::Server => Tint::Servers,
        ContextKind::Instructions | ContextKind::Notes => Tint::Instructions,
        ContextKind::Skill | ContextKind::Skills => Tint::Skills,
        ContextKind::Prompts
        | ContextKind::Answers
        | ContextKind::Thinking
        | ContextKind::Summary
        | ContextKind::Attachment => Tint::Conversation,
        ContextKind::Result => Tint::Results,
        ContextKind::Pictures => Tint::Pictures,
    }
}

/// One of the largest parts, as it stands in its row.
struct Item {
    tint: Tint,
    /// `None` while nobody can count it.
    tokens: Option<u64>,
    label: String,
    note: String,
}

struct Page<'a> {
    report: &'a ContextReport,
    /// The agent has looked. Until then only the meter says how much there is.
    is_known: bool,
    folders: [&'a str; 2],
    cells: Cells,
    width: usize,
}

impl Page<'_> {
    fn overview(&self, context: &Context, marked: Option<Tint>, around: &Around<'_>, height: usize) -> Sheet {
        let hints = self.hints(context, around.is_sure);
        let has_air = height >= 24;
        let (names, width) = self.legend_widths();
        let (_, kept) = self.left();
        let count = Tint::ALL.len() + 1 + usize::from(kept > 0) + usize::from(has_air);
        let map = self.map(width, count, around);
        let legend = Legend { rows: self.legend(marked, names, has_air), width };
        let (drawn, areas) = map.draw(&self.shares(), marked);

        let mut rows = vec![self.headline()];
        rows.extend(has_air.then(Line::default));
        let top = rows.len();
        // Where there is no room beside each other, the map stands over its names.
        let is_beside = self.width >= TINY;
        let (from, names) = if is_beside { (map.width() + BETWEEN, top) } else { (0, top + drawn.len()) };
        let mut sheet = Sheet { marks_itself: true, choices: vec![0], ..Sheet::default() };
        sheet.choices.extend((0..Tint::ALL.len()).map(|at| names + at));
        sheet.areas.push(Area::new(0, 0..self.width, Hit::Choice(0)));
        sheet.areas.extend(areas.into_iter().map(|area| area.moved(0, top)));
        let legend_cols = from..from + legend.width;
        let of_kind = |at| Area::new(names + at, legend_cols.clone(), Hit::Choice(at + 1));
        sheet.areas.extend((0..Tint::ALL.len()).map(of_kind));
        if is_beside {
            let mut names = legend.rows.into_iter();
            let mut drawn = drawn.into_iter();
            for _ in 0..map.height().max(names.len()) {
                let mut line = drawn.next().unwrap_or_default();
                line.push(&" ".repeat(from - line.width()), TEXT);
                line.push_line(&names.next().unwrap_or_default());
                rows.push(line);
            }
        } else {
            rows.extend(drawn.into_iter().chain(legend.rows));
        }

        // What is below keeps its place, whatever is marked.
        let left = height.saturating_sub(rows.len());
        let advice = hints.len().min(ADVICE).min(left.saturating_sub(LEAST + 3));
        // In the lowest window the mark beside the names is title enough.
        let has_title = left > 2;
        let above = 1 + usize::from(has_title);
        let room = left.saturating_sub(above + if advice > 0 { advice + 1 } else { 0 }).min(LARGEST);
        let items = self.items(marked);
        if room > 0 {
            rows.push(Line::default());
            rows.extend(has_title.then(|| self.title(marked, items.len(), room, around.is_busy)));
            let shown = items.iter().take(room).map(|item| self.row(item));
            rows.extend(shown.chain(std::iter::repeat_with(Line::default)).take(room));
        }
        if items.len() > room {
            sheet.enter = "show all";
        }
        if advice > 0 {
            rows.push(Line::default());
            rows.extend(hints.iter().take(advice).cloned().map(|hint| cut(hint, self.width)));
        }
        if self.can_be_summarized() && !context.is_summarizing {
            // It has its key in the row that says how much room that makes.
            let is_told = advice > 0 && hints.first().is_some_and(|hint| hint.text.starts_with("c "));
            sheet.keys.push(('c', if is_told { "" } else { "summarize" }));
        }
        sheet.rows = rows;
        sheet
    }

    /// `190k of 1M used   19%`
    fn headline(&self) -> Line {
        let ContextReport { used, window, is_estimate, .. } = *self.report;
        if window == 0 {
            // Nothing was sent yet, so nobody knows how much fits.
            return Line::new("…", SOFT);
        }
        let mut line = Line::new(if is_estimate { "about " } else { "" }, SOFT);
        line.push(&format!("{} of {} used", format::count(used), format::count(window)), TEXT.bold());
        let share = (used as f64 / window as f64).min(1.0);
        line.push(&format!("{GAP}{}", percent(share)), if share >= NEARLY { WARN.bold() } else { SOFT });
        let starting: Vec<_> = self.report.uncounted().map(|name| text::exact(name)).collect();
        let words = match &*starting {
            [] => String::new(),
            [one] => format!("{one} is starting"),
            [one, other] => format!("{one} and {other} are starting"),
            all => format!("{} servers are starting", all.len()),
        };
        if !words.is_empty() && line.width() + GAP.len() + text::width(&words) <= self.width {
            line.push(&format!("{GAP}{words}"), SOFT);
        }
        cut(line, self.width)
    }

    fn map(&self, legend: usize, rows: usize, around: &Around<'_>) -> Map {
        let can_be_large = around.rows_join && matches!(around.depth, Depth::Many | Depth::True);
        let needs = LARGE.height() + 2 + 2 + LEAST + 1 + ADVICE;
        if can_be_large && LARGE.width() + BETWEEN + legend <= self.width && around.room.1 >= needs {
            return LARGE;
        }
        if self.width < TINY {
            return Map { cells: self.cells, cols: self.width.div_ceil(2), rows: 2 };
        }
        let cols = self.width.saturating_sub(BETWEEN + legend).div_ceil(2);
        Map { cells: self.cells, cols: cols.clamp(LEAST_COLS, MOST_COLS), rows }
    }

    fn tokens_of(&self, tint: Tint) -> u64 {
        self.report.parts.iter().filter(|part| kind_of(part.kind) == tint).map(|part| part.tokens).sum()
    }

    /// The whole window, in the order of the map.
    fn shares(&self) -> Vec<(Part, u64)> {
        let (free, kept) = self.left();
        let filled = Tint::ALL.map(|tint| (Part::Filled(tint), self.tokens_of(tint)));
        filled.into_iter().chain([(Part::Free, free), (Part::Kept, kept)]).collect()
    }

    /// What is free, and what is kept so that there is room to write the summary.
    fn left(&self) -> (u64, u64) {
        let ContextReport { window, used, summary_at, .. } = *self.report;
        let end = summary_at.unwrap_or(window).min(window);
        let used = if self.is_known { used } else { 0 };
        (end.saturating_sub(used), window.saturating_sub(end.max(used)))
    }

    /// Of the names, and of whole rows.
    fn legend_widths(&self) -> (usize, usize) {
        match self.width {
            NARROW.. => (21, 40),
            TINY.. => (16, 35),
            _ => {
                let names = self.width.saturating_sub(3 + NUMBER).min(20);
                (names, names + 3 + NUMBER)
            }
        }
    }

    fn legend(&self, marked: Option<Tint>, names: usize, has_air: bool) -> Vec<Line> {
        let (free, kept) = self.left();
        let mut rows = Vec::new();
        let mut row = |part: Part, name: &str, tokens: u64, is_marked: bool| {
            let is_empty = tokens == 0;
            let is_kind = matches!(part, Part::Filled(_));
            let style = if is_kind && !is_empty { TEXT } else { SOFT };
            let mut line = Line::default();
            let is_tiny = self.width < TINY;
            if !is_tiny {
                line.push(if is_marked { " › " } else { "   " }, ACCENT.bold());
            }
            line.push_line(&if is_empty && is_kind {
                Line::new("  ", TEXT)
            } else {
                self.cells.swatch(part)
            });
            line.push(&format!(" {:<names$}", text::shorten(name, names.saturating_sub(1))), style);
            let number = if self.is_known { format::count(tokens) } else { "…".to_owned() };
            let number = if is_empty && self.is_known { "–".to_owned() } else { number };
            line.push(&format!("{number:>NUMBER$}"), style);
            if !is_tiny {
                let share = if is_empty || !self.is_known { String::new() } else { self.share(tokens) };
                line.push(&format!("{share:>7} "), SOFT);
            }
            if is_marked {
                line.restyle(0, line.text.len(), |style| style.on(Paper::Chosen));
            }
            rows.push(line);
        };
        for tint in Tint::ALL {
            row(Part::Filled(tint), name_of(tint), self.tokens_of(tint), marked == Some(tint));
        }
        let first_free = Tint::ALL.len();
        row(Part::Free, "Free", free, false);
        if kept > 0 {
            row(Part::Kept, if names > 20 { "Kept for the summary" } else { "For the summary" }, kept, false);
        }
        if has_air {
            rows.insert(first_free, Line::default());
        }
        rows
    }

    /// Of the whole window.
    fn share(&self, tokens: u64) -> String {
        let share = tokens as f64 * 100.0 / self.report.window.max(1) as f64;
        if share < 1.0 { "<1%".to_owned() } else { format!("{share:.0}%") }
    }

    /// What a kind is made of, the largest first.
    fn items(&self, marked: Option<Tint>) -> Vec<Item> {
        let is_shown = |tint: Tint| marked.is_none_or(|marked| marked == tint);
        let starting = self.report.uncounted().filter(|_| is_shown(Tint::Servers)).map(|name| Item {
            tint: Tint::Servers,
            tokens: None,
            label: text::exact(name).into_owned(),
            note: "starting".to_owned(),
        });
        let parts = self.report.parts.iter().filter(|part| is_shown(kind_of(part.kind))).map(|part| Item {
            tint: kind_of(part.kind),
            tokens: Some(part.tokens),
            label: self.label(part),
            note: note(part),
        });
        let mut items: Vec<Item> = parts.chain(starting).collect();
        if marked.is_some() {
            // What nobody can count yet stands above a long list, where it is seen.
            items.sort_by_key(|item| Reverse(item.tokens.unwrap_or(u64::MAX)));
        }
        items
    }

    fn title(&self, marked: Option<Tint>, count: usize, room: usize, is_busy: bool) -> Line {
        let mut line = Line::new(marked.map_or("Largest", name_of), TEXT.bold());
        let words = match count {
            _ if !self.is_known => if is_busy { "after this step" } else { "…" }.to_owned(),
            0 => "none".to_owned(),
            _ if count > room && marked.is_some() => format!("{count} in all"),
            _ => String::new(),
        };
        if !words.is_empty() {
            line.push(&format!("{GAP}{words}"), SOFT);
        }
        cut(line, self.width)
    }

    /// `■   24k   Read src/checkout/discounts.rs   3 times`
    fn row(&self, item: &Item) -> Line {
        let mut line = self.cells.swatch(Part::Filled(item.tint));
        let tokens = item.tokens.map_or_else(|| "…".to_owned(), format::count);
        line.push(&format!("{tokens:>0$}{GAP}", NUMBER + 1), TEXT);
        let note = if item.note.is_empty() { String::new() } else { format!("{GAP}{}", item.note) };
        let left = self.width.saturating_sub(line.width());
        // A name that is cut to nothing helps nobody.
        let note = if text::width(&note) + 12 > left { String::new() } else { note };
        line.push(&fitted(&item.label, left - text::width(&note)), TEXT);
        line.push(&note, SOFT);
        cut(line, self.width)
    }

    /// Every part of a kind, or of all of them.
    fn whole_list(&self, tint: Option<Tint>) -> Vec<Line> {
        let items = self.items(tint);
        let tokens = tint.map_or(self.report.used, |tint| self.tokens_of(tint));
        let mut heading = Line::new(tint.map_or("Everything", name_of), TEXT.bold());
        heading.push(&format!("{GAP}{}{GAP}{}", format::count(tokens), self.share(tokens)), SOFT);
        let mut out = vec![cut(heading, self.width), Line::default()];
        out.extend(items.iter().take(PARTS).map(|item| self.row(item)));
        let rest = items.get(PARTS..).unwrap_or_default();
        if !rest.is_empty() {
            let tokens = rest.iter().filter_map(|item| item.tokens).sum();
            let words = format::plural(rest.len(), "smaller part", "smaller parts");
            out.push(Line::new(&format!("  {:>1$}{GAP}{words}", format::count(tokens), NUMBER + 1), SOFT));
        }
        out
    }

    fn can_be_summarized(&self) -> bool {
        let is_said = |part: &ContextPart| matches!(part.kind, ContextKind::Answers | ContextKind::Result);
        self.report.parts.iter().any(is_said)
    }

    /// What can be done, each with its key.
    fn hints(&self, context: &Context, is_sure: bool) -> Vec<Line> {
        let point = |words: String| {
            let mut line = Line::new(&format!("{POINT} "), SOFT);
            line.push_line(&Line::with_code(&words, SOFT));
            line
        };
        let file = |name: &str| {
            let name = self.near(&text::exact(name));
            text::shorten_middle(name.split_once(' ').map_or(&*name, |(_, file)| file), 40).into_owned()
        };
        let mut hints = Vec::new();
        if context.is_summarizing {
            hints.push(point("Summarizing the conversation …".to_owned()));
        } else if is_sure {
            let mut line = Line::new("c", ACCENT.bold());
            line.push(&SURE[1..], TEXT);
            hints.push(line);
        } else if let Some(why) = &context.why_not {
            hints.push(Line::new(
                &format!("{POINT} No summary. {}", text::prose(&why.replace('\n', " "))),
                WARN,
            ));
        }
        for hint in self.report.hints() {
            hints.push(match hint {
                ContextHint::Summary(_) if context.is_summarizing || is_sure => continue,
                ContextHint::Summary(room) => {
                    let mut line = Line::new("c ", ACCENT.bold());
                    line.push(
                        &format!("summarizes now and makes about {} of room", format::count(room)),
                        SOFT,
                    );
                    line
                }
                ContextHint::Unused(ContextPart { name, tokens, .. }) => {
                    let (name, tokens) = (text::exact(name), format::count(*tokens));
                    point(format!("{name} takes {tokens} and wasn't used. Switch it off in `/mcp`"))
                }
                ContextHint::Again(ContextPart { name, tokens, count, .. }) => point(format!(
                    "{} was read {count} times and takes {}",
                    file(name),
                    format::count(*tokens)
                )),
                ContextHint::Long(ContextPart { name, tokens, .. }) => {
                    let name = text::shorten_middle(&self.near(&text::exact(name)), 40).into_owned();
                    point(format!("{name} is long: {} with every request", format::count(*tokens)))
                }
            });
        }
        hints
    }

    /// What a part is called, with the words that calls have in the conversation.
    fn label(&self, part: &ContextPart) -> String {
        let name = self.near(&text::exact(&part.name).replace('\n', " "));
        match part.kind {
            ContextKind::Program => "Blink Code's instructions".to_owned(),
            ContextKind::Facts => "Session details".to_owned(),
            ContextKind::Skills => "Your skills".to_owned(),
            _ if name.is_empty() => {
                let words = part.kind.words();
                let (first, rest) = words.split_at(words.len().min(1));
                format!("{}{rest}", first.to_uppercase())
            }
            ContextKind::Result => as_in_the_conversation(&name),
            _ => name,
        }
    }

    /// Nobody needs to read the folder they are in. On a Mac `/tmp` and `/var` lead to `/private`, so a folder there has
    /// two names, and the model may use the other one.
    fn near(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for folder in self.folders.iter().filter(|folder| !folder.is_empty()) {
            let folder = folder.strip_prefix("/private").unwrap_or(folder);
            for name in [&*format!("/private{folder}"), folder] {
                for slash in ['/', '\\'] {
                    text = text.replace(&format!("{name}{slash}"), "");
                }
            }
        }
        text
    }
}

/// The names beside the map, all of one width.
struct Legend {
    rows: Vec<Line>,
    width: usize,
}

fn note(part: &ContextPart) -> String {
    let count = part.count as usize;
    match part.kind {
        ContextKind::Server if count > 0 => {
            let tools = format::plural(count, "tool", "tools");
            if part.is_unused { format!("{tools}, not used") } else { tools }
        }
        ContextKind::Result if count > 1 => format!("{count} times"),
        // Whoever never used one asks why they cost something.
        ContextKind::Skills if count > 0 => {
            format!("{}, read when used", format::plural(count, "name", "names"))
        }
        ContextKind::Facts => "date, folder, Git, agents".to_owned(),
        ContextKind::Pictures if count > 1 => format!("{count} of them"),
        _ => String::new(),
    }
}

/// Of a path the end says more, and of a command the beginning.
fn fitted(words: &str, room: usize) -> String {
    if words.split(' ').count() > 2 {
        text::shorten(words, room).into_owned()
    } else {
        text::shorten_middle(words, room).into_owned()
    }
}

/// `Bash cargo test` is `Run cargo test` everywhere else on the screen.
fn as_in_the_conversation(name: &str) -> String {
    let (tool, about) = name.split_once(' ').unwrap_or((name, ""));
    let call = ToolCall { id: String::new(), name: tool.to_owned(), arguments: "{}".to_owned() };
    let (verb, object) = transcript::describe(&call, "", "");
    match (&*verb, tool.starts_with("mcp__")) {
        // A command the person ran themselves has no tool before it.
        ("Use", false) => format!("Run {name}"),
        ("Use", true) => format!("Use {object} {about}").trim_end().to_owned(),
        _ => format!("{verb} {about}").trim_end().to_owned(),
    }
}

fn cut(line: Line, width: usize) -> Line {
    if line.width() > width { line.slice(0, text::byte_at(&line.text, width)) } else { line }
}
