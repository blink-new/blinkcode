//! What stands in the conversation: a prompt, a thought, a call with what it printed, steps, notes.

use blinkcode_protocol::event::{Todo, TodoStatus};

use super::{
    frame::{self, ledger},
    signs::{self, VERBS, WIDE_OUTPUT},
};
use crate::{
    format,
    printed::{Hidden, Printed},
    receipt,
    style::{ACCENT, BAD, Paper, SOFT, Style, TEXT},
    text::{self, Line, wrap},
    transcript::{Body, Calls, Detail, Fold, State, Tool},
};

/// Rows of a change that are shown before it has to be opened.
pub const DIFF_PREVIEW: usize = 24;
/// Rows of a failed command that are shown without opening it.
pub const FAILURE_PREVIEW: usize = 6;
/// Rows of what a running command prints that are shown under it.
pub const LIVE_PREVIEW: usize = 3;
/// Of a command that the person ran.
pub const OWN_PREVIEW: usize = 16;
/// So many of them are its first ones: `git log` has the newest at the top.
const OWN_FIRST: usize = 5;
/// Changed lines that stay of a large change when its turn is over.
pub const FOLDED_PREVIEW: usize = 8;
/// Rows of an opened block. Longer output has its own view.
pub const MAX_OPEN: usize = 400;

/// Blank rows between two things. Calls stand together, unless one is open.
pub fn gap(before: &Body, height: usize, next: &Body) -> usize {
    match (before, next) {
        (Body::Tool(_) | Body::Thinking { .. }, Body::Tool(_) | Body::Thinking { .. }) => {
            usize::from(height > 1)
        }
        _ => 1,
    }
}

/// Behind what the person has said.
const BAND: Style = TEXT.on(Paper::Field);

impl Body {
    /// An answer draws itself, because it grows while one looks.
    pub fn rows(&self, width: usize, all: bool, out: &mut Vec<Line>) {
        match self {
            Self::Prompt { text, images, told, open, .. } => {
                let text = text::prose(text);
                let (first, none) = (out.len(), Line::default());
                for line in text.trim_end().split('\n') {
                    wrap(&Line::new(line, TEXT.bold()).with_fill(BAND), width, &none, &none, out);
                }
                if *images > 0 {
                    let images = format::plural(*images, "image", "images");
                    out.push(Line::new(&images, SOFT).with_fill(BAND));
                }
                out[first].sign = Some(signs::SAID);
                for told in told.iter().filter(|_| *open && all) {
                    out.push(Line::new("Sent to the model", SOFT));
                    let indent = Line::new("  ", TEXT);
                    for line in text::prose(told).split('\n') {
                        wrap(&Line::new(line, SOFT), width, &indent, &indent, out);
                    }
                }
            }
            Self::Answer(_) => {}
            Self::Thinking { text, took, open, .. } => {
                let is_open = open.unwrap_or(all);
                let gist = text::prose(text);
                let gist = gist.trim().rsplit(". ").next().unwrap_or("").replace('\n', " ");
                let verb = if took.is_some() { "Thought" } else { "Thinking" };
                let mut result = Line::default();
                if let Some(ms) = took.filter(|ms| *ms > 0) {
                    result.push(&format::took(ms), SOFT);
                }
                out.push(ledger(verb, SOFT, if is_open { "" } else { &gist }, SOFT.italic(), &result, width));
                if is_open {
                    let indent = frame::indent();
                    for line in text::prose(text.trim()).split('\n') {
                        wrap(&Line::new(line, SOFT.italic()), width, &indent, &indent, out);
                    }
                }
            }
            Self::Tool(tool) => tool.rows(width, all, out),
            Self::Receipt { receipt, ms, open, is_told, .. } => {
                receipt::rows(receipt, *ms, (open.unwrap_or(all), *is_told), width, out)
            }
            Self::Counted { count, .. } => out.push(counted(*count)),
            Self::Todos(todos) => todos.iter().for_each(|todo| step_rows(todo, width, out)),
            Self::Note { text, style } => {
                for line in text::prose(text).split('\n') {
                    wrap(&Line::new(line, *style), width, &Line::default(), &Line::default(), out);
                }
            }
        }
    }
}

impl Tool {
    /// How many rows are shown until somebody opens it all the way.
    fn limit(&self, usual: usize, all: bool) -> usize {
        match self.open {
            _ if all => usize::MAX,
            Some(true) => MAX_OPEN,
            _ if self.is_own => OWN_PREVIEW,
            _ => usual,
        }
    }

