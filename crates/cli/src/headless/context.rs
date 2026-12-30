//! `/context` without a screen: a table of what fills the window.

use blinkcode_protocol::report::{ContextKind, ContextReport};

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

fn kind(kind: ContextKind) -> &'static str {
    match kind {
        ContextKind::Program => "our instructions",
        ContextKind::Tool => "tool",
        ContextKind::Server => "tools of the MCP server",
        ContextKind::Instructions => "instructions",
        ContextKind::Skill => "skill",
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
