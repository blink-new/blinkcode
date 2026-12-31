//! What the work costs, always on screen.

use blinkcode_protocol::{Cost, Usage};

use crate::{
    format::{self, Spent},
    style::{ACCENT, BAD, FAINT, SOFT, TEXT, WARN},
    text::{self, Line},
};

/// From this share on the conversation is about to be compacted, or the budget to run out.
const NEARLY_FULL: f64 = 0.85;

#[derive(Debug, Clone, Default)]
pub struct Meter {
    /// Everything this session used, subagents included.
    pub total: Usage,
    pub spent: Spent,
    /// False once any part of the price is our own estimate.
    pub reported: bool,
    /// Tokens in the main conversation, after the last call.
    pub context: u64,
    pub window: u64,
    pub budget: Option<f64>,
    /// The same total by who used it: the agent, or `None` for the main one, and the model.
    parts: Vec<(Option<String>, String, Usage, Spent)>,
}

impl Meter {
    pub fn new(budget: Option<f64>) -> Self {
        Self { budget, ..Self::default() }
    }

    pub fn add(&mut self, agent: Option<&str>, model: &str, usage: Usage, cost: Option<Cost>) {
        let known = self.parts.iter_mut().find(|(who, what, ..)| who.as_deref() == agent && what == model);
        match known {
            Some((.., tokens, spent)) => {
                *tokens += usage;
                spent.add(cost);
            }
            None => {
                let mut spent = Spent::default();
                spent.add(cost);
                self.parts.push((agent.map(str::to_owned), model.to_owned(), usage, spent));
            }
        }
        self.reported =
            cost.is_some_and(|cost| cost.reported) && (self.reported || self.total == Usage::default());
        self.total += usage;
        self.spent.add(cost);
    }

    /// `/usage`: where the tokens and the money went.
    pub fn page(&self) -> String {
        let Usage { input, cache_read, cache_write, output, reasoning } = self.total;
        let fresh = input.saturating_sub(cache_read);
        let row = |name: &str, tokens: u64| format!("| {name} | {} |\n", format::count(tokens));
        let mut page = format!(
            "**{}** in this session{}\n\n| Tokens | |\n|---|--:|\n",
            self.spent.text(),
            if self.reported || self.spent.usd == 0.0 { "" } else { ", partly our own estimate" }
        );
        page.push_str(&row("Read from the cache", cache_read));
        page.push_str(&row("Read at the full price", fresh));
        if cache_write > 0 {
            page.push_str(&row("Written to the cache", cache_write));
        }
        page.push_str(&row("Written by the model", output));
        if reasoning > 0 {
            page.push_str(&row("of that, thinking", reasoning));
        }
        if self.parts.len() > 1 {
            let mut parts: Vec<_> = self.parts.iter().collect();
            parts.sort_by(|a, b| b.3.usd.total_cmp(&a.3.usd));
            page.push_str("\n| Who | Model | Read | Written | |\n|---|---|--:|--:|--:|\n");
            for (agent, model, usage, spent) in parts {
                page.push_str(&format!(
                    "| {} | {} | {} | {} | {} |\n",
                    text::exact(agent.as_deref().unwrap_or("you and the main agent")),
                    text::exact(model.rsplit('/').next().unwrap_or(model)),
                    format::count(usage.input),
                    format::count(usage.output),
                    spent.text()
                ));
            }
        }
        page
    }

    fn share_of_context(&self) -> f64 {
        if self.window == 0 { 0.0 } else { (self.context as f64 / self.window as f64).min(1.0) }
    }

    /// The line over the prompt is the gauge: its heavy part is the share of the context in use.
    pub fn rule(&self, width: usize) -> Line {
        let share = self.share_of_context();
        let used =
            if self.context == 0 { 0 } else { ((share * width as f64).round() as usize).clamp(1, width) };
        let style = if share >= NEARLY_FULL { WARN } else { ACCENT };
        let mut line = Line::new(&"━".repeat(used), style);
        line.push(&"─".repeat(width - used), FAINT);
        line
    }

    /// Context, cache and money. The last part goes first when there is no room.
    pub fn line(&self, room: usize) -> Line {
        let mut parts: Vec<Line> = Vec::new();
        let mut money = Line::new(&self.spent.text(), TEXT);
        if let Some(budget) = self.budget {
            let of_budget = format!(" of {}", format::dollars(budget));
            if money.width() + of_budget.len() <= room {
                money.push(&of_budget, SOFT);
            }
            let share = self.spent.usd / budget.max(f64::EPSILON);
            if share >= NEARLY_FULL {
                let end = money.text.len();
                money.restyle(0, end, |_| if share >= 1.0 { BAD } else { WARN });
            }
        }
        parts.push(money);
        if self.window > 0 {
            let mut context = Line::new(&format::count(self.context), TEXT);
            context.push(&format!(" of {}", format::count(self.window)), SOFT);
            parts.push(context);
        }
        if let Some(rate) = self.total.cache_hit_rate() {
            let mut cached = Line::new(&format!("{:.0}%", rate * 100.0), TEXT);
            cached.push(" cached", SOFT);
            parts.push(cached);
        }
        while parts.len() > 1 && total_width(&parts) > room {
            parts.pop();
        }
        // Money stands at the edge, where the eye finds it without looking.
        parts.rotate_left(1);
        let mut line = Line::default();
        for (index, part) in parts.iter().enumerate() {
            line.push(if index > 0 { "   " } else { "" }, TEXT);
            line.push_line(part);
        }
        line
    }
}

fn total_width(parts: &[Line]) -> usize {
    parts.iter().map(|part| part.width() + 3).sum::<usize>().saturating_sub(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meter() -> Meter {
        let mut meter = Meter { context: 38_400, window: 200_000, budget: Some(2.0), ..Meter::default() };
        let usage = Usage { input: 1_000, cache_read: 910, output: 50, ..Usage::default() };
        meter.add(None, "a/one", usage, Some(Cost { usd: 0.041, reported: true }));
        meter
    }

    #[test]
    fn the_meter_says_what_was_used() {
        assert_eq!(meter().line(80).text, "38k of 200k   91% cached   $0.041 of $2.00");
        assert_eq!(meter().line(30).text, "38k of 200k   $0.041 of $2.00");
        assert_eq!(meter().line(15).text, "$0.041 of $2.00");
        assert_eq!(meter().line(5).text, "$0.041");
        assert_eq!(meter().rule(10).text, "━━────────");
    }

    #[test]
    fn usage_says_who_spent_what() {
        let mut meter = meter();
        let usage = Usage { input: 5_000, output: 200, ..Usage::default() };
        meter.add(Some("reviewer"), "b/two", usage, Some(Cost { usd: 0.5, reported: false }));
        insta::assert_snapshot!(meter.page());
    }

    #[test]
    fn an_estimate_stays_an_estimate() {
        let mut meter = meter();
        assert!(meter.reported);
        meter.add(Some("reviewer"), "b/two", Usage::default(), None);
        assert!(!meter.reported);
        meter.add(None, "a/one", Usage::default(), Some(Cost { usd: 1.0, reported: true }));
        assert!(!meter.reported);
    }
}