    /// Before what it printed. Under the person's own command it stands on the same edge, and in a narrow
    /// window under the agent's too.
    pub fn margin(&self, width: usize) -> Line {
        if self.is_own || width < WIDE_OUTPUT { Line::default() } else { frame::indent() }
    }

    /// Its rows say how many more there are.
    pub fn is_cut(&self, all: bool) -> bool {
        self.is_open(all)
            && match &self.detail {
                Detail::None => false,
                Detail::Diff(diff) => diff.len() > self.limit(DIFF_PREVIEW, all).saturating_add(2),
                Detail::Output(printed) => match printed.before(self.limit(FAILURE_PREVIEW, all)) {
                    Hidden::Nothing | Hidden::Lines(1) => false,
                    Hidden::Lines(_) | Hidden::Many => true,
                },
            }
    }

    /// All of it, for a page of its own. A long line goes on in the next row.
    pub fn whole(&self, width: usize, out: &mut Vec<Line>) {
        let none = Line::default();
        if text::width(&self.title()) + self.result.width() + 3 > width {
            // The title has no room for all of it.
            wrap(&Line::new(&text::exact(&self.object), SOFT), width, &none, &none, out);
            out.push(Line::default());
        }
        match &self.detail {
            Detail::None => {}
            Detail::Diff(diff) => diff.rows(width, usize::MAX, out),
            Detail::Output(printed) => {
                let text = printed.text.trim_end();
                let what = match printed.before(text.matches('\n').count() + 1) {
                    Hidden::Nothing => None,
                    Hidden::Lines(count) => Some(format::plural(count, "line", "lines") + " before this"),
                    Hidden::Many => Some("The lines before this".to_owned()),
                };
                if let Some(what) = what {
                    let place = match printed.file() {
                        Some(file) => format!("in {file}"),
                        None if printed.has_hole() => "not kept".to_owned(),
                        None => "only in the session's file".to_owned(),
                    };
                    out.extend([Line::new(&format!("{what} are {place}"), SOFT), Line::default()]);
                }
                for line in text::output(text).split('\n') {
                    wrap(&Line::new(line, TEXT), width, &none, &none, out);
                }
            }
        }
    }

    pub fn rows(&self, width: usize, all: bool, out: &mut Vec<Line>) {
        let verb_style = match self.state {
            State::Running { .. } => ACCENT.bold(),
            State::Failed => BAD,
            State::Waiting | State::Done => SOFT,
        };
        if self.is_own {
            // The person's own words, as a prompt is.
            let room = width.saturating_sub(self.result.width() + 2);
            let mut line = Line::new(&text::shorten(&self.object, room), TEXT.bold());
            line.push(&" ".repeat(width.saturating_sub(line.width() + self.result.width())), TEXT);
            line.push_line(&self.result);
            out.push(line.with_fill(BAND).with_sign(signs::OWN_COMMAND));
        } else {
            let mut result = self.result.clone();
            if self.fold == Fold::ToARow && !self.is_open(all) {
                result.push_line(&to_diff());
            }
            out.push(ledger(&self.verb, verb_style, &self.object, TEXT, &result, width));
            let is_cut = VERBS + text::width(&self.object) + self.result.width() + 2 > width;
            if is_cut && (all || self.open == Some(true)) {
                let whole = Line::new(&text::exact(&self.object), SOFT);
                wrap(&whole, width, &frame::indent(), &frame::indent(), out);
            }
        }
        if let (State::Running { .. }, Detail::Output(printed)) = (self.state, &self.detail) {
            let limit = self.limit(LIVE_PREVIEW, all);
            return output_rows(printed, (width, self.margin(width)), (0, limit), false, out);
        }
        if !self.is_open(all) {
            if let Detail::Diff(diff) = &self.detail
                && self.fold == Fold::ToItsBeginning
                && self.open.is_none()
            {
                diff.beginning(FOLDED_PREVIEW, width, out);
            }
            return;
        }
        match &self.detail {
            Detail::None => {}
            Detail::Diff(diff) => {
                let limit = self.limit(DIFF_PREVIEW, all);
                diff.rows(width, limit, out);
            }
            Detail::Output(printed) => {
                let limit = self.limit(FAILURE_PREVIEW, all);
                // Somebody who opened it wants its end, as before.
                let first = if self.is_own && self.open.is_none() && !all { OWN_FIRST } else { 0 };
                output_rows(printed, (width, self.margin(width)), (first, limit), true, out);
            }
        }
    }
}

