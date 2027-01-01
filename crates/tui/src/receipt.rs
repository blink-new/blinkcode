//! The end of a turn: what was proved, what wasn't, and the price at the bottom right, where
//! a receipt has it.

use blinkcode_protocol::{Cost, Receipt, report::FileCount};

use crate::{
    format,
    look::{
        frame,
        signs::{self, GAP, VERBS},
    },
    style::{ACCENT, BAD, GOOD, Paper, SOFT, Style, TEXT, WARN},
    text::{self, Line},
    transcript::one_line,
};

/// Several checks that passed are one row until somebody opens it. What failed or was not proved is
/// never folded.
pub fn hides(receipt: &Receipt) -> bool {
    receipt.checks.iter().filter(|check| check.exit_code == 0).count() > 2
}

/// It has more to say than how long the turn took.
pub fn says_more(receipt: &Receipt) -> bool {
    receipt.files != FileCount::default()
        || !(receipt.checks.is_empty() && receipt.unproved.is_empty() && receipt.unknown.is_empty())
        || receipt.review.is_some()
        || receipt.not_reviewed.is_some()
}

/// What a receipt says about the files of its turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Told {
    #[default]
    Here,
    /// The head of the window says it.
    Above,
    /// The files were taken back.
    Undone,
}

pub fn rows(receipt: &Receipt, ms: u64, (is_open, told): (bool, Told), width: usize, out: &mut Vec<Line>) {
    let (is_told, is_undone) = (told == Told::Above, told == Told::Undone);
    let has_words = !receipt.unproved.is_empty() || !receipt.unknown.is_empty();
    let has_proof = !receipt.checks.is_empty() || has_words || receipt.review.is_some();
    let told = Receipt { files: FileCount::default(), ..receipt.clone() };
    let rest = if is_told { &told } else { receipt };
    if !has_proof {
        // Nobody claimed a check and none ran. That is how most turns end, and nothing to warn of.
        return out.push(files(rest, is_undone, facts(receipt, ms), width));
    }
    let first = out.len();
    let folds = !is_open && hides(receipt);
    for check in receipt.checks.iter().filter(|check| !folds || check.exit_code != 0) {
        let passed = check.exit_code == 0;
        let summary = check.summary.as_deref().map(one_line).unwrap_or_default();
        // A result that says it in a word or two stands where the word would.
        let is_short = !summary.is_empty() && text::width(&summary) < VERBS;
        let (word, style) = if passed { ("Passed", GOOD) } else { ("Failed", BAD) };
        let word = if is_short { &summary } else { word };
        let mut end = Line::default();
        if !passed {
            end.push(&format!("exit {}", check.exit_code), BAD);
        }
        if !is_short && !summary.is_empty() {
            end.push(if end.is_empty() { "" } else { GAP }, TEXT);
            end.push(&summary, SOFT);
        }
        let price = receipt.cost.filter(|_| out.len() == first);
        let beside = beside(check.duration_ms, price, width);
        out.push(proof(word, style, &one_line(&check.command), (&end, &beside), width));
    }
    if folds {
        let passed: Vec<_> = receipt.checks.iter().filter(|check| check.exit_code == 0).collect();
        // The last one saw the most of the work.
        let last = passed.last().map(|check| one_line(&check.command)).unwrap_or_default();
        let more = Line::new(&format!("and {} more", passed.len() - 1), SOFT);
        let price = receipt.cost.filter(|_| out.len() == first);
        let took = passed.iter().map(|check| check.duration_ms).sum();
        out.push(proof("Passed", GOOD, &last, (&more, &beside(took, price, width)), width));
    }
    let mut say = |verb: &str, style: Style, words: &str| {
        // What a reviewer is content with can be passed over.
        let words =
            Line::with_code(&text::prose(words).replace('\n', " "), if style == SOFT { SOFT } else { TEXT });
        frame::fact(verb, style, &words, width, out);
    };
    if let Some(review) = &receipt.review {
        say("Review", if review.passed { SOFT } else { WARN.bold() }, &review.summary);
    }
    for claim in &receipt.unproved {
        say("Unchecked", WARN, claim);
    }
    for what in &receipt.unknown {
        say("Not known", SOFT, what);
    }
    let has_failed = receipt.checks.iter().any(|check| check.exit_code != 0);
    out[first].sign = Some(match receipt.checks.is_empty() {
        _ if has_failed => signs::NOT_PROVED,
        true => signs::UNCHECKED,
        false => signs::PROVED,
    });
    // A check has its own time beside it, and everything else that of the turn, or else the last row has it.
    let mut facts = if receipt.checks.is_empty() { facts(receipt, ms) } else { Line::default() };
    let fits = |facts: &Line| out[first].width() + facts.width() + 4 <= width;
    if !fits(&facts) {
        let brief = beside(Some(ms), receipt.cost, 0);
        facts = if fits(&brief) { brief } else { facts };
    }
    if !facts.is_empty() && fits(&facts) {
        push_right(&mut out[first], &std::mem::take(&mut facts), width - 1);
    }
    if !receipt.checks.is_empty() {
        // The proof is a row of its color, which one finds without reading.
        let paper = if has_failed { Paper::Removed } else { Paper::Passed };
        let first = &mut out[first];
        first.restyle(0, first.text.len(), |style| style.on(paper));
        first.fill = TEXT.on(paper);
    }
    if !(is_told && facts.is_empty()) {
        out.push(files(rest, is_undone, facts, width));
    }
}

