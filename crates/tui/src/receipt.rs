//! The end of a turn: what was proved, what wasn't, and the price at the bottom right, where
//! a receipt has it.

use blinkcode_protocol::{Receipt, report::FileCount};

use crate::{
    format,
    style::{BAD, FAINT, GOOD, SOFT, TEXT, WARN},
    text::{self, Line, wrap},
    transcript::{VERBS, ledger, one_line},
};

/// Several checks that passed are one row until somebody opens it. What failed or was not proved is
/// never folded.
pub fn hides(receipt: &Receipt) -> bool {
    receipt.checks.iter().filter(|check| check.exit_code == 0).count() > 2
}

pub fn rows(receipt: &Receipt, ms: u64, is_open: bool, width: usize, out: &mut Vec<Line>) {
    let has_work = receipt.files != FileCount::default();
    let has_proof = !receipt.checks.is_empty() || !receipt.unproved.is_empty() || receipt.review.is_some();
    if has_work || has_proof {
        // A turn with nothing left open is seen from its line alone.
        let style = if is_all_proved(receipt) { GOOD } else { FAINT };
        out.push(Line::new(&"─".repeat(width), style));
    }
    let folds = !is_open && hides(receipt);
    for check in receipt.checks.iter().filter(|check| !folds || check.exit_code != 0) {
        let passed = check.exit_code == 0;
        let mut result = Line::default();
        if let Some(summary) = &check.summary {
            result.push(&format!("{}  ", one_line(summary)), SOFT);
        }
        result.push(&format!("exit {}", check.exit_code), if passed { SOFT } else { BAD });
        let (verb, style) = if passed { ("Proved", GOOD) } else { ("Failed", BAD) };
        out.push(ledger(verb, style, &one_line(&check.command), TEXT, &result, width));
    }
    if folds {
        let passed: Vec<_> = receipt.checks.iter().filter(|check| check.exit_code == 0).collect();
        // The last one saw the most of the work.
        let last = passed.last().map(|check| one_line(&check.command)).unwrap_or_default();
        let result = Line::new(&format!("and {} more", passed.len() - 1), SOFT);
        out.push(ledger("Proved", GOOD, &last, TEXT, &result, width));
    }
    let mut say = |verb: &str, style, words: &str| {
        let label = Line::new(&format!("{verb:<VERBS$}"), style);
        let indent = Line::new(&" ".repeat(VERBS), TEXT);
        wrap(&Line::new(&text::prose(words).replace('\n', " "), TEXT), width, &label, &indent, out);
    };
    if let Some(review) = &receipt.review {
        say("Review", if review.passed { GOOD } else { WARN }, &review.summary);
    }
    for claim in &receipt.unproved {
        say("Unproved", WARN, claim);
    }
    if has_work && receipt.checks.is_empty() && receipt.unproved.is_empty() {
        say("Unproved", WARN, "Nothing was run to check this");
    }
    if let Some(why) = receipt.not_reviewed.as_ref().filter(|_| has_work) {
        out.push(Line::new(&text::shorten(&format!("Not reviewed: {}", one_line(why)), width), SOFT));
    }
    if has_proof || has_work {
        out.push(Line::default());
    }
    out.push(total(receipt, ms, width));
}

/// Checked, every check passed, the reviewer is satisfied, and nothing is left to say.
pub fn is_all_proved(receipt: &Receipt) -> bool {
    !receipt.checks.is_empty()
        && receipt.checks.iter().all(|check| check.exit_code == 0)
        && receipt.unproved.is_empty()
        && receipt.review.as_ref().is_none_or(|review| review.passed)
}

/// The key that takes the turn back, and what it does.
pub const UNDO: &str = "u undo";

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

/// `3 changed, 1 deleted  +40 −2   u undo` on the left, the price on the right.
fn total(receipt: &Receipt, ms: u64, width: usize) -> Line {
    let files = &receipt.files;
    let mut line = Line::default();
    let counts = [(files.changed, "changed"), (files.created, "new"), (files.deleted, "deleted")];
    for (count, name) in counts.iter().filter(|(count, _)| *count > 0) {
        line.push(if line.is_empty() { "" } else { ", " }, TEXT);
        line.push(&format!("{} {name}", format::count(*count)), TEXT);
    }
    if !line.is_empty() {
        if files.lines_added > 0 {
            line.push(&format!("  +{}", format::count(files.lines_added)), GOOD);
        }
        if files.lines_removed > 0 {
            line.push(&format!("  −{}", format::count(files.lines_removed)), BAD);
        }
        line.push("   ", TEXT);
        line.push(UNDO, SOFT);
    }
    let mut right = Line::new(&format::took(ms), SOFT);
    if let Some(rate) = receipt.usage.cache_hit_rate() {
        right.push(&format!("   {:.0}% cached", rate * 100.0), SOFT);
    }
    let price = receipt.cost.map(|cost| format!("   {}", format::dollars(cost.usd))).unwrap_or_default();
    if line.width() + right.width() + price.len() + 2 > width {
        // The price is what a receipt is for; the rest makes room.
        right = Line::default();
    }
    right.push(&price, TEXT.bold());
    line.push(&" ".repeat(width.saturating_sub(line.width() + right.width()).max(1)), TEXT);
    line.push_line(&right);
    line
}
