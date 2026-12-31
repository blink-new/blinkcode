//! What fills the conversation: one bar, what it is made of, and what can be done about it.

use blinkcode_protocol::{
    ToolCall,
    report::{ContextKind, ContextPart, ContextReport},
};

use super::{
    bar::bar,
    signs::{GAP, POINT},
};
use crate::{
    format,
    meter::Meter,
    style::{ACCENT, SOFT, Style, TEXT},
    text::{self, Line, wrap},
    transcript,
};

/// The column that says what a row is about, with the space after it.
const NAMES: usize = 16;
const NARROW_NAMES: usize = 14;
/// Of each group so many are named, and none with more columns than this.
const NAMED: usize = 3;
const LONGEST: usize = 40;
/// More advice than this is no advice.
const ADVICE: usize = 3;
/// More parts than this say nothing more.
const PARTS: usize = 200;
/// `9.1k`, and the longest one there is.
const NUMBER: usize = 5;

/// What stands on the page. The bar is there at once, and the rest when the agent has looked.
#[derive(Debug, Default)]
pub struct Context {
    pub report: Option<ContextReport>,
    /// Every part by its name, in place of the overview.
    pub has_details: bool,
}

/// All rows of the page below its title. `folders` are the names of the one where the session works, and
/// `is_busy` says that the agent looks only before its next step.
pub fn rows(context: &Context, meter: &Meter, folders: [&str; 2], is_busy: bool, width: usize) -> Vec<Line> {
    let page = Page { folders, width, names: if width < 60 { NARROW_NAMES } else { NAMES } };
    let Some(report) = &context.report else {
        let mut out = page.how_full(meter.context, meter.window, None, false);
        let words = if is_busy { "Context appears after this step" } else { "…" };
        out.extend([Line::default(), Line::new(words, SOFT)]);
        return out;
    };
    if context.has_details {
        return page.every_part(report);
    }
    let mut out = page.how_full(report.used, report.window, report.summary_at, report.is_estimate);
    // The bar above is a share of the window, and these are shares of what is used of it.
    let mut heading = Line::new(&format!("{:<1$}", "Context", page.names), TEXT.bold());
    heading.push(&format!("% of the {} in use", format::count(report.used)), SOFT);
    out.extend([Line::default(), cut(heading, width)]);
    out.extend(groups(report).iter().map(|group| page.group(group, report.used)));
    out.extend(page.starting(report));
    if !report.advice.is_empty() {
        out.push(Line::default());
    }
    for advice in report.advice.iter().take(ADVICE) {
        let point = Line::new(&format!("{POINT} "), SOFT);
        wrap(&page.advice(advice), width, &point, &Line::new("  ", SOFT), &mut out);
    }
    out
}

/// What belongs together for a person, the largest first.
struct Group<'a> {
    name: &'static str,
    tokens: u64,
    parts: Vec<&'a ContextPart>,
}

const OURS: &str = "Blink Code";
const SERVERS: &str = "MCP servers";

fn name_of(kind: ContextKind) -> &'static str {
    match kind {
        ContextKind::Result => "Tool results",
        ContextKind::Prompts | ContextKind::Answers | ContextKind::Thinking | ContextKind::Summary => {
            "Conversation"
        }
        ContextKind::Attachment | ContextKind::Pictures => "Attached",
        ContextKind::Instructions | ContextKind::Notes => "Instructions",
        ContextKind::Skill | ContextKind::Skills => "Skills",
        ContextKind::Server => SERVERS,
        ContextKind::Program | ContextKind::Tool | ContextKind::Facts => OURS,
    }
}

fn groups(report: &ContextReport) -> Vec<Group<'_>> {
    let mut groups: Vec<Group<'_>> = Vec::new();
    for part in &report.parts {
        let name = name_of(part.kind);
        match groups.iter_mut().find(|group| group.name == name) {
            Some(group) => {
                group.tokens += part.tokens;
                group.parts.push(part);
            }
            None => groups.push(Group { name, tokens: part.tokens, parts: vec![part] }),
        }
    }
    groups.sort_by_key(|group| std::cmp::Reverse(group.tokens));
    groups
}

struct Page<'a> {
    folders: [&'a str; 2],
    width: usize,
    names: usize,
}