impl Calls {
    pub fn row(self, width: usize) -> Line {
        let (verb, style) = if self.is_running { ("Working", ACCENT) } else { ("Worked", SOFT) };
        let result = match self.failed {
            0 => Line::default(),
            failed => Line::new(&format!("{failed} failed"), BAD),
        };
        ledger(verb, style, &format::plural(self.all, "call", "calls"), TEXT, &result, width)
    }
}

/// One step with its state.
pub fn step_rows(todo: &Todo, width: usize, out: &mut Vec<Line>) {
    let ((mark, mark_style), style) = match todo.status {
        TodoStatus::Done => (signs::DONE, SOFT),
        TodoStatus::InProgress => (signs::DOING, TEXT),
        TodoStatus::Pending => (signs::TO_DO, TEXT),
    };
    let text = Line::new(&text::prose(&todo.text).replace('\n', " "), style);
    wrap(&text, width, &Line::new(&format!("{mark} "), mark_style), &Line::new("  ", TEXT), out);
}

/// What one presses or clicks to read all of it.
pub const TO_READ: &str = "ctrl+o to read them";

/// `12 more lines    ctrl+o to read them`
pub fn more_lines(count: usize, width: usize) -> Line {
    to_read(&format!("{count} more lines"), width)
}

fn to_read(what: &str, width: usize) -> Line {
    let mut line = Line::new(what, SOFT);
    if line.width() + 4 + TO_READ.len() <= width {
        let (key, does) = TO_READ.split_at(6);
        line.push("    ", TEXT);
        line.push(key, ACCENT.bold());
        line.push(does, SOFT);
    }
    line
}

/// What one types or clicks to see the changes of a file.
pub const DIFF: &str = "/diff";
pub const BEFORE_DIFF: &str = "    ";

/// `… 18 more lines    /diff`
pub fn more_of_a_change(count: usize) -> Line {
    let mut line = Line::new(&format!("… {}", format::plural(count, "more line", "more lines")), SOFT);
    line.push_line(&to_diff());
    line
}

/// Behind a change that isn't shown, or not all of it.
fn to_diff() -> Line {
    let mut line = Line::new(BEFORE_DIFF, SOFT);
    line.push(DIFF, ACCENT.bold());
    line
}

/// The end of what a command printed, because that is where it says what went wrong, and before it the `first`
/// lines. Both together are `limit` rows.
fn output_rows(
    printed: &Printed,
    (width, indent): (usize, Line),
    (first, limit): (usize, usize),
    say_more: bool,
    out: &mut Vec<Line>,
) {
    let room = width.saturating_sub(indent.width());
    // Instead of saying that one line is hidden, it can stand there itself.
    let limit = if printed.before(limit) == Hidden::Lines(1) { limit + 1 } else { limit };
    let row = |line: &str, out: &mut Vec<Line>| {
        // No row shows more of a line than this, whatever is hidden in it.
        let most = width * 16;
        let end = (0..=most.min(line.len())).rev().find(|at| line.is_char_boundary(*at)).unwrap_or(0);
        let line = text::output(&line[..end]);
        let line = Line::new(&text::shorten(&line, room), SOFT);
        wrap(&line, width, &indent, &indent, out);
    };
    let first = if printed.before(limit) == Hidden::Nothing { Vec::new() } else { printed.first(first) };
    first.iter().for_each(|line| row(line, out));
    let kept: Vec<_> = printed.text.trim_end().rsplit('\n').take(limit - first.len()).collect();
    let more = match printed.before(kept.len()) {
        Hidden::Nothing => None,
        Hidden::Lines(count) => Some(more_lines(count.saturating_sub(first.len()), room)),
        Hidden::Many => Some(to_read("More lines", room)),
    };
    if let Some(more) = more.filter(|_| say_more) {
        let mut line = indent.clone();
        line.push_line(&more);
        out.push(line);
    }
    kept.into_iter().rev().for_each(|line| row(line, out));
}

/// `41,208 files are back`
pub fn counted(count: u64) -> Line {
    let mut line = Line::new(&format::thousands(count), TEXT.bold());
    line.push(if count == 1 { " file is back" } else { " files are back" }, TEXT);
    line.push("   /redo returns to where you were", SOFT);
    line
}
