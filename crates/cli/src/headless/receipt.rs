//! The end of a run without a screen: what was proved, what wasn't, and what it cost. It goes to
//! standard error, so the answer stays alone on standard output.

use blinkcode_protocol::{Receipt, report::FileCount};

/// Nothing for a turn that only answered.
pub fn lines(receipt: &Receipt) -> Vec<String> {
    let files = &receipt.files;
    let has_work = *files != FileCount::default();
    if !has_work && receipt.checks.is_empty() && receipt.unproved.is_empty() && receipt.review.is_none() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for check in &receipt.checks {
        let word = if check.exit_code == 0 { "Proved" } else { "Failed" };
        let mut line = format!("{word}: {}, exit {}", one_line(&check.command), check.exit_code);
        if let Some(summary) = &check.summary {
            line.push_str(&format!(", {}", one_line(summary)));
        }
        lines.push(line);
    }
    lines.extend(receipt.unproved.iter().map(|claim| format!("Not proved: {}", one_line(claim))));
    lines.extend(receipt.unknown.iter().map(|what| format!("Not known: {}", one_line(what))));
    if let Some(review) = &receipt.review {
        let word = if review.passed { "Review: passed" } else { "Review: problems" };
        lines.push(format!("{word}. {}", one_line(&review.summary)));
    }
    lines.extend(receipt.not_reviewed.iter().map(|why| format!("Not reviewed: {}", one_line(why))));
    lines.push(total(receipt));
    lines
}

fn total(receipt: &Receipt) -> String {
    let files = &receipt.files;
    let mut parts = Vec::new();
    for (count, what) in [(files.changed, "changed"), (files.created, "new"), (files.deleted, "deleted")] {
        if count > 0 {
            let noun = if count == 1 { "file" } else { "files" };
            parts.push(format!("{count} {noun} {what}"));
        }
    }
    if files.lines_added + files.lines_removed > 0 {
        parts.push(format!("+{} -{}", files.lines_added, files.lines_removed));
    }
    match receipt.cost {
        Some(cost) => parts.push(format!("${:.4}", cost.usd)),
        None => parts.push("price not known".into()),
    }
    if let Some(rate) = receipt.usage.cache_hit_rate() {
        parts.push(format!("{:.0}% of the input from the cache", rate * 100.0));
    }
    parts.join(", ")
}

/// A command or a claim can have lines and control codes of its own.
fn one_line(text: &str) -> String {
    let words: Vec<&str> =
        text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    let line = words.join(" ");
    if line.chars().count() > 200 { line.chars().take(197).chain("...".chars()).collect() } else { line }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_protocol::{
        Cost, Usage,
        report::{Check, Review},
    };

    #[test]
    fn a_receipt_says_what_is_proved_and_what_is_not() {
        let check = |command: &str, exit_code| Check {
            command: command.into(),
            exit_code,
            summary: None,
            duration_ms: None,
        };
        let receipt = Receipt {
            checks: vec![check("cargo test\n  --all", 0), check("cargo clippy\u{1b}[2J", 101)],
            unproved: vec!["The build is clean".into()],
            unknown: vec!["whether the tests passed, because the command hides it".into()],
            review: Some(Review { passed: false, summary: "A date in the past panics.".into() }),
            not_reviewed: None,
            files: FileCount { changed: 2, created: 1, lines_added: 5, ..FileCount::default() },
            usage: Usage { input: 100, cache_read: 84, ..Usage::default() },
            cost: Some(Cost::reported(0.1234)),
        };
        assert_eq!(
            lines(&receipt),
            [
                "Proved: cargo test --all, exit 0",
                "Failed: cargo clippy [2J, exit 101",
                "Not proved: The build is clean",
                "Not known: whether the tests passed, because the command hides it",
                "Review: problems. A date in the past panics.",
                "2 files changed, 1 file new, +5 -0, $0.1234, 84% of the input from the cache",
            ]
        );
        assert!(lines(&Receipt { cost: receipt.cost, ..Receipt::default() }).is_empty());
    }
}