impl Page<'_> {
    /// `In use   ███░░░░░   38% full`, and the numbers below it.
    fn how_full(&self, used: u64, window: u64, summary_at: Option<u64>, is_estimate: bool) -> Vec<Line> {
        if window == 0 {
            // Nothing was sent yet, so nobody knows how much fits.
            return vec![self.named("In use", &Line::new("…", SOFT))];
        }
        let share = (used as f64 / window as f64).min(1.0);
        let bar = bar(share, "full", self.width.saturating_sub(self.names));
        let numbers = [
            ((if is_estimate { "about " } else { "" }).to_owned(), SOFT),
            (format!("{} of {}", format::count(used), format::count(window)), TEXT),
            (summary_at.map(|at| format!(", summarized at {}", format::count(at))).unwrap_or_default(), SOFT),
        ];
        vec![self.named("In use", &bar), self.fitting(Line::default(), &numbers)]
    }

    /// `Instructions     6.1k   44%   AGENTS.md 4.5k, ~/.claude/CLAUDE.md 1.6k`
    fn group(&self, group: &Group<'_>, used: u64) -> Line {
        let share = group.tokens as f64 * 100.0 / used.max(1) as f64;
        let share = if share < 1.0 { "<1%".to_owned() } else { format!("{share:.0}%") };
        let mut line = Line::new(&format!("{:>NUMBER$}", format::count(group.tokens)), TEXT);
        line.push(&format!("{GAP}{share:>4}{GAP}"), SOFT);
        let named = |(at, part): (usize, &&ContextPart)| {
            let comma = if at == 0 { "" } else { ", " };
            let tokens = if group.parts.len() == 1 {
                String::new()
            } else {
                format!(" {}", format::count(part.tokens))
            };
            (format!("{comma}{}{tokens}", self.label(part, LONGEST)), SOFT)
        };
        let largest = if group.name == OURS {
            // Nobody can do anything about each of them.
            let tools = group.parts.iter().filter(|part| part.kind == ContextKind::Tool).count();
            vec![(format!("instructions and {}", format::plural(tools, "tool", "tools")), SOFT)]
        } else {
            group.parts.iter().enumerate().take(NAMED).map(named).collect()
        };
        let mut row = Line::new(&format!("{:<1$}", group.name, self.names), SOFT);
        row.push_line(&line);
        self.fitting_behind(row, &largest)
    }

    /// `MCP servers        …          github is starting`: what nobody can count yet.
    fn starting(&self, report: &ContextReport) -> Option<Line> {
        let all: Vec<_> = report.starting.iter().map(|name| text::exact(name)).collect();
        let words = match &*all {
            [] => return None,
            [one] => format!("{one} is starting"),
            all if all.len() <= NAMED => format!("{} are starting", all.join(", ")),
            all => format!("{} servers are starting", all.len()),
        };
        let names = self.names;
        let row = format!("{SERVERS:<names$}{:>NUMBER$}{GAP}    {GAP}", "…");
        let row = Line::new(&row, SOFT);
        Some(self.fitting_behind(row, &[(words, SOFT)]))
    }

    /// Every part, the largest first.
    fn every_part(&self, report: &ContextReport) -> Vec<Line> {
        let row = |part: &ContextPart| {
            let mut line = Line::new(&format!("{:>NUMBER$}{GAP}", format::count(part.tokens)), TEXT);
            line.push(&format!("{:<1$}", name_of(part.kind), self.names), SOFT);
            line.push(&self.label(part, self.width.saturating_sub(line.width()).max(1)), TEXT);
            cut(line, self.width)
        };
        let names = self.names;
        let starting = |name: &String| {
            let row = format!("{:>NUMBER$}{GAP}{SERVERS:<names$}{} is starting", "…", text::exact(name));
            cut(Line::new(&row, SOFT), self.width)
        };
        // Those stand above a long list, where they are seen.
        let mut out: Vec<Line> = report.starting.iter().map(starting).collect();
        out.extend(report.parts.iter().take(PARTS).map(row));
        let rest = report.parts.get(PARTS..).unwrap_or_default();
        if !rest.is_empty() {
            let tokens = rest.iter().map(|part| part.tokens).sum();
            let words = format::plural(rest.len(), "smaller part", "smaller parts");
            out.push(Line::new(&format!("{:>NUMBER$}{GAP}{words}", format::count(tokens)), SOFT));
        }
        out
    }

    /// What a part is called, with the words that calls have in the conversation.
    fn label(&self, part: &ContextPart, room: usize) -> String {
        let name = self.near(&text::exact(&part.name).replace('\n', " "));
        let words = match part.kind {
            _ if name.is_empty() => part.kind.words().to_owned(),
            ContextKind::Result => as_in_the_conversation(&name),
            _ => name,
        };
        // Of a path the end says more, and of a command the beginning.
        if words.split(' ').count() > 2 {
            text::shorten(&words, room).into_owned()
        } else {
            text::shorten_middle(&words, room).into_owned()
        }
    }

    /// What stands between backticks is something to type.
    fn advice(&self, advice: &str) -> Line {
        let mut line = Line::default();
        for (at, words) in self.near(&text::exact(advice)).split('`').enumerate() {
            line.push(words, if at % 2 == 1 { ACCENT } else { SOFT });
        }
        line
    }

    /// Nobody needs to read the folder they are in.
    fn near(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for folder in self.folders.iter().filter(|folder| !folder.is_empty()) {
            for slash in ['/', '\\'] {
                text = text.replace(&format!("{folder}{slash}"), "");
            }
        }
        text
    }

    fn named(&self, name: &str, words: &Line) -> Line {
        let mut line = Line::new(&format!("{name:<0$}", self.names), SOFT);
        line.push_line(words);
        cut(line, self.width)
    }

    fn fitting(&self, words: Line, parts: &[(String, Style)]) -> Line {
        self.fitting_behind(self.named("", &words), parts)
    }

    /// Each part stands there whole or not at all.
    fn fitting_behind(&self, mut line: Line, parts: &[(String, Style)]) -> Line {
        for (part, style) in parts {
            if line.width() + text::width(part) > self.width {
                break;
            }
            line.push(part, *style);
        }
        cut(line, self.width)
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
