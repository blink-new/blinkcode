//! How much is left, how full the conversation is, and what it cost: bars first, numbers below them.

use super::{
    bar::{bar, percent, percents},
    signs::{GAP, POINT},
    start::notes_in_words,
};
use crate::{
    format::{self, Spent, credits, dollars, in_credits},
    meter::Meter,
    style::{ACCENT, FAINT, SOFT, Style, TEXT},
    text::{self, Line, wrap},
    usage::{Account, KeyLimit, Payer, Status, Usage, Week},
};

/// The column that says what a row is about, with the space after it.
const NAMES: usize = 16;
const NARROW_NAMES: usize = 14;
const OWN_PRICE: &str = "pays the provider's own price";
const STEPS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

/// All rows of the page below its title.
pub fn rows(usage: &Usage, meter: &Meter, width: usize) -> Vec<Line> {
    let page = Page { usage, meter, width, names: if width < 60 { NARROW_NAMES } else { NAMES } };
    let mut parts = if usage.has_details { page.details() } else { page.overview() };
    parts.push(page.address());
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
        out.push(vec![self.session()]);
        out.push(self.week());
        // Whether these two are there is known last, so they stand where they move nothing.
        out.push(self.balance());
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
            let why = if self.usage.is_offline { "Offline" } else { "Your account didn't answer" };
            return vec![self.row(name, why, SOFT), Line::default()];
        };
        let Some(allowance) = allowance else {
            // Who has no credits pays in dollars.
            if let Some(balance) = self.in_dollars() {
                return vec![
                    self.row("AI balance", &money(balance), TEXT.bold()),
                    self.row("", OWN_PRICE, SOFT),
                ];
            }
            let left = credits_left.map(|left| format!("{} left", credits(left)));
            return vec![self.row(name, &left.unwrap_or_else(|| "none".to_owned()), TEXT), Line::default()];
        };
        let left = (allowance.limit - allowance.used).max(0.0);
        let words = [
            (format!("{} of {} left", credits(left), credits(allowance.limit)), TEXT),
            (allowance.new_on.as_ref().map(|day| format!(", resets {day}")).unwrap_or_default(), SOFT),
            (extra_words(*extra).map(|extra| format!(", + {extra}")).unwrap_or_default(), SOFT),
        ];
        vec![self.bar(name, allowance.used / allowance.limit, "used"), self.fitting("", &words)]
    }

    fn context(&self) -> Vec<Line> {
        let Meter { context, window, .. } = *self.meter;
        if window == 0 {
            return vec![self.row("Context", "Empty", SOFT)];
        }
        let room = if context * 2 >= window { ", /compact makes room" } else { "" };
        let words = [
            (format!("{} of {}", format::count(context), format::count(window)), TEXT),
            (room.to_owned(), SOFT),
        ];
        vec![self.bar("Context", context as f64 / window as f64, "full"), self.fitting("", &words)]
    }

    /// The balance of somebody who has no credits at all.
    fn in_dollars(&self) -> Option<f64> {
        let account = self.usage.known_account()?;
        let has_credits = account.allowance.is_some() || account.credits_left.is_some_and(|left| left > 0.0);
        account.balance.filter(|balance| *balance > 0.0 && !has_credits)
    }

    /// Only when there is money in it.
    fn balance(&self) -> Vec<Line> {
        if self.in_dollars().is_some() {
            return Vec::new();
        }
        let Some((balance, [next, then])) = self.usage.known_account().and_then(next_payer) else {
            return Vec::new();
        };
        let words = [(money(balance), TEXT), (format!("{GAP}{next}"), SOFT), (then.to_owned(), SOFT)];
        vec![self.fitting("AI balance", &words)]
    }

    fn session(&self) -> Line {
        let Meter { prompts, worked_ms, total, .. } = *self.meter;
        if prompts == 0 {
            return self.row("This session", "Nothing yet", SOFT);
        }
        let tokens = format::count(total.input + total.output);
        let words = [
            (self.spent(), TEXT.bold()),
            (who_paid(self.usage, self.meter.spent).to_owned(), SOFT),
            (format!("{GAP}{}", format::plural(prompts, "prompt", "prompts")), SOFT),
            (format!(", {}", format::elapsed(worked_ms)), SOFT),
            (format!(", {tokens} tokens"), SOFT),
        ];
        self.fitting("This session", &words)
    }

    /// Without any price the tokens say more than "no price".
    fn spent(&self) -> String {
        let spent = self.meter.spent;
        let mark = if self.meter.reported || spent.usd == 0.0 { "" } else { "about " };
        in_short(self.usage, spent, mark)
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
        let total = in_short(self.usage, *spent, "");
        // An amount is never cut. Where there is no place for it beside the bars it stands before the models.
        let is_beside = self.names + bars.width() + 1 + text::width(&total) <= self.width;
        if is_beside {
            bars.push(&format!(" {total}"), TEXT.bold());
        }
        let mut words = vec![(if is_beside { String::new() } else { total }, TEXT.bold())];
        for ((model, _), share) in models.iter().zip(shares(models)).take(2) {
            let gap = if words.iter().all(|(words, _)| words.is_empty()) { "" } else { GAP };
            let share = if models.len() > 1 { format!(" {share}") } else { String::new() };
            words.push((format!("{gap}{}{share}", text::exact(model)), SOFT));
        }
        let used = self.fitting("", &words);
        vec![self.named(name, &bars), self.named("", &labels), used]
    }

    fn key(&self, key: &KeyLimit) -> Vec<Line> {
        let words = [
            (format!("{} of {} left", dollars(key.left), dollars(key.limit)), TEXT),
            (key.new_on.as_ref().map(|day| format!(", resets {day}")).unwrap_or_default(), SOFT),
        ];
        vec![
            self.bar("Limit of key", 1.0 - key.left / key.limit.max(f64::EPSILON), "used"),
            self.fitting("", &words),
        ]
    }

    /// Where money is added. It is copied from here, so it is never cut.
    fn address(&self) -> Vec<Line> {
        let page = self.usage.known_account().and_then(|account| account.page.as_deref());
        let Some(page) = page.filter(|_| self.usage.has_address) else { return Vec::new() };
        let page = text::exact(page);
        let mut out = Vec::new();
        if self.names + text::width(&page) <= self.width {
            out.push(self.row("Add money", &page, TEXT));
        } else {
            out.push(Line::new("Add money", SOFT));
            wrap(&Line::new(&page, TEXT), self.width, &Line::default(), &Line::default(), &mut out);
        }
        out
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
                who.push(columns(
                    &names,
                    &[(&count, SOFT), (GAP, TEXT), (&in_short(self.usage, spent, ""), TEXT)],
                    self.width,
                ));
            }
            out.push(who);
        }
        let account = self.usage.known_account();
        if let Some(extra) = account.and_then(|account| extra_words(account.extra)) {
            let words = format!("{extra}, which stay when the others are new");
            out.push(vec![Line::new("Beside your plan", TEXT.bold()), Line::new(&words, SOFT)]);
        }
        // Three times nothing says nothing.
        if let Some([today, week, month]) =
            account.and_then(|account| account.spent).filter(|spent| spent.iter().any(|usd| *usd > 0.0))
        {
            let [today, week, month] = [today, week, month].map(dollars);
            let words = format!("{today} today, {week} this week, {month} this month");
            let mut spent =
                vec![Line::new("Spent with this key, on any computer", TEXT.bold()), Line::new(&words, SOFT)];
            if may_pay_in_credits(self.usage) {
                spent.push(Line::new("Credits count at their worth in dollars", SOFT));
            }
            out.push(spent);
        }
        out
    }

    /// `Context   ███░░░░░   38% full`
    fn bar(&self, name: &str, share: f64, word: &str) -> Line {
        let mut line = Line::new(&format!("{name:<0$}", self.names), SOFT);
        line.push_line(&bar(share, word, self.width.saturating_sub(self.names)));
        cut(line, self.width)
    }

    fn row(&self, name: &str, words: &str, style: Style) -> Line {
        self.named(name, &Line::new(words, style))
    }

    fn below(&self, words: &str, style: Style) -> Line {
        self.row("", words, style)
    }

    /// Each part stands there whole or not at all. The first one always does.
    fn fitting(&self, name: &str, parts: &[(String, Style)]) -> Line {
        let mut words = Line::default();
        for (part, style) in parts {
            if !words.is_empty() && self.names + words.width() + text::width(part) > self.width {
                break;
            }
            words.push(part, *style);
        }
        self.named(name, &words)
    }

    fn named(&self, name: &str, words: &Line) -> Line {
        let mut line = Line::new(&format!("{name:<0$}", self.names), SOFT);
        line.push_line(words);
        cut(line, self.width)
    }
}

