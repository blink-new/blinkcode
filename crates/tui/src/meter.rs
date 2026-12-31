//! What the work costs, always on screen.

use blinkcode_protocol::{Cost, Usage};

use crate::{
    format::{self, Spent},
    style::{BAD, SOFT, Style, TEXT, WARN},
    text::{self, Line},
};

/// From this share on the conversation is about to be compacted, or the budget to run out.
const NEARLY_FULL: f64 = 0.85;
/// With this much room the share of the context has its name.
const WITH_NAMES: usize = 13;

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

    /// What was spent, and of how much when there is room for that.
    fn money(&self, room: usize) -> Line {
        let mut money = Line::new(&self.spent.text(), SOFT);
        if let Some(budget) = self.budget {
            let of_budget = format!(" of {}", format::dollars(budget));
            if money.width() + of_budget.len() <= room {
                money.push(&of_budget, SOFT);
            }
            let share = self.spent.usd / budget.max(f64::EPSILON);
            if share >= NEARLY_FULL {
                let end = money.text.len();
                money.restyle(0, end, |_| if share >= 1.0 { BAD.bold() } else { WARN.bold() });
            }
        }
        money
    }

    /// Soon the conversation will be summarized, and then this is no longer quiet.
    fn context_style(&self) -> Style {
        if self.share_of_context() >= NEARLY_FULL { WARN.bold() } else { SOFT }
    }

    /// `2% of context`: how full the conversation is, once there is one.
    fn used(&self, has_name: bool) -> Option<Line> {
        let percent = (self.share_of_context() * 100.0).ceil();
        let name = if has_name { " of context" } else { "" };
        (percent > 0.0).then(|| Line::new(&format!("{percent}%{name}"), self.context_style()))
    }

    /// Money is on the screen where somebody has set a limit, or wants to see it all the time.
    fn has_money(&self, has_cost: bool) -> bool {
        has_cost || self.budget.is_some()
    }

    /// Everything where there is little room: `2% of context · $0.006 of $2.00`.
    pub fn tight(&self, has_cost: bool) -> Line {
        let mut line = self.used(true).unwrap_or_default();
        if self.has_money(has_cost) {
            line.push(if line.is_empty() { "" } else { " · " }, SOFT);
            line.push_line(&self.money(usize::MAX));
        }
        line
    }

    /// The context, and what was spent of a limit. The context goes first when there is no room.
    pub fn line(&self, room: usize, has_cost: bool) -> Line {
        let mut line = self.used(room >= WITH_NAMES).unwrap_or_default();
        if self.has_money(has_cost) {
            // Money stands at the edge, where the eye finds it without looking.
            let money = self.money(room);
            let has_both = !line.is_empty() && line.width() + 4 + money.width() <= room;
            line = if has_both { line } else { Line::default() };
            line.push(if has_both { "    " } else { "" }, TEXT);
            line.push_line(&money);
        }
        if line.width() <= room || self.has_money(has_cost) { line } else { Line::default() }
    }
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
        assert_eq!(meter().line(80, false).text, "20% of context    $0.041 of $2.00");
        assert_eq!(meter().line(20, false).text, "$0.041 of $2.00");
        assert_eq!(meter().line(5, false).text, "$0.041");
        // Without a limit only those see money who want to.
        let free = Meter { budget: None, ..meter() };
        assert_eq!(free.line(80, false).text, "20% of context");
        assert_eq!(free.line(80, true).text, "20% of context    $0.041");
        assert_eq!(
            (free.line(5, false).text, free.tight(false).text),
            ("20%".into(), "20% of context".into())
        );
        assert_eq!(Meter { context: 90, ..free }.line(80, false).text, "1% of context");
        assert_eq!(Meter::default().line(80, false).text, "");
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
