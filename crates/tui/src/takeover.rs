//! The offer to finish what another agent left half done.
//!
//! One question, and what a person needs to say yes: the task in their own words, how far it
//! got, what it costs to go on, and who will read it. Nothing is sent before they do.

use blinkcode_protocol::Takeover;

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
    let mut reads = Line::new(&format!("{} tokens, sent to ", format::count(offer.tokens)), TEXT);
    reads.push(&text::exact(&offer.host), TEXT);
    reads.push(" and only after your yes", SOFT);
    fact("Reads", reads);
    if offer.still_open {
        let warning =
            format!("{} still has it open. Close it there first, or both change the same files", offer.agent);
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
    if let Some(reason) = &offer.stopped_because {
        line.push(&format!(", {}", text::exact(reason)), SOFT);
    }
    line
}

fn choices(offer: &Takeover) -> Vec<Choice> {
    let model = offer.model.rsplit('/').next().unwrap_or(&offer.model);
    let price =
        offer.cost.map(|cost| format!(" for about {}", format::dollars(cost.usd))).unwrap_or_default();
    vec![
        Choice::new(format!("Go on with {}{price}", text::exact(model)), "enter"),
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
