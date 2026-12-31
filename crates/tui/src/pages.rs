//! Pages of our own, written as Markdown.

use blinkcode_protocol::report::{ContextKind, ContextReport};

use crate::{format, look::bar::percent, text};

/// More rows than this say nothing more.
const SHOWN: usize = 20;

/// A text from outside in a table, letter for letter.
pub fn cell(value: &str) -> String {
    text::exact(value).replace('|', "\\|").replace('\n', " ")
}

/// A text from outside in a line of Markdown, letter for letter: nothing in it becomes a sign.
pub fn literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for letter in text::exact(text).replace('\n', " ").chars() {
        if letter.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(letter);
    }
    out
}

/// The same as code, also in a table.
pub fn literal_code(text: &str) -> String {
    let text = text::exact(text).replace('\n', " ").replace('|', "\\|");
    // One more mark than any in the text, so that nothing ends it early.
    let longest = text.split(|letter| letter != '`').map(str::len).max().unwrap_or(0);
    let (fence, gap) = ("`".repeat(longest + 1), if longest > 0 { " " } else { "" });
    format!("{fence}{gap}{text}{gap}{fence}")
}

/// A text from outside in a block of its own, letter for letter.
pub fn block(text: &str) -> String {
    // One more mark than any in the text, so that nothing ends it early.
    let longest = text.split(|letter| letter != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}\n{text}\n{fence}")
}

/// What fills the window, in plain lines.
pub fn context_lines(report: &ContextReport) -> Vec<String> {
    let parts = parts(report).into_iter();
    let parts =
        parts.map(|(tokens, what)| format!("{} tokens: {}", format::count(tokens), text::prose(&what)));
    let advice = report.advice.iter().map(|advice| text::prose(advice).into_owned());
    let starting =
        report.starting.iter().map(|name| format!("MCP server {}: still starting", text::prose(name)));
    std::iter::once(format!("{}.", used(report))).chain(parts).chain(starting).chain(advice).collect()
}

fn used(report: &ContextReport) -> String {
    let share = percent(report.used as f64 / report.window.max(1) as f64);
    let (used, window) = (format::count(report.used), format::count(report.window));
    let about = if report.is_estimate { "About " } else { "" };
    format!("{about}{used} of {window} tokens are in use ({share})")
}

/// The largest parts, and one for all the rest.
fn parts(report: &ContextReport) -> Vec<(u64, String)> {
    let named = |(tokens, kind, name): (u64, ContextKind, &str)| {
        (tokens, format!("{} {name}", kind.words()).trim_end().to_owned())
    };
    let all = report.parts.iter().map(|part| (part.tokens, part.kind, part.name.as_str()));
    let mut shown: Vec<_> = all.take(SHOWN).map(named).collect();
    let rest = report.parts.get(SHOWN..).unwrap_or_default();
    if !rest.is_empty() {
        let tokens = rest.iter().map(|part| part.tokens).sum();
        shown.push((tokens, format::plural(rest.len(), "smaller part", "smaller parts")));
    }
    shown
}