/// The service takes the balance first, and the credits of the plan for a call that it can't pay. So with money in
/// it, this is what the next call is paid with. Without any there is nothing to say: only the credits are left.
fn next_payer(account: &Account) -> Option<(f64, [&'static str; 2])> {
    // No call starts on less.
    const LEAST_CREDITS: f64 = 1.0;
    let balance = account.balance.filter(|balance| *balance > 0.0)?;
    let has_credits = account.credits_left.is_some_and(|left| left >= LEAST_CREDITS);
    let then = if has_credits { ", then your plan credits" } else { "" };
    Some((balance, ["pays next while it lasts", then]))
}

/// Credits that paid for all of it say where they came from, when somebody has a balance too.
fn who_paid(usage: &Usage, spent: Spent) -> &'static str {
    let has_both = usage.known_account().and_then(next_payer).is_some();
    let is_all = spent.credits > 0.0 && spent.in_dollars + spent.unrecorded == 0.0 && !spent.has_unknown;
    if has_both && is_all { " from your plan" } else { "" }
}

/// `40 extra`, when there are any.
fn extra_words(extra: Option<f64>) -> Option<String> {
    extra.filter(|extra| *extra > 0.0).map(|extra| format!("{} extra", credits(extra)))
}

/// Somebody has or may have credits, so what a call was worth in dollars doesn't say that it was paid in them.
fn may_pay_in_credits(usage: &Usage) -> bool {
    match (&usage.payer, usage.known_account()) {
        (Some(Payer::Other(_)), _) => false,
        (_, Some(account)) => {
            account.allowance.is_some() || account.credits_left.is_some_and(|left| left > 0.0)
        }
        _ => true,
    }
}

