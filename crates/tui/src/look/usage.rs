//! How much is left, how full the conversation is, and what it cost: bars first, numbers below them.

use super::signs::GAP;
use crate::{
    format::{self, credits, dollars, in_credits},
    meter::Meter,
    style::{ACCENT, BAD, FAINT, SOFT, Style, TEXT, WARN},
    text::{self, Line, wrap},
    usage::{Account, KeyLimit, Payer, Status, Usage, Week},
};

/// The column that says what a row is about, with the space after it.
const NAMES: usize = 16;
const NARROW_NAMES: usize = 14;
/// The widest a bar gets. A longer one says nothing more.
const WIDEST: usize = 56;
/// From this share on something soon runs out.
const NEARLY: f64 = 0.85;
const FULL: &str = "█";
const EMPTY: &str = "░";
const STEPS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

/// All rows of the page below its title.
pub fn rows(usage: &Usage, meter: &Meter, width: usize) -> Vec<Line> {
    let page = Page { usage, meter, width, names: if width < 60 { NARROW_NAMES } else { NAMES } };
    let parts = if usage.has_details { page.details() } else { page.overview() };
    let mut out = Vec::new();
    for part in parts.into_iter().filter(|part| !part.is_empty()) {
        if !out.is_empty() {
            out.push(Line::default());
        }
        out.extend(part);
    }
    out
}

/// Who pays, for the right end of the title.
pub fn payer(usage: &Usage) -> String {
    match &usage.payer {
        Some(Payer::Other(name)) => text::exact(name).into_owned(),
        Some(_) => {
            let plan = usage.known_account().and_then(|account| account.plan.as_deref()).unwrap_or_default();
            format!("Blink {}", text::exact(plan)).trim_end().to_owned()
        }
        None => String::new(),
    }
}

struct Page<'a> {
    usage: &'a Usage,
    meter: &'a Meter,
    width: usize,
    names: usize,
}