/// `5 passed   pytest -q                    0.3s`
fn proof(word: &str, style: Style, command: &str, (end, beside): (&Line, &Line), width: usize) -> Line {
    let mut line = frame::label(word, if style == BAD { style.bold() } else { style });
    let taken = end.width() + if beside.is_empty() { 0 } else { beside.width() + GAP.len() };
    let room = width.saturating_sub(line.width() + taken + GAP.len());
    line.push(&text::shorten(command, room), TEXT);
    if !end.is_empty() {
        line.push(GAP, TEXT);
        line.push_line(end);
    }
    if !beside.is_empty() {
        push_right(&mut line, beside, width - 1);
    }
    line
}

/// How long a check took, and beside the first one the price of the turn.
fn beside(ms: Option<u64>, price: Option<Cost>, width: usize) -> Line {
    let mut line = Line::new(&ms.map(format::took).unwrap_or_default(), SOFT);
    if let Some(cost) = price {
        let (gap, words) = if width < 80 { ("  ·  ", "") } else { ("   ·   ", " this turn") };
        let gap = if line.is_empty() { "" } else { gap };
        line.push(&format!("{gap}{}{words}", format::dollars(cost.usd)), SOFT);
    }
    line
}

fn push_right(line: &mut Line, end: &Line, width: usize) {
    line.push(&" ".repeat(width.saturating_sub(line.width() + end.width()).max(1)), TEXT);
    line.push_line(end);
}

/// `1m 12s   ·   $0.006 this turn`
fn facts(receipt: &Receipt, ms: u64) -> Line {
    let mut line = Line::new(&format::took(ms), SOFT);
    if let Some(cost) = receipt.cost {
        line.push(&format!("   ·   {} this turn", format::dollars(cost.usd)), SOFT);
    }
    line
}

/// Checked, every check passed, the reviewer is satisfied, and nothing is left to say.
pub fn is_all_proved(receipt: &Receipt) -> bool {
    !receipt.checks.is_empty()
        && receipt.checks.iter().all(|check| check.exit_code == 0)
        && receipt.unproved.is_empty()
        && receipt.unknown.is_empty()
        && receipt.review.as_ref().is_none_or(|review| review.passed)
}

/// What takes the turn back. A click on it does, and so does `u` in an empty prompt.
pub const UNDO: &str = "/undo";

/// `3 files changed  +40  −2`, for the head of the window.
pub fn total(files: &FileCount, is_short: bool) -> Line {
    let count = format::plural((files.changed + files.created + files.deleted) as usize, "file", "files");
    let mut line = Line::new(&if is_short { count } else { format!("{count} changed") }, SOFT);
    push_lines(&mut line, files);
    line
}

fn push_lines(line: &mut Line, files: &FileCount) {
    let mut gap = "  ";
    for (count, sign, style) in [(files.lines_added, '+', GOOD), (files.lines_removed, '−', BAD)] {
        if count > 0 {
            line.push(&format!("{gap}{sign}{}", format::count(count)), style);
            gap = " ";
        }
    }
}

/// `3 changed, 1 deleted  +40 −2`, or nothing when nothing changed.
pub fn in_short(files: &FileCount) -> String {
    let counts = [(files.changed, "changed"), (files.created, "new"), (files.deleted, "deleted")];
    let parts = counts.iter().filter(|(count, _)| *count > 0);
    let mut out: Vec<_> = parts.map(|(count, name)| format!("{} {name}", format::count(*count))).collect();
    if let Some(last) = out.last_mut() {
        for (count, sign) in [(files.lines_added, '+'), (files.lines_removed, '−')] {
            if count > 0 {
                last.push_str(&format!("  {sign}{}", format::count(count)));
            }
        }
    }
    out.join(", ")
}

/// `3 changed, 1 deleted   +40  −2   /undo` on the left, and `facts` on the right.
/// `3 changed, 1 deleted   undone` once they were taken back.
fn files(receipt: &Receipt, is_undone: bool, mut facts: Line, width: usize) -> Line {
    let files = &receipt.files;
    let mut line = Line::default();
    let counts = [(files.changed, "changed"), (files.created, "new"), (files.deleted, "deleted")];
    for (count, name) in counts.iter().filter(|(count, _)| *count > 0) {
        line.push(if line.is_empty() { "" } else { ", " }, TEXT);
        line.push(&format!("{} {name}", format::count(*count)), TEXT);
    }
    if is_undone && !line.is_empty() {
        line = Line::new(&line.text, SOFT);
        line.push("   undone", SOFT);
    } else if !line.is_empty() {
        line.push(" ", TEXT);
        push_lines(&mut line, files);
        line.push(GAP, TEXT);
        line.push(UNDO, ACCENT.bold());
    }
    if line.width() + facts.width() + GAP.len() > width {
        // The price is what a receipt is for; the rest makes room.
        facts = Line::new(&receipt.cost.map(|cost| format::dollars(cost.usd)).unwrap_or_default(), SOFT);
    }
    if !facts.is_empty() {
        push_right(&mut line, &facts, width);
    }
    line
}