/// Of a fraction of a cent "$0.00" would say that it was free. What nobody wrote down is said to be that.
fn in_short(usage: &Usage, mut spent: Spent, mark: &str) -> String {
    if spent.unrecorded > 0.0 && may_pay_in_credits(usage) {
        spent = Spent { usd: spent.usd - spent.unrecorded, unrecorded: 0.0, ..spent };
        let has_more = spent.credits > 0.0 || spent.in_dollars > 0.0;
        return if has_more {
            format!("{}, some not recorded", in_short(usage, spent, mark))
        } else {
            "payment not recorded".to_owned()
        };
    }
    let is_little = spent.credits == 0.0 && spent.usd > 0.0 && spent.usd < 0.01 && !spent.has_unknown;
    if is_little { "less than a cent".to_owned() } else { format!("{mark}{}", spent.text()) }
}

/// A balance to the cent. An amount above nothing is never shown as nothing.
fn money(balance: f64) -> String {
    if balance > 0.0 && balance < 0.01 { "less than $0.01".to_owned() } else { format!("${balance:.2}") }
}

fn cut(line: Line, width: usize) -> Line {
    if line.width() > width { line.slice(0, text::byte_at(&line.text, width)) } else { line }
}

fn shares(models: &[(String, f64)]) -> Vec<String> {
    percents(&models.iter().map(|(_, share)| *share).collect::<Vec<_>>())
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
pub fn read_out(usage: &Usage, meter: &Meter) -> Vec<String> {
    let mut out = Vec::new();
    let account = usage.known_account();
    let payer = payer(usage);
    if !payer.is_empty() {
        out.push(format!("Paid by: {payer}"));
    }
    if let Some(account) = account {
        match &account.allowance {
            Some(allowance) => {
                let day = allowance.new_on.as_ref().map(|day| format!(", resets {day}"));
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
        out.extend(
            next_payer(account)
                .map(|(balance, [next, then])| format!("AI balance: {}, {next}{then}", money(balance))),
        );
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
        "This session: {}{}, {prompts}, {}",
        in_short(usage, meter.spent, ""),
        who_paid(usage, meter.spent),
        format::elapsed(meter.worked_ms)
    ));
    if let Some(Some(week)) = &usage.week {
        let models = week
            .models
            .iter()
            .zip(shares(&week.models))
            .take(2)
            .map(|((model, _), share)| format!("{} {share}", text::exact(model)));
        out.push(format!(
            "Last 7 days: {}, {}",
            in_short(usage, week.spent, ""),
            models.collect::<Vec<_>>().join(", ")
        ));
    }
    out
}

/// `/status`: what the screen knows itself, the account and how full the conversation is. The rest is one key
/// away.
pub fn status(
    status: &Status,
    own: &[(&str, &str)],
    servers: &str,
    meter: &Meter,
    width: usize,
) -> Vec<Line> {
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
    // Of what comes from outside, these belong to the first look.
    const FIRST: [&str; 4] = ["Session", "Come back", "Instructions", "Company"];
    if status.has_details {
        let rest = more.iter().filter(|(name, value)| {
            !is_account(name) && !is_note(name) && !FIRST.contains(&&**name) && !value.is_empty()
        });
        return rest.flat_map(|(name, value)| rows_of(name, value)).collect();
    }
    let mut out: Vec<Line> = own
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .flat_map(|(name, value)| rows_of(name, value))
        .collect();
    let sign_in = more.iter().find(|(name, _)| is_account(name)).map_or("…", |(_, value)| value);
    let account = match (&status.workspace, sign_in.split_once(", ")) {
        (Some(workspace), Some((_, key))) => format!("{workspace}, {key}"),
        _ => sign_in.to_owned(),
    };
    out.extend(rows_of("Account", &account));
    let first = more.iter().filter(|(name, value)| FIRST.contains(&&**name) && !value.is_empty());
    out.extend(first.flat_map(|(name, value)| match &**name {
        // It can be a whole prompt, and its beginning says which one it is.
        "Session" => rows_of(name, &text::shorten(value, width.saturating_sub(page.names))),
        _ => rows_of(name, value),
    }));
    if !servers.is_empty() {
        out.extend(rows_of("MCP servers", servers));
    }
    if let count @ 1.. = more.iter().filter(|(name, _)| is_note(name)).count() {
        out.extend(rows_of("Setup", &notes_in_words(count)));
    }
    out.push(Line::default());
    out.extend(page.context());
    out
}

/// What of the lines from outside the screen is about something that doesn't work.
pub fn notes_among(more: Vec<(String, String)>) -> Vec<String> {
    more.into_iter().filter(|(name, _)| is_note(name)).map(|(_, note)| note).collect()
}

pub fn is_note(name: &str) -> bool {
    matches!(name, "Problem" | "Note")
}

/// `/doctor`: only what doesn't work, each once and with what to do. The servers stand there as they are now.
pub fn doctor(notes: Option<&[String]>, servers: &[String], width: usize) -> Vec<Line> {
    let Some(notes) = notes else { return vec![Line::new("…", SOFT)] };
    let mut out = Vec::new();
    for note in servers.iter().chain(notes) {
        let point = Line::new(&format!("{POINT} "), SOFT);
        wrap(&Line::with_code(&text::prose(note), TEXT), width, &point, &Line::new("  ", SOFT), &mut out);
    }
    if out.is_empty() {
        out.push(Line::new(NOTHING_WRONG, TEXT));
    }
    let more = Line::with_code(MORE_CHECKS, SOFT);
    out.push(Line::default());
    wrap(&more, width, &Line::default(), &Line::default(), &mut out);
    out
}

pub const NOTHING_WRONG: &str = "Everything in your setup works";
const MORE_CHECKS: &str = "`blinkcode doctor` in your shell also checks the network and your sign-in";

#[cfg(test)]
mod tests {
    use blinkcode_protocol::{Cost, PaidInCredits};

    use super::*;
    use crate::usage::{Allowance, News};

    fn meter(context: u64) -> Meter {
        let mut meter = Meter::new(None);
        (meter.context, meter.window, meter.prompts, meter.worked_ms) = (context, 200_000, 6, 185_000);
        let usage = blinkcode_protocol::Usage {
            input: 20_000,
            cache_read: 15_000,
            output: 900,
            ..Default::default()
        };
        let paid = Some(PaidInCredits { credits: 0.4, whole: true });
        meter.add(None, "a/one", usage, Some(Cost { paid, ..Cost::reported(0.1) }));
        meter.add(Some("reviewer"), "b/two", usage, Some(Cost { paid, ..Cost::reported(0.1) }));
        meter
    }

    fn account() -> Account {
        let allowance = Allowance { limit: 1_500.0, used: 570.0, new_on: Some("Jan 14".into()) };
        Account {
            plan: Some("Max".into()),
            allowance: Some(allowance),
            credits_left: Some(970.0),
            extra: Some(40.0),
            balance: Some(0.0),
            spent: Some([0.0; 3]),
            ..Account::default()
        }
    }

    fn usage(account: Option<Account>) -> Usage {
        let days = ["Fri", "Sat", "Sun", "Mon", "Tue", "Wed", "Thu"]
            .into_iter()
            .zip([1.0, 4.0, 0.0, 2.0, 8.0, 0.1, 3.0]);
        let spent = crate::format::Spent { usd: 4.6, credits: 18.1, ..Default::default() };
        let week = Week {
            days: days.map(|(day, value)| (day.to_owned(), value)).collect(),
            spent,
            models: vec![("Model One".into(), 0.71), ("Model Two".into(), 0.29)],
        };
        let mut usage = Usage::default();
        for news in [News::Payer(Payer::Blink), News::Account(account), News::Week(Some(week))] {
            usage.learn(news);
        }
        usage
    }

    fn text(usage: &Usage, meter: &Meter, width: usize) -> String {
        let rows = rows(usage, meter, width);
        assert!(rows.iter().all(|row| row.width() <= width), "{width}: {rows:?}");
        rows.iter().map(|row| row.text.trim_end().to_owned() + "\n").collect()
    }

    #[test]
    fn what_is_left_is_seen_at_one_glance() {
        insta::assert_snapshot!(text(&usage(Some(account())), &meter(19_000), 88));
        insta::assert_snapshot!("narrow", text(&usage(Some(account())), &meter(19_000), 50));
        let details = Usage { has_details: true, ..usage(Some(account())) };
        insta::assert_snapshot!("details", text(&details, &meter(19_000), 88));
    }

    /// 2N10: nobody asked the account, so it can't have been silent.
    #[test]
    fn without_a_network_the_account_is_not_blamed() {
        let mut usage = usage(None);
        assert!(text(&usage, &meter(0), 88).contains("Your account didn't answer"));
        usage.learn(News::Offline);
        let page = text(&usage, &meter(0), 88);
        assert!(page.contains("Offline") && !page.contains("didn't answer"), "{page}");
        usage.learn(News::Account(Some(account())));
        assert!(!text(&usage, &meter(0), 88).contains("Offline"));
    }

    /// Something is never cut in its middle, however narrow it gets.
    #[test]
    fn a_part_is_there_whole_or_not_at_all() {
        let usage = usage(Some(Account { balance: Some(12.5), ..account() }));
        for width in 20..110 {
            let text = text(&usage, &meter(150_000), width);
            for (part, whole) in [
                (", re", "resets Jan 14"),
                ("+", "+ 40 extra"),
                ("/c", "/compact makes room"),
                ("from", "from your plan"),
                ("pays", "pays next while it lasts"),
                (", then", ", then your plan credits"),
            ] {
                assert!(!text.contains(part) || text.contains(whole), "{width}: {text}");
            }
        }
    }

    /// Who paid for the session and who pays next is only a question where there are two.
    #[test]
    fn only_what_can_pay_is_named() {
        let with = |account: Account| {
            let usage = usage(Some(account));
            (text(&usage, &meter(19_000), 88), read_out(&usage, &meter(19_000)).join("\n"))
        };
        let (shown, heard) = with(Account { balance: Some(12.5), ..account() });
        for text in [&shown, &heard] {
            assert!(text.contains("0.8 credits from your plan"), "{text}");
            assert!(text.contains("pays next while it lasts, then your plan credits"), "{text}");
        }
        let (shown, heard) = with(account());
        assert!(![shown, heard].iter().any(|text| text.contains("from your plan") || text.contains("next")));
        // Of less than one credit no call starts.
        let used_up = Allowance { limit: 100.0, used: 100.0, new_on: None };
        let used_up = Account {
            allowance: Some(used_up),
            credits_left: Some(0.4),
            extra: None,
            balance: Some(3.0),
            ..account()
        };
        let (shown, heard) = with(used_up);
        for text in [&shown, &heard] {
            assert!(text.contains("pays next while it lasts") && !text.contains("then your"), "{text}");
        }
    }

    /// The account counts in dollars, also what credits paid for. Whoever has some hears that.
    #[test]
    fn dollars_of_somebody_with_credits_are_explained() {
        let details = |account: Account| {
            let account = Account { spent: Some([0.12, 0.7, 1.84]), ..account };
            text(&Usage { has_details: true, ..usage(Some(account)) }, &meter(19_000), 88)
        };
        let note = "Credits count at their worth in dollars";
        assert!(details(account()).contains(&format!("$1.84 this month\n{note}\n")));
        let dollars = Account { allowance: None, credits_left: Some(0.0), ..account() };
        assert!(details(dollars.clone()).contains("$1.84 this month") && !details(dollars).contains(note));
    }

    /// What comes from the network fills its place in.
    #[test]
    fn nothing_moves_when_the_account_answers() {
        let mut asked = usage(None);
        asked.account = None;
        let before = text(&asked, &meter(19_000), 88);
        let place = |text: &str, name: &str| text.lines().position(|row| row.starts_with(name));
        let mut few = account();
        (few.allowance, few.balance) = (None, Some(3.0));
        few.key = Some(KeyLimit { limit: 5.0, left: 1.0, new_on: None });
        for answer in [None, Some(account()), Some(few)] {
            let after = text(&usage(answer), &meter(19_000), 88);
            for name in ["Plan credits", "Context", "This session", "Last 7 days"] {
                assert_eq!(place(&before, name), place(&after, name), "{name}\n{after}");
            }
        }
    }

    /// Only what somebody has said stands there.
    #[test]
    fn nothing_is_made_up() {
        let old = Account { allowance: None, extra: None, ..account() };
        let shown = text(&usage(Some(old)), &meter(19_000), 88);
        assert!(
            shown.contains("970 left") && !shown.contains("used") && !shown.contains("AI balance"),
            "{shown}"
        );
        let dollars = Account { allowance: None, credits_left: Some(0.0), balance: Some(20.0), ..account() };
        let shown = text(&usage(Some(dollars)), &meter(19_000), 88);
        assert!(shown.starts_with("AI balance      $20.00\n") && !shown.contains("credits left"), "{shown}");
        assert_eq!(shown.matches("AI balance").count(), 1, "{shown}");
        let own = Usage { payer: Some(Payer::Other("anthropic, ANTHROPIC_API_KEY".into())), ..usage(None) };
        let shown = text(&own, &meter(19_000), 88);
        assert!(!shown.contains("Plan credits") && shown.contains("Context"), "{shown}");
        assert_eq!(payer(&own), "anthropic, ANTHROPIC_API_KEY");
        let mut late = account();
        late.allowance = Some(Allowance { limit: 100.0, used: 130.0, new_on: None });
        let shown = text(&usage(Some(late)), &meter(19_000), 88);
        assert!(
            shown.contains("100% used") && shown.contains("0 of 100 left") && !shown.contains("resets"),
            "{shown}"
        );
    }

    #[test]
    fn whoever_hears_it_gets_the_same() {
        insta::assert_snapshot!(read_out(&usage(Some(account())), &meter(19_000)).join("\n"));
    }
}