impl Page<'_> {
    fn overview(&self) -> Vec<Vec<Line>> {
        let mut out = Vec::new();
        // An account that is still asked has its place, so that nothing moves when it answers.
        if self.usage.payer.as_ref().is_none_or(|payer| *payer == Payer::Blink) {
            out.push(self.plan());
        }
        out.push(self.context());
        if self.usage.payer == Some(Payer::Blink) {
            out.push(self.balance());
        }
        out.push(vec![self.session()]);
        out.push(self.week());
        out.extend(
            self.usage.known_account().and_then(|account| account.key.as_ref()).map(|key| self.key(key)),
        );
        out
    }

    /// Always two rows.
    fn plan(&self) -> Vec<Line> {
        let name = "Plan credits";
        let Some(account) = &self.usage.account else {
            return vec![self.bar(name, 0.0, ""), self.below("Asking your account", SOFT)];
        };
        let Some(Account { allowance, credits_left, extra, .. }) = account else {
            return vec![self.row(name, "Your account didn't answer", SOFT), Line::default()];
        };
        let Some(allowance) = allowance else {
            let left = credits_left.map(|left| format!("{} left", credits(left)));
            return vec![self.row(name, &left.unwrap_or_else(|| "none".to_owned()), TEXT), Line::default()];
        };
        let left = (allowance.limit - allowance.used).max(0.0);
        let mut words = Line::new(&format!("{} of {} left", credits(left), credits(allowance.limit)), TEXT);
        if let Some(day) = &allowance.new_on {
            words.push(&format!(", new on {day}"), SOFT);
        }
        if let Some(extra) = extra.filter(|extra| *extra > 0.0) {
            words.push(&format!(", + {} extra", credits(extra)), SOFT);
        }
        vec![self.bar(name, allowance.used / allowance.limit, "used"), self.named("", &words)]
    }

    fn context(&self) -> Vec<Line> {
        let Meter { context, window, .. } = *self.meter;
        if window == 0 {
            return vec![self.row("Context", "Empty", SOFT)];
        }
        let mut words = Line::new(&format!("{} of {}", format::count(context), format::count(window)), TEXT);
        if context > 0 {
            words.push(", /compact makes room", SOFT);
        }
        vec![self.bar("Context", context as f64 / window as f64, "full"), self.named("", &words)]
    }

    fn balance(&self) -> Vec<Line> {
        let mut words = Line::default();
        match self.usage.known_account().and_then(|account| account.balance) {
            Some(balance) => {
                // An amount above nothing is never shown as nothing.
                let is_little = balance > 0.0 && balance < 0.01;
                let shown = if is_little { "less than $0.01".to_owned() } else { format!("${balance:.2}") };
                words.push(&shown, TEXT);
                words.push(&format!("{GAP}pays the provider's own price, before your credits"), SOFT);
            }
            None if self.usage.account.is_none() => words.push("…", SOFT),
            None => return Vec::new(),
        }
        vec![self.named("AI balance", &words)]
    }

    fn session(&self) -> Line {
        let Meter { prompts, worked_ms, total, .. } = *self.meter;
        if prompts == 0 {
            return self.row("This session", "Nothing yet", SOFT);
        }
        let mut words = Line::new(&self.spent(), TEXT.bold());
        let tokens = format::count(total.input + total.output);
        let what = [
            format::plural(prompts, "prompt", "prompts"),
            format::elapsed(worked_ms),
            format!("{tokens} tokens"),
        ];
        words.push(&format!("{GAP}{}", what.join(", ")), SOFT);
        self.named("This session", &words)
    }

    /// Without any price the tokens say more than "no price".
    fn spent(&self) -> String {
        let spent = self.meter.spent;
        let mark = if self.meter.reported || spent.usd == 0.0 { "" } else { "about " };
        format!("{mark}{}", spent.text())
    }

    /// Always three rows.
    fn week(&self) -> Vec<Line> {
        let name = "Last 7 days";
        let Some(week) = &self.usage.week else {
            return vec![self.row(name, "…", SOFT), Line::default(), Line::default()];
        };
        let Some(Week { days, spent, models }) = week else {
            return vec![self.row(name, "Nothing yet", SOFT)];
        };
        let most = days.iter().map(|(_, value)| *value).fold(0.0, f64::max);
        let (mut bars, mut labels) = (Line::default(), Line::default());
        for (at, (day, value)) in days.iter().enumerate() {
            let is_today = at + 1 == days.len();
            let step = if *value > 0.0 && most > 0.0 {
                STEPS[((value / most * 7.0).ceil() as usize).min(7)]
            } else {
                "·"
            };
            let style = if is_today { ACCENT } else { SOFT };
            bars.push(&step.repeat(3), if *value > 0.0 { style } else { FAINT });
            labels.push(&format!("{day:<3}"), if is_today { TEXT } else { SOFT });
            bars.push("  ", TEXT);
            labels.push("  ", TEXT);
        }
        bars.push(&format!(" {}", spent.text()), TEXT.bold());
        let mut used = Line::default();
        for (model, share) in models.iter().take(2) {
            used.push(if used.is_empty() { "" } else { GAP }, TEXT);
            used.push(&text::exact(model), TEXT);
            used.push(&format!(" {}", percent(*share)), SOFT);
        }
        vec![self.named(name, &bars), self.named("", &labels), self.named("", &used)]
    }

    fn key(&self, key: &KeyLimit) -> Vec<Line> {
        let mut words = Line::new(&format!("{} of {} left", dollars(key.left), dollars(key.limit)), TEXT);
        if let Some(day) = &key.new_on {
            words.push(&format!(", new on {day}"), SOFT);
        }
        vec![
            self.bar("Limit of key", 1.0 - key.left / key.limit.max(f64::EPSILON), "used"),
            self.named("", &words),
        ]
    }

    /// Where the tokens and the money went.
    fn details(&self) -> Vec<Vec<Line>> {
        let total = self.meter.total;
        let fresh = total.input.saturating_sub(total.cache_read);
        let mut tokens = vec![Line::new("Tokens of this session", TEXT.bold())];
        let mut row = |name: &str, count: u64, is_always: bool| {
            if count > 0 || is_always {
                tokens.push(columns(
                    &[(name, SOFT)],
                    &[(&format::thousands(count), TEXT)],
                    self.width.min(48),
                ));
            }
        };
        row("Read from the cache", total.cache_read, true);
        row("Read at the full price", fresh, true);
        row("Written to the cache", total.cache_write, false);
        row("Written by the model", total.output, true);
        row("Of that, thinking", total.reasoning, false);
        let mut out = vec![tokens];
        let parts = self.meter.parts();
        if parts.len() > 1 {
            let mut who = vec![Line::new("Who used them", TEXT.bold())];
            for (agent, model, usage, spent) in parts {
                let count =
                    format!("{} in{GAP}{} out", format::count(usage.input), format::count(usage.output));
                let agent = text::exact(agent.unwrap_or("You and the main agent"));
                let model = text::exact(model.rsplit('/').next().unwrap_or(model));
                let names = [(&*agent, TEXT), (GAP, TEXT), (&*model, SOFT)];
                who.push(columns(&names, &[(&count, SOFT), (GAP, TEXT), (&spent.text(), TEXT)], self.width));
            }
            out.push(who);
        }
        if let Some([today, week, month]) = self.usage.known_account().and_then(|account| account.spent) {
            let words = format!(
                "{} today, {} this week, {} this month",
                dollars(today),
                dollars(week),
                dollars(month)
            );
            out.push(vec![
                Line::new("Spent with this key, wherever it is used", TEXT.bold()),
                Line::new(&words, SOFT),
            ]);
        }
        out
    }

    /// `Context   ███░░░░░   38% full`
    fn bar(&self, name: &str, share: f64, word: &str) -> Line {
        let share = if share.is_finite() { share.clamp(0.0, 1.0) } else { 0.0 };
        let words = if word.is_empty() { String::new() } else { format!("{} {word}", percent(share)) };
        let room = self.width.saturating_sub(self.names + GAP.len() + "100% used".len()).min(WIDEST);
        // Something is never drawn as nothing, nor nearly all as all.
        let mut filled = (share * room as f64).round() as usize;
        if share > 0.0 && share < 1.0 {
            filled = filled.clamp(1.min(room), room.saturating_sub(1));
        }
        let style = if share >= 1.0 {
            BAD
        } else if share >= NEARLY {
            WARN
        } else {
            ACCENT
        };
        let mut line = Line::new(&format!("{name:<0$}", self.names), SOFT);
        line.push(&FULL.repeat(filled), style);
        line.push(&EMPTY.repeat(room - filled), FAINT);
        line.push(&format!("{GAP}{words}"), if share >= NEARLY { style.bold() } else { TEXT.bold() });
        line
    }

    fn row(&self, name: &str, words: &str, style: Style) -> Line {
        self.named(name, &Line::new(words, style))
    }

    fn below(&self, words: &str, style: Style) -> Line {
        self.row("", words, style)
    }

    fn named(&self, name: &str, words: &Line) -> Line {
        let mut line = Line::new(&format!("{name:<0$}", self.names), SOFT);
        line.push_line(words);
        cut(line, self.width)
    }
}

