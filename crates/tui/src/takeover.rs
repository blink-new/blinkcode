//! The offer to finish what another agent left half done.
//!
//! One question, and what a person needs to say yes: the task in their own words, how far it
//! got, what it costs to go on, and who will read it. Nothing is sent before they do.

use blinkcode_protocol::{Takeover, TakeoverText};

use crate::{
    choices::{self, Choice},
    format,
    style::{ACCENT, SOFT, TEXT, WARN},
    text::{self, Line, wrap},
    transcript::VERBS,
};

/// The task is shown in full up to this many rows.
const TASK_ROWS: usize = 4;

/// The rows of the card, and which of them carries the mark of the chosen action.
pub fn rows(offer: &Takeover, selected: usize, armed: bool, now: u64, width: usize) -> (Vec<Line>, usize) {
    let mut out = vec![title(offer, now), Line::default()];

    let mut task = Vec::new();
    let quote = Line::new(&format!("“{}”", text::prose(offer.task.trim()).replace('\n', " ")), TEXT.bold());
    wrap(&quote, width, &Line::default(), &Line::default(), &mut task);
    if task.len() > TASK_ROWS {
        task.truncate(TASK_ROWS);
        if let Some(last) = task.last_mut() {
            let cut = text::shorten(&last.text, width.saturating_sub(2)).trim_end_matches('…').to_owned();
            *last = Line::new(&format!("{cut}…”"), TEXT.bold());
        }
    }
    out.append(&mut task);
    out.push(Line::default());

    let mut fact = |name: &str, value: Line| {
        let label = Line::new(&format!("{name:<VERBS$}"), SOFT);
        wrap(&value, width, &label, &Line::new(&" ".repeat(VERBS), SOFT), &mut out);
    };
    let files = format::plural(offer.files_changed as usize, "file changed", "files changed");
    let done = match offer.steps {
        Some((done, all)) => format!("{done} of {all} steps, {files}"),
        None => files,
    };
    fact("Done", Line::new(&done, TEXT));
    if let Some(failure) = &offer.last_failure {
        fact("Failing", Line::new(&text::exact(failure).replace('\n', " "), TEXT));
    }
    let price = offer.cost.map_or("price unknown".to_owned(), |cost| format::about(cost.usd));
    let mut reads = Line::new(&format!("{} tokens, {price}, to ", format::count(offer.tokens)), TEXT);
    reads.push(&text::exact(&offer.host), TEXT);
    reads.push(" only after your yes", SOFT);
    fact("Reads", reads);
    if let Some(warning) = warning(offer) {
        fact("Careful", Line::new(&text::exact(&warning), WARN));
    }
    out.push(Line::default());

    let mark = out.len() + selected;
    out.extend(choices::rows(&choices(offer), selected, armed, width));
    (out, mark)
}

fn title(offer: &Takeover, now: u64) -> Line {
    let mut line = Line::new(&text::exact(&offer.agent), TEXT);
    line.push(" stopped here ", TEXT);
    line.push(&ago(now.saturating_sub(offer.stopped_at)), TEXT);
    let reason = offer.stopped_because.as_deref().unwrap_or("and its file doesn't say why");
    let comma = if offer.stopped_because.is_some() { "," } else { "" };
    line.push(&format!("{comma} {}", text::exact(reason)), SOFT);
    line
}

fn warning(offer: &Takeover) -> Option<String> {
    let agent = &offer.agent;
    match offer.still_open {
        Some(false) => None,
        Some(true) => {
            Some(format!("{agent} still has it open. Close it there first, or both change the same files"))
        }
        None => Some(format!(
            "{agent} may still have it open, there is no telling. Close it there first, or both change the same files"
        )),
    }
}

/// The card for somebody who reads line by line, with what can be answered.
pub fn in_words(offer: &Takeover, now: u64) -> Vec<String> {
    let (rows, _) = rows(offer, 0, true, now, 100_000);
    let mut lines: Vec<String> = rows
        .iter()
        .take(rows.len() - choices(offer).len())
        .map(|row| row.text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect();
    lines.push(format!(
        "Type yes to go on with {}, show to read what would be sent, no to start fresh, or something else to do.",
        model_name(offer)
    ));
    lines
}

/// Everything that would be sent, to be read page by page.
#[derive(Debug)]
pub struct Shown {
    text: TakeoverText,
    top: usize,
    /// Broken into rows for this width.
    rows: (usize, Vec<Line>),
}

impl Shown {
    pub fn new(text: TakeoverText) -> Self {
        Self { text, top: 0, rows: (0, Vec::new()) }
    }

    /// Moves by so many rows. Drawing stops it at the end.
    pub fn scroll(&mut self, rows: isize) {
        self.top = self.top.saturating_add_signed(rows);
    }

    pub fn rows(&mut self, width: usize, height: usize) -> Vec<Line> {
        if self.rows.0 != width {
            let mut out = Vec::new();
            for line in text::exact(&self.text.text).split('\n') {
                wrap(&Line::new(line, TEXT), width, &Line::default(), &Line::default(), &mut out);
            }
            self.rows = (width, out);
        }
        let about = format!(
            "What would be sent to {}, for {}: {} tokens. Nothing has been sent",
            self.text.host,
            self.text.model,
            format::count(self.text.tokens)
        );
        let room = height.saturating_sub(4).max(1);
        self.top = self.top.min(self.rows.1.len().saturating_sub(room));
        let last = (self.top + room).min(self.rows.1.len());
        let mut out =
            vec![Line::new(&text::shorten(&text::exact(&about), width), TEXT.bold()), Line::default()];
        out.extend_from_slice(&self.rows.1[self.top..last]);
        out.push(Line::default());
        let place = format!("{} to {} of {} lines", self.top + 1, last, self.rows.1.len());
        out.push(Line::new(
            &text::shorten(&format!("{place}   ↑↓ page up, page down   esc goes back"), width),
            SOFT,
        ));
        out
    }
}

fn model_name(offer: &Takeover) -> String {
    text::exact(offer.model.rsplit('/').next().unwrap_or(&offer.model)).into_owned()
}

fn choices(offer: &Takeover) -> Vec<Choice> {
    vec![
        Choice::new(format!("Go on with {}", model_name(offer)), "enter"),
        Choice::new("See what would be sent", "v"),
        Choice::new("Start fresh", "esc"),
    ]
}

fn ago(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "just now".to_owned(),
        1..60 => format::plural(minutes as usize, "minute ago", "minutes ago"),
        60..1_440 => format::plural(minutes as usize / 60, "hour ago", "hours ago"),
        _ => format::plural(minutes as usize / 1_440, "day ago", "days ago"),
    }
}

pub const MARK: (&str, crate::style::Style) = ("▍", ACCENT);
