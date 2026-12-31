//! What the work costs, always on screen.

use blinkcode_protocol::{Cost, Usage};

use crate::{
    format::{self, Spent},
    look::bar::{NEARLY, percent},
    style::{BAD, SOFT, Style, TEXT, WARN},
    text::Line,
};

/// With this much room the share of the context has its name.
const WITH_NAMES: usize = 12;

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
    /// Turns that have ended, and how long they took together.
    pub prompts: usize,
    pub worked_ms: u64,
}

impl Meter {
    pub fn new(budget: Option<f64>) -> Self {
        Self { budget, ..Self::default() }
    }

    /// Nothing was used yet, and the conversation is as full as it is.
    pub fn begin_anew(&mut self) {
        let Self { context, window, budget, .. } = *self;
        *self = Self { context, window, budget, ..Self::default() };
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

    /// Who used how much, with which model. Whoever cost the most comes first.
    pub fn parts(&self) -> Vec<(Option<&str>, &str, &Usage, Spent)> {
        let mut parts: Vec<_> = self.parts.iter().collect();
        parts.sort_by(|a, b| b.3.usd.total_cmp(&a.3.usd));
        parts
            .into_iter()
            .map(|(who, model, usage, spent)| (who.as_deref(), &**model, usage, *spent))
            .collect()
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
            if share >= NEARLY {
                let end = money.text.len();
                money.restyle(0, end, |_| if share >= 1.0 { BAD.bold() } else { WARN.bold() });
            }
        }
        money
    }

    /// Soon the conversation will be summarized, and then this is no longer quiet.
    fn context_style(&self) -> Style {
        if self.share_of_context() >= NEARLY { WARN.bold() } else { SOFT }
    }

    /// `2% context`: how full the conversation is.
    fn used(&self, has_name: bool) -> Line {
        let percent = percent(self.share_of_context());
        let name = if has_name { " context" } else { "" };
        Line::new(&format!("{percent}{name}"), self.context_style())
    }

    /// Money is on the screen where somebody has set a limit, or wants to see it all the time.
    fn has_money(&self, has_cost: bool) -> bool {
        has_cost || (self.budget.is_some() && self.spent != Spent::default())
    }

    /// Everything where there is little room: `2% context · $0.006 of $2.00`.
    pub fn tight(&self, has_cost: bool) -> Line {
        let mut line = self.used(true);
        if self.has_money(has_cost) {
            line.push(" · ", SOFT);
            line.push_line(&self.money(usize::MAX));
        }
        line
    }

    /// The context, and what was spent of a limit. The context goes first when there is no room.
    pub fn line(&self, room: usize, has_cost: bool) -> Line {
        let named = self.used(true);
        let mut line = if room >= WITH_NAMES || named.width() <= room { named } else { self.used(false) };
        if self.has_money(has_cost) {
            // Money stands at the edge, where the eye finds it without looking.
            let money = self.money(room);
            let has_both = line.width() + 4 + money.width() <= room;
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
        meter.add(None, "a/one", usage, Some(Cost::reported(0.041)));
        meter
    }

    #[test]
    fn the_meter_says_what_was_used() {
        assert_eq!(meter().line(80, false).text, "20% context    $0.041 of $2.00");
        assert_eq!(meter().line(20, false).text, "$0.041 of $2.00");
        assert_eq!(meter().line(5, false).text, "$0.041");
        // Without a limit only those see money who want to.
        let free = Meter { budget: None, ..meter() };
        assert_eq!(free.line(80, false).text, "20% context");
        assert_eq!(free.line(80, true).text, "20% context    $0.041");
        assert_eq!((free.line(5, false).text, free.tight(false).text), ("20%".into(), "20% context".into()));
        assert_eq!(Meter { context: 90, ..free }.line(80, false).text, "1% context");
        assert_eq!(Meter { budget: Some(2.0), ..Meter::default() }.line(80, false).text, "0% context");
    }

    #[test]
    fn an_estimate_stays_an_estimate() {
        let mut meter = meter();
        assert!(meter.reported);
        meter.add(Some("reviewer"), "b/two", Usage::default(), None);
        assert!(!meter.reported);
        meter.add(None, "a/one", Usage::default(), Some(Cost::reported(1.0)));
        assert!(!meter.reported);
    }
}