/// Whole percents. A little is never none, and nearly all is never all.
fn percent(share: f64) -> String {
    let number = share * 100.0;
    if number > 0.0 && number < 1.0 { "1%".to_owned() } else { format!("{}%", number.floor()) }
}

fn cut(line: Line, width: usize) -> Line {
    if line.width() > width { line.slice(0, text::byte_at(&line.text, width)) } else { line }
}

/// Words at the left edge and at the right one.
fn columns(left: &[(&str, Style)], right: &[(&str, Style)], width: usize) -> Line {
    let (mut line, mut end) = (Line::default(), Line::default());
    left.iter().for_each(|(words, style)| line.push(words, *style));
    right.iter().for_each(|(words, style)| end.push(words, *style));
    let room = width.saturating_sub(end.width() + 1);
    line = cut(line, room);
    line.push(&" ".repeat(width.saturating_sub(line.width() + end.width())), TEXT);
    line.push_line(&end);
    line
}

/// The same for somebody who hears the screen or looks at it in the scrollback: words, no bars.
pub fn in_words(usage: &Usage, meter: &Meter) -> Vec<String> {
    let mut out = Vec::new();
    let account = usage.known_account();
    let payer = payer(usage);
    if !payer.is_empty() {
        out.push(format!("Paid by: {payer}"));
    }
    if let Some(account) = account {
        match &account.allowance {
            Some(allowance) => {
                let day = allowance.new_on.as_ref().map(|day| format!(", new on {day}"));
                out.push(format!(
                    "Plan credits: {} used, {} of {} left{}",
                    percent(allowance.used / allowance.limit),
                    credits((allowance.limit - allowance.used).max(0.0)),
                    credits(allowance.limit),
                    day.unwrap_or_default()
                ));
                out.extend(
                    account
                        .extra
                        .filter(|extra| *extra > 0.0)
                        .map(|extra| format!("Extra: {}", in_credits(extra))),
                );
            }
            None => {
                out.extend(account.credits_left.map(|left| format!("Plan credits: {} left", credits(left))))
            }
        }
        out.extend(account.balance.map(|balance| format!("AI balance: ${balance:.2}")));
    }
    if meter.window > 0 {
        out.push(format!(
            "Context: {} full, {} of {}",
            percent(meter.context as f64 / meter.window as f64),
            format::count(meter.context),
            format::count(meter.window)
        ));
    }
    let prompts = format::plural(meter.prompts, "prompt", "prompts");
    out.push(format!(
        "This session: {}, {prompts}, {}",
        meter.spent.text(),
        format::elapsed(meter.worked_ms)
    ));
    if let Some(Some(week)) = &usage.week {
        let models = week
            .models
            .iter()
            .take(2)
            .map(|(model, share)| format!("{} {}", text::exact(model), percent(*share)));
        out.push(format!("Last 7 days: {}, {}", week.spent.text(), models.collect::<Vec<_>>().join(", ")));
    }
    out
}

