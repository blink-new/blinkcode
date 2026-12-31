//! `/context` and `/usage` without a screen: what fills the window, and what the session cost.

use std::cmp::Reverse;

use blinkcode_protocol::report::{ContextKind, ContextReport, UsageReport};

/// More lines than this say nothing more.
const SHOWN: usize = 40;

pub fn table(report: &ContextReport) -> String {
    let share = |tokens: u64| tokens * 100 / report.window.max(1);
    let mut text = format!(
        "{} of {} tokens are used ({}%) with {}.",
        grouped(report.used),
        grouped(report.window),
        share(report.used),
        report.model
    );
    if let Some(at) = report.summary_at {
        text.push_str(&format!(" The older part is summarised at {}.", grouped(at)));
    }
    text.push_str("\n\n");
    for part in report.parts.iter().take(SHOWN) {
        let line = format!("{:>9}  {}  {}", grouped(part.tokens), kind(part.kind), part.name);
        text.push_str(line.trim_end());
        text.push('\n');
    }
    if let Some(rest) = report.parts.get(SHOWN..).filter(|rest| !rest.is_empty()) {
        let tokens = rest.iter().map(|part| part.tokens).sum();
        text.push_str(&format!("{:>9}  {} smaller parts\n", grouped(tokens), rest.len()));
    }
    for advice in &report.advice {
        text.push_str(&format!("\n{advice}"));
    }
    text.trim_end().to_owned()
}

/// Who used what. The first table adds up to the total, and the second says what of it was
/// there because of a skill or a server.
pub fn costs(report: &UsageReport) -> String {
    let least = if report.incomplete { "at least " } else { "" };
    let mut text = format!(
        "{least}${:.4} for {} tokens read ({} from the cache) and {} written.\n\n",
        report.usd,
        grouped(report.usage.input),
        grouped(report.usage.cache_read),
        grouped(report.usage.output)
    );
    let mut line = |usd: f64, tokens: u64, words: String| {
        text.push_str(&format!(
            "{:>10}  {:>11}  {}\n",
            format!("${usd:.4}"),
            grouped(tokens),
            words.trim_end()
        ));
    };
    let mut parts: Vec<_> = report.parts.iter().collect();
    parts.sort_by(|a, b| b.usd.total_cmp(&a.usd));
    for part in parts {
        let who = match &part.agent {
            Some(id) => format!("agent {id}, {}", part.task.lines().next().unwrap_or_default()),
            None => "main agent".into(),
        };
        let who = if part.judges { format!("the judge of auto, for the {who}") } else { who };
        let calls = if part.calls == 1 { "1 call".into() } else { format!("{} calls", part.calls) };
        line(part.usd, part.usage.input + part.usage.output, format!("{who}: {}, {calls}", part.model));
    }
    if !report.carried.is_empty() {
        let mut carried: Vec<_> = report.carried.iter().collect();
        carried.sort_by_key(|part| Reverse(part.tokens));
        for part in carried {
            let what = if part.kind == ContextKind::Server { "MCP server" } else { "skill" };
            line(part.usd, part.tokens, format!("of that, because of the {what} {}", part.name));
        }
    }
    text.trim_end().to_owned()
}

fn kind(kind: ContextKind) -> &'static str {
    match kind {
        ContextKind::Program => "our instructions",
        ContextKind::Tool => "tool",
        ContextKind::Server => "tools of the MCP server",
        ContextKind::Instructions => "instructions",
        ContextKind::Skill => "skill",
        ContextKind::Skills => "names of your skills",
        ContextKind::Notes => "notes from earlier sessions",
        ContextKind::Facts => "facts, lists and notices",
        ContextKind::Attachment => "attached",
        ContextKind::Prompts => "your words",
        ContextKind::Answers => "answers",
        ContextKind::Thinking => "thinking",
        ContextKind::Result => "result of",
        ContextKind::Pictures => "pictures",
        ContextKind::Summary => "summary of earlier work",
    }
}

fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_numbers_are_grouped() {
        assert_eq!([0, 999, 1_000, 1_234_567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
    }
}
