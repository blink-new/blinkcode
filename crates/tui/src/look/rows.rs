//! What stands in the conversation: a prompt, a thought, a call with what it printed, steps, notes.

use std::borrow::Cow;

use blinkcode_protocol::event::{Todo, TodoStatus};

use super::{
    frame::{self, ledger},
    signs::{self, GAP, VERBS, WIDE_OUTPUT},
};
use crate::{
    agents::Worker,
    all_output::AllOutput,
    app::Rest,
    format,
    printed::{Hidden, Printed},
    receipt,
    style::{ACCENT, BAD, FAINT, Paper, SOFT, Style, TEXT, WARN},
    text::{self, Line, wrap},
    transcript::{Back, Body, Calls, Detail, Fold, State, Tool},
};

/// Of what a call is about so much stays, whoever works on it.
const LEAST_ABOUT: usize = 24;
/// Rows of a change that are shown before it has to be opened.
pub const DIFF_PREVIEW: usize = 24;
/// Rows of a failed command that are shown without opening it.
pub const FAILURE_PREVIEW: usize = 6;
/// Rows of what a running command prints that are shown under it.
pub const LIVE_PREVIEW: usize = 3;
/// Of a command that the person ran.
pub const OWN_PREVIEW: usize = 16;
/// So many rows a long line of it takes at most.
const OWN_LINE: usize = 4;
/// So many of them are its first ones: `git log` has the newest at the top.
const OWN_FIRST: usize = 5;
/// Changed lines that stay of a large change when its turn is over.
pub const FOLDED_PREVIEW: usize = 8;
/// Columns for how long something has been running: `59m 59s`, `100h 00m`.
const CLOCK: usize = 8;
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
                if took.is_some() || !is_open {
                    out.push(ledger(
                        verb,
                        SOFT,
                        if is_open { "" } else { &gist },
                        SOFT.italic(),
                        &result,
                        width,
                    ));
                }
                if is_open {
                    let indent = frame::indent();
                    for line in text::prose(text.trim()).split('\n') {
                        wrap(&Line::new(line, SOFT.italic()), width, &indent, &indent, out);
                    }
                }
            }
            Self::Tool(tool) => tool.rows(width, all, out),
            Self::Receipt { receipt, ms, open, told, .. } => {
                receipt::rows(receipt, *ms, (open.unwrap_or(all), *told), width, out)
            }
            Self::WentBack { back, .. } => out.push(went_back(back)),
            Self::Todos(todos) => todos.iter().for_each(|todo| step_rows(todo, width, out)),
            Self::Note { text, style } => {
                for line in text::prose(text).split('\n') {
                    wrap(&Line::with_code(line, *style), width, &Line::default(), &Line::default(), out);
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

    /// Who works on it stands before what came of it, as far as what it is about keeps some room.
    fn with_worker(&self, width: usize) -> Cow<'_, Line> {
        let result = if self.result.is_empty() { 0 } else { GAP.len() + self.result.width() };
        let room = width.saturating_sub(VERBS + result);
        // Two blank ones stand between them.
        let about = text::width(&self.object).min(LEAST_ABOUT) + 2;
        let fits = |worker: &String| !worker.is_empty() && about + text::width(worker) <= room;
        let in_words = |worker: &Worker| [worker.in_words(), text::exact(&worker.kind).into_owned()];
        let Some(worker) = self.worker.as_ref().and_then(|who| in_words(who).into_iter().find(fits)) else {
            return Cow::Borrowed(&self.result);
        };
        let mut line = Line::new(&worker, SOFT);
        if result > 0 {
            line.push(GAP, TEXT);
            line.push_line(&self.result);
        }
        Cow::Owned(line)
    }

    /// Before what it printed. Under the person's own command it stands on the same edge, and in a narrow
    /// window under the agent's too.
    pub fn margin(&self, width: usize) -> Line {
        if self.is_own || width < WIDE_OUTPUT { Line::default() } else { frame::indent() }
    }

    /// A command that failed, which nobody has opened.
    fn is_at_a_glance(&self, all: bool) -> bool {
        let is_output = matches!(&self.detail, Detail::Output(printed) if !printed.is_message);
        is_output
            && self.state == State::Failed
            && !self.is_own
            && !all
            && self.open.is_none()
            && !self.is_declined
    }

    /// Its rows say how many more there are.
    pub fn is_cut(&self, all: bool) -> bool {
        self.is_open(all)
            && match &self.detail {
                Detail::None => false,
                Detail::Diff(diff) => diff.len() > self.limit(DIFF_PREVIEW, all).saturating_add(2),
                Detail::Output(printed) if self.is_at_a_glance(all) => {
                    printed.beside(printed.failure().len()) != Hidden::Nothing
                }
                Detail::Output(printed) => match printed.before(self.limit(FAILURE_PREVIEW, all)) {
                    Hidden::Nothing | Hidden::Lines(1) => false,
                    Hidden::Lines(_) | Hidden::Many => true,
                },
            }
    }

    /// All of it, for a page of its own. A long line goes on in the next row. Says at which row something is
    /// missing.
    pub fn whole(&self, width: usize, rest: &Rest, out: &mut Vec<Line>) -> Option<usize> {
        let none = Line::default();
        if let Some(script) = &self.script {
            // All of what ran, as it was written. Its first line alone says nothing.
            for line in script.trim_end().split('\n') {
                wrap(&Line::new(&text::exact(line), TEXT), width, &none, &none, out);
            }
            out.extend([Line::default(), frame::line(width, FAINT), Line::default()]);
        } else if text::width(&self.title()) + self.result.width() + 3 > width {
            // The title has no room for all of it.
            wrap(&Line::new(&text::exact(&self.object), SOFT), width, &none, &none, out);
            out.push(Line::default());
        }
        match (&self.detail, rest) {
            (Detail::None, _) => None,
            (Detail::Diff(diff), _) => {
                diff.rows(width, usize::MAX, out);
                None
            }
            (Detail::Output(printed), Rest::Here(all)) => from_file(printed, all, width, out),
            (Detail::Output(printed), _) if printed.is_message => {
                for line in text::output(printed.text.trim_end()).split('\n') {
                    wrap(&Line::with_code(line, TEXT), width, &none, &none, out);
                }
                None
            }
            (Detail::Output(printed), _) => {
                let is_running = matches!(self.state, State::Running { .. });
                from_memory(printed, rest, is_running, width, out)
            }
        }
    }

    /// The time stands at the right edge, and is drawn later because it changes.
    fn free(&self, width: usize) -> usize {
        width.saturating_sub(if self.clock().is_some() { CLOCK } else { 0 })
    }

    /// What was done, to what, and what came of it.
    pub fn row(&self, width: usize, all: bool) -> Line {
        let verb_style = match self.state {
            State::Running { .. } => ACCENT.bold(),
            State::Failed => BAD,
            State::Waiting | State::Done => SOFT,
        };
        let mut result = self.with_worker(self.free(width)).into_owned();
        if self.fold == Fold::ToARow && !self.is_open(all) {
            result.push_line(&to_diff());
        }
        ledger(&self.verb, verb_style, &self.object, TEXT, &result, self.free(width))
    }

    pub fn rows(&self, width: usize, all: bool, out: &mut Vec<Line>) {
        let row = self.free(width);
        if self.is_own {
            // The person's own words, as a prompt is.
            let room = row.saturating_sub(self.result.width() + 2);
            let mut line = Line::new(&text::shorten(&self.object, room), TEXT.bold());
            line.push(&" ".repeat(width.saturating_sub(line.width() + self.result.width())), TEXT);
            line.push_line(&self.result);
            out.push(line.with_fill(BAND).with_sign(signs::OWN_COMMAND));
        } else {
            out.push(self.row(width, all));
            let is_cut = VERBS + text::width(&self.object) + self.with_worker(row).width() + 2 > row;
            if is_cut && (all || self.open == Some(true)) {
                let whole = Line::new(&text::exact(&self.object), SOFT);
                wrap(&whole, width, &frame::indent(), &frame::indent(), out);
            }
        }
        if let (State::Running { .. }, Detail::Output(printed)) = (self.state, &self.detail) {
            if !self.is_long && !all && self.open.is_none() {
                return;
            }
            let limit = self.limit(LIVE_PREVIEW, all);
            return output_rows(printed, (width, self.margin(width)), (0, limit, 1), false, out);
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
            Detail::Output(printed) if self.is_at_a_glance(all) => {
                let indent = self.margin(width);
                let room = width.saturating_sub(indent.width());
                let shown = printed.failure();
                for line in &shown {
                    let mut row = indent.clone();
                    row.push(&text::shorten(&text::output(line), room), SOFT);
                    out.push(row);
                }
                let more = match printed.beside(shown.len()) {
                    Hidden::Nothing => return,
                    Hidden::Lines(count) => format::plural(count, "more line", "more lines"),
                    Hidden::Many => "More lines".to_owned(),
                };
                let mut row = indent;
                row.push_line(&to_read(
                    &more,
                    if printed.can_be_read() { "them" } else { "a part of them" },
                    room,
                ));
                out.push(row);
            }
            Detail::Output(printed) => {
                let limit = self.limit(FAILURE_PREVIEW, all);
                // Somebody who opened it wants its end, as before.
                let first = if self.is_own && self.open.is_none() && !all { OWN_FIRST } else { 0 };
                // What the person ran themselves they want to read, and not guess its end.
                let each = if self.is_own { OWN_LINE } else { 1 };
                output_rows(printed, (width, self.margin(width)), (first, limit, each), true, out);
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

/// Every line that the file has, and behind it what came after its end and our own words.
fn from_file(printed: &Printed, all: &AllOutput, width: usize, out: &mut Vec<Line>) -> Option<usize> {
    let file = printed.file().unwrap_or_default();
    let mut gap = None;
    lay(&all.start, width, out);
    if let Some(count) = all.missing {
        gap = Some(out.len());
        is_missing(Some(count), &format!("All of them are in {file}"), width, out);
        lay(&all.end, width, out);
    }
    let (mut late, notes) = printed.after_the_hole();
    match printed.behind(all.bytes, all.lines) {
        None => late.clear(),
        Some(behind) if behind > late.len() => {
            gap = gap.or(Some(out.len()));
            is_missing(
                Some(behind - late.len()),
                &format!("Only the first ones were kept, in {file}"),
                width,
                out,
            );
        }
        Some(behind) => drop(late.drain(..late.len() - behind)),
    }
    late.iter().chain(&notes).for_each(|line| lay(line, width, out));
    gap
}

/// What the conversation has of it: the end, or the beginning and the end.
fn from_memory(
    printed: &Printed,
    rest: &Rest,
    is_running: bool,
    width: usize,
    out: &mut Vec<Line>,
) -> Option<usize> {
    let gone = match (rest, printed.file()) {
        (Rest::Gone(why), Some(file)) => Some(format!("They were in {file}, which {why}")),
        _ => None,
    };
    let mut gap = None;
    let what = match printed.before(printed.lines_here()) {
        Hidden::Nothing => None,
        Hidden::Lines(count) => Some(format::plural(count, "line", "lines") + " before this"),
        Hidden::Many => Some("The lines before this".to_owned()),
    };
    if let Some(what) = what {
        let place = match printed.file() {
            _ if is_running => "come when it ends".to_owned(),
            Some(file) if gone.is_none() => format!("are in {file}"),
            Some(_) => format!("are missing here. {}", gone.as_deref().unwrap_or_default()),
            None if printed.has_hole() => "are not kept".to_owned(),
            None => "are only in the session's file".to_owned(),
        };
        gap = Some(out.len());
        wrap(&Line::new(&format!("{what} {place}"), SOFT), width, &Line::default(), &Line::default(), out);
        out.push(Line::default());
    }
    let text = printed.text.trim_end();
    let Some((sign, count)) = printed.sign() else {
        lay(text, width, out);
        return gap;
    };
    let lines: Vec<&str> = text.split('\n').collect();
    let (before, after) = lines.split_at(sign);
    if let Some(gone) = gone {
        // The tool said there where the middle is, and that isn't true any more.
        lay(before.join("\n").trim_end(), width, out);
        gap = Some(out.len());
        is_missing(count, &gone, width, out);
        lay(after[1..].join("\n").trim_start_matches('\n'), width, out);
    } else {
        lay(&before.join("\n"), width, out);
        gap = Some(out.len());
        lay(&after.join("\n"), width, out);
    }
    gap
}

/// `1200 lines are missing here. They were in /out/a.txt, which is gone`, between two blank rows.
fn is_missing(count: Option<usize>, place: &str, width: usize, out: &mut Vec<Line>) {
    let what = match count {
        Some(0) => "A part of a line is".to_owned(),
        Some(1) => "1 line is".to_owned(),
        Some(count) => format!("{count} lines are"),
        None => "Lines are".to_owned(),
    };
    let line = Line::new(&format!("{what} missing here. {place}"), WARN);
    out.push(Line::default());
    wrap(&line, width, &Line::default(), &Line::default(), out);
    out.push(Line::default());
}

fn lay(text: &str, width: usize, out: &mut Vec<Line>) {
    let none = Line::default();
    for line in text::output(text.strip_suffix('\n').unwrap_or(text)).split('\n') {
        // Nearly all lines fit, and no letter takes more cells than bytes. There can be a hundred thousand.
        if line.len() <= width && !line.contains('\t') {
            out.push(Line::new(line, TEXT));
        } else {
            wrap(&Line::new(line, TEXT), width, &none, &none, out);
        }
    }
}

/// What one presses or clicks to read on, before what that shows.
pub const TO_READ: &str = "ctrl+o to read";

/// `12 more lines    ctrl+o to read them`
pub fn more_lines(count: usize, width: usize) -> Line {
    to_read(&format!("{count} more lines"), "them", width)
}

/// `object` is what the page has: nothing is promised that isn't there.
fn to_read(what: &str, object: &str, width: usize) -> Line {
    let mut line = Line::new(what, SOFT);
    if line.width() + 4 + TO_READ.len() + 1 + object.len() <= width {
        let (key, does) = TO_READ.split_at(6);
        line.push("    ", TEXT);
        line.push(key, ACCENT.bold());
        line.push(&format!("{does} {object}"), SOFT);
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
/// lines. Both together are `limit` lines, and each one has `each` rows at most.
fn output_rows(
    printed: &Printed,
    (width, indent): (usize, Line),
    (first, limit, each): (usize, usize, usize),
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
        let line = if printed.is_message {
            Line::with_code(&line, SOFT).shortened(room * each, SOFT)
        } else {
            Line::new(&text::shorten(&line, room * each), SOFT)
        };
        wrap(&line, width, &indent, &indent, out);
    };
    let first = if printed.before(limit) == Hidden::Nothing { Vec::new() } else { printed.first(first) };
    first.iter().for_each(|line| row(line, out));
    let kept: Vec<_> = printed.text.trim_end().rsplit('\n').take(limit - first.len()).collect();
    let object = if printed.can_be_read() { "them" } else { "a part of them" };
    let more = match printed.before(kept.len()) {
        Hidden::Nothing => None,
        Hidden::Lines(count) => {
            Some(to_read(&format!("{} more lines", count.saturating_sub(first.len())), object, room))
        }
        Hidden::Many => Some(to_read("More lines", object, room)),
    };
    if let Some(more) = more.filter(|_| say_more) {
        let mut line = indent.clone();
        line.push_line(&more);
        out.push(line);
    }
    kept.into_iter().rev().for_each(|line| row(line, out));
}

/// `41,208 files restored, 3 removed`
pub fn went_back(back: &Back) -> Line {
    let mut line = Line::default();
    for (count, words) in back.parts() {
        line.push(if line.is_empty() { "" } else { ", " }, TEXT);
        line.push(&format::thousands(count), TEXT.bold());
        line.push(words, TEXT);
    }
    if line.is_empty() {
        line.push(back.without_files(), TEXT);
    }
    line.push("   /redo returns to where you were", SOFT);
    line
}