/// `/status`: what the screen knows itself, the account and how full the conversation is. The rest is one key
/// away.
pub fn status(status: &Status, own: &[(&str, &str)], meter: &Meter, width: usize) -> Vec<Line> {
    let usage = Usage::default();
    let page = Page { usage: &usage, meter, width, names: if width < 60 { NARROW_NAMES } else { NAMES } };
    let more = status.more.as_deref().unwrap_or_default();
    let rows_of = |name: &str, value: &str| {
        let mut out = Vec::new();
        let first = Line::new(&format!("{name:<0$}", page.names), SOFT);
        let next = Line::new(&" ".repeat(page.names), SOFT);
        wrap(&Line::new(&text::exact(value).replace('\n', " "), TEXT), width, &first, &next, &mut out);
        out
    };
    let is_account = |name: &str| name == "Sign-in";
    if status.has_details {
        let rest = more.iter().filter(|(name, value)| !is_account(name) && !value.is_empty());
        return rest.flat_map(|(name, value)| rows_of(name, value)).collect();
    }
    let mut out: Vec<Line> = own
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .flat_map(|(name, value)| rows_of(name, value))
        .collect();
    let account = more.iter().find(|(name, _)| is_account(name)).map_or("…", |(_, value)| value);
    out.extend(rows_of("Account", account));
    out.push(Line::default());
    out.extend(page.context());
    out
}
