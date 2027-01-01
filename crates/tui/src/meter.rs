//! What the work costs, always on screen.

use blinkcode_protocol::{Cost, Event, EventBody, Usage};

use crate::{
    format::{self, Receivers, Spent, records_who_paid},
    look::bar::{NEARLY, in_words, percent},
    style::{BAD, SOFT, Style, TEXT, WARN},
    text::Line,
};

const SHORT: &str = " context";
const WHOLE: &str = " of context used";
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
    /// The model that `window` is of.
    pub counted_for: String,
    pub budget: Option<f64>,
    /// The same total by who used it: the agent, or `None` for the main one, and the model.
    parts: Vec<(Option<String>, String, Usage, Spent)>,
    /// Turns that have ended, and how long they took together.
    pub prompts: usize,
    pub worked_ms: u64,
    /// What is counted now comes from a version that didn't write down who paid.
    pub is_unrecorded: bool,
    /// Who was paid.
    pub receivers: Receivers,
    /// The provider the session began with, when it wasn't Blink.
    first: Option<String>,
}

impl Meter {
    pub fn new(budget: Option<f64>) -> Self {
        Self { budget, ..Self::default() }
    }

    /// Which version counted what comes now. In a session that goes on, what it did before comes first, and then
    /// the mode that holds now, without a number. From there on it is this one.
    pub fn hear(&mut self, event: &Event) {
        match &event.body {
            EventBody::SessionStarted { version, provider, .. } => {
                self.is_unrecorded = !records_who_paid(version);
                self.first.clone_from(provider);
            }
            EventBody::PermissionModeChanged { .. } if event.seq == 0 => self.is_unrecorded = false,
            _ => {}
        }
    }

    /// Nothing was used yet, and the conversation is as full as it is.
    pub fn begin_anew(&mut self) {
        let Self { context, window, budget, .. } = *self;
        *self = Self { context, window, budget, first: self.first.take(), ..Self::default() };
    }

    /// Who was paid for a call in this session, when it wasn't Blink.
    pub fn other_provider(&self, paid: Option<&str>, model: &str) -> Option<String> {
        format::other_provider(paid, model, self.first.as_deref())
    }

    /// `other`: the provider, when it isn't Blink.
    pub fn add(
        &mut self,
        agent: Option<&str>,
        other: Option<&str>,
        model: &str,
        usage: Usage,
        cost: Option<Cost>,
    ) {
        let count = match other {
            Some(_) => Spent::add_of_another,
            None if self.is_unrecorded => Spent::add_unrecorded,
            None => Spent::add,
        };
        let mut spent = Spent::default();
        count(&mut spent, cost);
        self.receivers.add(other, spent);
        let known = self.parts.iter_mut().find(|(who, what, ..)| who.as_deref() == agent && what == model);
        match known {
            Some((.., tokens, spent)) => {
                *tokens += usage;
                count(spent, cost);
            }
            None => {
                let mut spent = Spent::default();
                count(&mut spent, cost);
                self.parts.push((agent.map(str::to_owned), model.to_owned(), usage, spent));
            }
        }
        self.reported =
            cost.is_some_and(|cost| cost.reported) && (self.reported || self.total == Usage::default());
        self.total += usage;
        count(&mut self.spent, cost);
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

    /// `2% context`: how full the conversation is. Before the first answer there is nothing to say about it.
    fn used(&self, name: &str) -> Line {
        if self.context == 0 {
            return Line::default();
        }
        // The same words as on the page of `/usage`, where there is room for them.
        let share = self.share_of_context();
        let share = if name == WHOLE { in_words(share) } else { percent(share) };
        Line::new(&format!("{share}{name}"), self.context_style())
    }

    /// How many cells of a line of this meter say how full the conversation is.
    pub fn width_of_context(&self, line: &Line) -> usize {
        let all = [WHOLE, SHORT, ""].map(|name| self.used(name));
        all.iter().find(|used| line.text.starts_with(&used.text)).map_or(0, Line::width)
    }

    /// Money is on the screen where somebody has set a limit, or wants to see it all the time.
    fn has_money(&self, has_cost: bool) -> bool {
        has_cost || (self.budget.is_some() && self.spent != Spent::default())
    }

    /// Everything where there is little room: `2% context · $0.006 of $2.00`.
    pub fn tight(&self, has_cost: bool) -> Line {
        let mut line = self.used(SHORT);
        if self.has_money(has_cost) {
            line.push(if line.is_empty() { "" } else { " · " }, SOFT);
            line.push_line(&self.money(usize::MAX));
        }
        line
    }

    /// The context, and what was spent of a limit. The context goes first when there is no room. `is_whole` says it in
    /// words that nobody has to know.
    pub fn line(&self, room: usize, has_cost: bool, is_whole: bool) -> Line {
        let whole = self.used(WHOLE);
        let named = self.used(SHORT);
        let mut line = match room {
            _ if is_whole && whole.width() <= room => whole,
            WITH_NAMES.. => named,
            _ if named.width() <= room => named,
            _ => self.used(""),
        };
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
        meter.add(None, None, "a/one", usage, Some(Cost::reported(0.041)));
        meter
    }

    #[test]
    fn the_meter_says_what_was_used() {
        let line = |meter: &Meter, room, has_cost| meter.line(room, has_cost, false).text;
        assert_eq!(line(&meter(), 80, false), "20% context    $0.041 of $2.00");
        assert_eq!(line(&meter(), 20, false), "$0.041 of $2.00");
        assert_eq!(line(&meter(), 5, false), "$0.041");
        // Without a limit only those see money who want to.
        let free = Meter { budget: None, ..meter() };
        assert_eq!(line(&free, 80, false), "20% context");
        assert_eq!(free.line(80, false, true).text, "20% of context used");
        assert_eq!(line(&free, 80, true), "20% context    $0.041");
        assert_eq!((line(&free, 5, false), free.tight(false).text), ("20%".into(), "20% context".into()));
        assert_eq!(line(&Meter { context: 90, ..free }, 80, false), "1% context");
        // Nothing was sent yet.
        let new = Meter { budget: Some(2.0), ..Meter::default() };
        assert_eq!((line(&new, 80, false), line(&new, 80, true)), (String::new(), "$0.00 of $2.00".into()));
        assert_eq!(new.tight(true).text, "$0.00 of $2.00");
    }

    /// Sessions up to 0.1.4 have only the name of the model. Blink's are `blink:` in a session of another provider.
    #[test]
    fn who_was_paid_is_known_in_every_session() {
        let other = format::other_provider;
        let is = |found: Option<String>, name: Option<&str>| assert_eq!(found.as_deref(), name);
        // Written down, it counts whatever the name looks like.
        is(other(Some("work"), "quick", None), Some("work"));
        is(other(Some("blink"), "quick:one", Some("work")), None);
        // Begun with Blink.
        is(other(None, "maker/model:free", None), None);
        is(other(None, "work:quick", None), Some("work"));
        // Begun with another one, whose models can have a colon in their name.
        is(other(None, "quick", Some("work")), Some("work"));
        is(other(None, "qwen3.5:4b", Some("ollama")), Some("ollama"));
        is(other(None, "blink:maker/model", Some("work")), None);
    }

    #[test]
    fn an_estimate_stays_an_estimate() {
        let mut meter = meter();
        assert!(meter.reported);
        meter.add(Some("reviewer"), None, "b/two", Usage::default(), None);
        assert!(!meter.reported);
        meter.add(None, None, "a/one", Usage::default(), Some(Cost::reported(1.0)));
        assert!(!meter.reported);
    }
}
