//! How much is left, how full the conversation is, and what it cost: bars first, numbers below them.

use super::{
    bar::{bar, in_words, percent, percents},
    signs::{GAP, POINT},
    start::things,
};
use crate::{
    format::{self, CREDIT_USD, Receivers, Spent, credits, dollars, in_credits},
    meter::Meter,
    style::{ACCENT, FAINT, SOFT, Style, TEXT},
    text::{self, Line, wrap},
    usage::{Account, Allowance, KeyLimit, Payer, Period, Status, Usage, Week},
};

/// The column that says what a row is about, with the space after it.
const NAMES: usize = 16;
const NARROW_NAMES: usize = 14;
/// The same on the page of what is used, where `This month's credits` is one.
const LONG_NAMES: usize = 22;
/// So many models of the week have their name on the page.
const MOST_MODELS: usize = 2;
const OWN_PRICE: &str = "pays the provider's own price";
const STEPS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

/// All rows of the page below its title.
pub fn rows(usage: &Usage, meter: &Meter, now: u64, width: usize) -> Vec<Line> {
    let page = Page { usage, meter, now, width, names: if width < 60 { NARROW_NAMES } else { LONG_NAMES } };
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
    now: u64,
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

    /// What the credits are for, with the time they have to last when that is known.
    fn name_of_plan(&self) -> &'static str {
        let allowance = self.usage.known_account().and_then(|account| account.allowance.as_ref());
        name_of(allowance, self.names < NAMES)
    }

    /// Two rows, and one more for extra credits that have no room beside the others.
    fn plan(&self) -> Vec<Line> {
        let name = self.name_of_plan();
        let asks = || vec![self.bar(name, 0.0, ""), self.below("Asking your account", SOFT)];
        let Some(account) = &self.usage.account else { return asks() };
        let Some(Account { allowance, credits_left, extra, is_whole, .. }) = account else {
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
            if credits_left.is_none() && !is_whole {
                return asks();
            }
            let left = credits_left.map(|left| format!("{} left", credits(left)));
            return vec![self.row(name, &left.unwrap_or_else(|| "none".to_owned()), TEXT), Line::default()];
        };
        let left = (allowance.limit - allowance.used).max(0.0);
        let left = format!("{} of {} left", credits(left), credits(allowance.limit));
        let day = allowance.new_on.as_ref().map(|day| format!(", resets {day}")).unwrap_or_default();
        let extra = extra_words(*extra).unwrap_or_default();
        let and_extra = if extra.is_empty() { String::new() } else { format!(", and {extra}") };
        // Old numbers say so in every window. Why there are no newer ones goes first, and then the day.
        let [why, age] = self.how_old();
        let alone = age.replacen(", ", GAP, 1);
        let all = [
            (&*day, &*and_extra, why.clone() + &age),
            (&*day, &*and_extra, alone.clone()),
            (&*day, "", why + &age),
            (&*day, "", alone.clone()),
            ("", "", alone),
        ];
        let room = self.width.saturating_sub(self.names + text::width(&left));
        let width = |parts: &(&str, &str, String)| {
            text::width(parts.0) + text::width(parts.1) + text::width(&parts.2)
        };
        // Where not even the age has room there, it stands in the row below.
        let (fits, below) = match all.iter().find(|parts| width(parts) <= room) {
            Some(parts) => (parts, ""),
            None => (&(&*day, "", String::new()), &*all[4].2),
        };
        let (day, beside, old) = fits;
        let words =
            [(left, TEXT), ((*day).to_owned(), SOFT), ((*beside).to_owned(), TEXT), (old.clone(), SOFT)];
        let mut out =
            vec![self.bar(name, allowance.used / allowance.limit, "used"), self.fitting("", &words)];
        // Who has used up the week lives on these, so they are never left out.
        let extra =
            if beside.is_empty() && !extra.is_empty() { format!("and {extra}") } else { String::new() };
        if !(extra.is_empty() && below.is_empty()) {
            let below = if extra.is_empty() { below.trim_start() } else { below };
            out.push(self.fitting("", &[(extra, TEXT), (below.to_owned(), SOFT)]));
        }
        out
    }

    /// Why nothing newer is there, and `as of 5 min ago`. Both are empty for new numbers.
    fn how_old(&self) -> [String; 2] {
        let Some(age) = self.usage.age(self.now) else { return Default::default() };
        let why = match (self.usage.has_failed, self.usage.is_offline) {
            (true, true) => "   offline",
            (true, false) => "   no answer now",
            _ => "",
        };
        let gap = if why.is_empty() { GAP } else { ", " };
        [why.to_owned(), format!("{gap}as of {} ago", format::ago(age))]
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
            (who_paid(self.usage, &self.meter.receivers).to_owned(), SOFT),
            (format!("{GAP}{}", format::plural(prompts, "prompt", "prompts")), SOFT),
            (format!(", {}", format::elapsed(worked_ms)), SOFT),
            (format!(", {tokens} tokens"), SOFT),
        ];
        self.fitting("This session", &words)
    }

    /// Without any price the tokens say more than "no price".
    fn spent(&self) -> String {
        let mark = if self.meter.reported || self.meter.spent.usd == 0.0 { "" } else { "about " };
        received(self.usage, &self.meter.receivers, mark)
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
        let total = received(self.usage, spent, "");
        // The days move together before the amount leaves their row.
        let is_wide = self.names + days.len() * 5 + 1 + text::width(&total) <= self.width;
        let gap = if is_wide { "  " } else { " " };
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
            bars.push(gap, TEXT);
            labels.push(gap, TEXT);
        }
        // An amount is never cut. Where there is no place for it beside the bars it stands before the models.
        let is_beside = self.names + bars.width() + 1 + text::width(&total) <= self.width;
        if is_beside {
            bars.push(&format!(" {total}"), TEXT.bold());
        }
        let before = if is_beside { String::new() } else { format!("{total}{GAP}") };
        // As many of them as fit together with what is left for the others, so that it is always the whole.
        let room = self.width.saturating_sub(self.names + text::width(&before));
        let wide = (1..=MOST_MODELS).rev().map(|count| most_used(models, count).join(GAP));
        // In a narrow window one of them alone still says more than nothing.
        let mut all = wide.chain(most_used(models, 1).into_iter().next());
        let named = all.find(|words| text::width(words) <= room).unwrap_or_default();
        let used = self.fitting("", &[(before, TEXT.bold()), (named, SOFT)]);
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
            let names =
                parts.iter().map(|(agent, ..)| text::exact(agent.unwrap_or("You and the main agent")));
            let names: Vec<_> = names.collect();
            let numbers: Vec<_> = parts
                .iter()
                .map(|(.., usage, spent)| {
                    let (read, written) = (format::count(usage.input), format::count(usage.output));
                    [format!("{read} in"), format!("{written} out"), in_short(self.usage, *spent, "")]
                })
                .collect();
            let widest = |words: &mut dyn Iterator<Item = &str>| words.map(text::width).max().unwrap_or(0);
            let of_names = widest(&mut names.iter().map(|name| &**name));
            let of = [0, 1, 2].map(|at| widest(&mut numbers.iter().map(|all| &*all[at])));
            for ((name, (_, model, ..)), numbers) in names.iter().zip(&parts).zip(&numbers) {
                let model = text::exact(model.rsplit('/').next().unwrap_or(model));
                let after = " ".repeat(of_names - text::width(name));
                let [read, written, spent] =
                    [0, 1, 2].map(|at| " ".repeat(of[at] - text::width(&numbers[at])) + &numbers[at]);
                who.push(columns(
                    &[(name, TEXT), (&after, TEXT), (GAP, TEXT), (&model, SOFT)],
                    &[(&read, SOFT), (GAP, TEXT), (&written, SOFT), (GAP, TEXT), (&spent, TEXT)],
                    self.width,
                ));
            }
            out.push(who);
        }
        if let Some(Some(week)) = &self.usage.week
            && let parts = in_parts(&week.spent)
            && parts.len() > 1
        {
            let row = |(name, amount): &(String, String)| {
                columns(&[(name, SOFT)], &[(amount, TEXT)], self.width.min(48))
            };
            let mut cost = vec![Line::new("What the last 7 days cost", TEXT.bold())];
            cost.extend(parts.iter().map(row));
            out.push(cost);
        }
        let account = self.usage.known_account();
        let has_credits = account.is_some() && may_pay_in_credits(self.usage);
        if let Some(extra) = account.and_then(|account| extra_words(account.extra)) {
            let words = format!("{extra}, which stay when the others are new");
            out.push(vec![Line::new("Beside your plan", TEXT.bold()), Line::new(&words, SOFT)]);
        }
        // Three times nothing says nothing.
        if let Some([today, week, month]) =
            account.and_then(|account| account.spent).filter(|spent| spent.iter().any(|usd| *usd > 0.0))
        {
            // The account counts everything in dollars, also what credits paid for.
            let has_only_credits = has_credits && account.and_then(next_payer).is_none();
            let amount = |usd: f64| if has_only_credits { credits(usd / CREDIT_USD) } else { dollars(usd) };
            let [today, week, month] = [today, week, month].map(amount);
            let unit = if has_only_credits { " credits" } else { "" };
            let words = format!("{today}{unit} today, {week} this week, {month} this month");
            out.push(vec![
                Line::new("Spent with this key, on any computer", TEXT.bold()),
                Line::new(&words, SOFT),
            ]);
        }
        if has_credits {
            let worth = Line::new(&format!("1 credit is ${CREDIT_USD:.2}"), SOFT);
            out.push(vec![worth]);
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
fn who_paid(usage: &Usage, receivers: &Receivers) -> &'static str {
    let Receivers { blink: spent, others } = receivers;
    if !others.is_empty() {
        return "";
    }
    let has_both = usage.known_account().and_then(next_payer).is_some();
    let is_all = spent.credits > 0.0 && spent.in_dollars + spent.unrecorded == 0.0 && !spent.has_unknown;
    if has_both && is_all { " from your plan" } else { "" }
}

/// `This week's credits`, or only that they are those of the plan.
fn name_of(allowance: Option<&Allowance>, is_short: bool) -> &'static str {
    match (allowance.and_then(|allowance| allowance.period), is_short) {
        (Some(Period::Day), false) => "Today's credits",
        (Some(Period::Week), false) => "This week's credits",
        (Some(Period::Month), false) => "This month's credits",
        (Some(Period::Day), true) => "Today",
        (Some(Period::Week), true) => "This week",
        (Some(Period::Month), true) => "This month",
        (None, _) => "Plan credits",
    }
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

/// One number for what all of it cost: credits where a plan pays, and dollars for a provider of one's own, with its name.
/// Where both were paid it is the sum in dollars. What nobody knows or wrote down is in the details.
fn received(usage: &Usage, receivers: &Receivers, mark: &str) -> String {
    let Receivers { blink, others } = receivers;
    let (name, spent) = match &others[..] {
        [] => return in_short(usage, *blink, mark),
        [(name, spent)] => (text::exact(name).into_owned(), *spent),
        several => {
            let mut sum = Spent::default();
            several.iter().for_each(|(_, spent)| sum.add_all(*spent));
            (format!("{} other providers", several.len()), sum)
        }
    };
    if *blink == Spent::default() {
        let amount = in_short(usage, spent, mark);
        return if spent.usd == 0.0 && spent.has_unknown { amount } else { format!("{amount} at {name}") };
    }
    let mark = if blink.has_unknown || spent.has_unknown { "over " } else { mark };
    format!("{mark}{} in all", dollars(blink.usd + spent.usd))
}

/// The same for one receiver. Of a fraction of a cent "$0.00" would say that it was free.
fn in_short(usage: &Usage, spent: Spent, mark: &str) -> String {
    let in_dollars = spent.in_dollars + spent.unrecorded;
    let is_of_plan = (spent.credits > 0.0 || spent.unrecorded > 0.0)
        && may_pay_in_credits(usage)
        && spent.credits * CREDIT_USD >= spent.in_dollars;
    // A price that nobody knows makes it more, and what nobody wrote down is worked out from what it was worth.
    let mark = match spent {
        Spent { has_unknown: true, .. } => "over ",
        _ if is_of_plan && spent.unrecorded > 0.0 => "about ",
        _ => mark,
    };
    if is_of_plan {
        // Of so little it doesn't matter how much it is, and the unit stays the same.
        return match spent.credits + in_dollars / CREDIT_USD {
            little if little < 0.1 - 1e-9 => "under 0.1 credits".to_owned(),
            all => format!("{mark}{}", in_credits(all)),
        };
    }
    match spent.usd {
        0.0 if spent.has_unknown => "no price".to_owned(),
        usd if usd > 0.0 && usd < 0.01 => "less than a cent".to_owned(),
        usd => format!("{mark}{}", dollars(usd)),
    }
}

/// What one number is made of, when it is more than one thing.
fn in_parts(receivers: &Receivers) -> Vec<(String, String)> {
    let Receivers { blink, others } = receivers;
    let mut out = Vec::new();
    let mut add =
        |is_any: bool, name: &str, amount: String| out.extend(is_any.then(|| (name.to_owned(), amount)));
    add(blink.credits > 0.0, "From your plan", in_credits(blink.credits));
    add(blink.in_dollars > 0.0, "From your balance", dollars(blink.in_dollars));
    add(blink.unrecorded > 0.0, "Paid, not written down how", dollars(blink.unrecorded));
    for (name, spent) in others {
        add(spent.usd > 0.0, &format!("At {}", text::exact(name)), dollars(spent.usd));
    }
    let has_unknown = blink.has_unknown || others.iter().any(|(_, spent)| spent.has_unknown);
    add(has_unknown, "Calls without a known price", "not counted".to_owned());
    out
}

/// A balance to the cent. An amount above nothing is never shown as nothing.
fn money(balance: f64) -> String {
    if balance > 0.0 && balance < 0.01 { "less than $0.01".to_owned() } else { format!("${balance:.2}") }
}

fn cut(line: Line, width: usize) -> Line {
    if line.width() > width { line.slice(0, text::byte_at(&line.text, width)) } else { line }
}

/// `Model One 71%`, `Model Two 20%`, `others 9%`: so many by name, and together always the whole.
fn most_used(models: &[(String, f64)], count: usize) -> Vec<String> {
    let (named, others) = models.split_at(count.min(models.len()));
    let mut shares: Vec<f64> = named.iter().map(|(_, share)| *share).collect();
    shares.extend((!others.is_empty()).then(|| others.iter().map(|(_, share)| share).sum::<f64>()));
    let names = named.iter().map(|(model, _)| text::exact(model).into_owned());
    let names = names.chain(["others".to_owned()]);
    names.zip(percents(&shares)).map(|(name, share)| format!("{name} {share}")).collect()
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
                    "{}: {} used, {} of {} left{}",
                    name_of(Some(allowance), false),
                    in_words(allowance.used / allowance.limit),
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
        received(usage, &meter.receivers, ""),
        who_paid(usage, &meter.receivers),
        format::elapsed(meter.worked_ms)
    ));
    if let Some(Some(week)) = &usage.week {
        out.push(format!(
            "Last 7 days: {}, {}",
            received(usage, &week.spent, ""),
            most_used(&week.models, MOST_MODELS).join(", ")
        ));
    }
    out
}

/// `/status`: what the screen knows itself, the account, what the settings say, and how full the conversation is.
pub fn status(
    status: &Status,
    own: &[(&str, &str)],
    servers: &str,
    meter: &Meter,
    width: usize,
) -> Vec<Line> {
    let usage = Usage::default();
    let names = if width < 60 { NARROW_NAMES } else { NAMES };
    let page = Page { usage: &usage, meter, now: 0, width, names };
    let more = status.more.as_deref().unwrap_or_default();
    let rows_of = |name: &str, value: &str| {
        let mut out = Vec::new();
        let first = Line::new(&format!("{name:<0$}", page.names), SOFT);
        let next = Line::new(&" ".repeat(page.names), SOFT);
        wrap(&Line::new(&text::exact(value).replace('\n', " "), TEXT), width, &first, &next, &mut out);
        out
    };
    const BLINK: &str = "Blink";
    let is_account = |name: &str| name == "Sign-in";
    let mut out: Vec<Line> = own
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .flat_map(|(name, value)| rows_of(name, value))
        .collect();
    let sign_in = more.iter().find(|(name, _)| is_account(name)).map_or("…", |(_, value)| value);
    let account = match (&status.workspace, sign_in.split_once(", ")) {
        // Of another provider it is no business which workspace of Blink one is signed in to.
        (Some(workspace), Some((BLINK, key))) => format!("{workspace}, {key}"),
        _ => sign_in.to_owned(),
    };
    out.extend(rows_of("Account", &account));
    let rest = more.iter().filter(|(name, value)| !is_account(name) && !is_note(name) && !value.is_empty());
    out.extend(rest.flat_map(|(name, value)| match &**name {
        // It can be a whole prompt, and its beginning says which one it is.
        "Session" => rows_of(name, &text::shorten(value, width.saturating_sub(page.names))),
        _ => rows_of(name, value),
    }));
    if !servers.is_empty() {
        out.extend(rows_of("MCP servers", servers));
    }
    if let count @ 1.. = more.iter().filter(|(name, _)| is_note(name)).count() {
        out.extend(rows_of("Setup", &format!("{} to check · /doctor", things(count))));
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
    use crate::usage::News;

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
        meter.add(None, None, "a/one", usage, Some(Cost { paid, ..Cost::reported(0.1) }));
        meter.add(Some("reviewer"), None, "b/two", usage, Some(Cost { paid, ..Cost::reported(0.1) }));
        meter
    }

    fn account() -> Account {
        let allowance =
            Allowance { limit: 1_500.0, used: 570.0, period: None, new_on: Some("Jan 14".into()) };
        Account {
            is_whole: true,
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
        let blink = Spent { usd: 4.6, credits: 18.1, ..Default::default() };
        let spent = Receivers { blink, ..Default::default() };
        let week = Week {
            days: days.map(|(day, value)| (day.to_owned(), value)).collect(),
            spent,
            models: vec![("Model One".into(), 0.71), ("Model Two".into(), 0.29)],
        };
        let mut usage = Usage::default();
        for news in [News::Payer(Payer::Blink), News::Account(account), News::Week(Some(week))] {
            usage.learn(news, 0);
        }
        usage
    }

    fn text(usage: &Usage, meter: &Meter, width: usize) -> String {
        let rows = rows(usage, meter, 0, width);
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
        usage.learn(News::Offline, 0);
        let page = text(&usage, &meter(0), 88);
        assert!(page.contains("Offline") && !page.contains("didn't answer"), "{page}");
        usage.learn(News::Account(Some(account())), 0);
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
                ("extra", "and 40 extra"),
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
        let used_up = Allowance { limit: 100.0, used: 100.0, period: None, new_on: None };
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

    /// 4P37: what is shown is always the whole, and a name never stands there alone.
    #[test]
    fn the_models_of_a_week_are_all_of_it() {
        let week = |models: &[(&str, f64)], width| {
            let mut usage = usage(Some(account()));
            let models = models.iter().map(|(name, share)| ((*name).to_owned(), *share)).collect();
            let Some(Some(week)) = usage.week.take() else { panic!("there is one") };
            usage.week = Some(Some(Week { models, ..week }));
            (text(&usage, &meter(19_000), width), read_out(&usage, &meter(19_000)).join("\n"))
        };
        let three =
            [("Kimi K3.2 Flash", 0.73), ("DeepSeek V4.1 Flash", 0.20), ("Third", 0.04), ("Last", 0.03)];
        let (shown, heard) = week(&three, 88);
        assert!(shown.contains("Kimi K3.2 Flash 73%   DeepSeek V4.1 Flash 20%   others 7%\n"), "{shown}");
        assert!(heard.contains("Kimi K3.2 Flash 73%, DeepSeek V4.1 Flash 20%, others 7%"), "{heard}");
        let (shown, _) = week(&three, 68);
        assert!(shown.contains("Kimi K3.2 Flash 73%   others 27%\n"), "{shown}");
        assert!(week(&three[..1], 88).0.contains("Kimi K3.2 Flash 73%"));
        assert!(week(&[("Only One", 1.0)], 88).0.contains("Only One 100%\n"));
    }

    /// 4P37: numbers of one kind stand one below the other.
    #[test]
    fn the_columns_of_the_details_are_columns() {
        let mut meter = meter(19_000);
        let little = blinkcode_protocol::Usage { input: 8_100, output: 64, ..Default::default() };
        let paid = Some(PaidInCredits { credits: 0.004, whole: true });
        meter.add(None, None, "c/three", little, Some(Cost { paid, ..Cost::reported(0.001) }));
        let details = Usage { has_details: true, ..usage(Some(account())) };
        let text = text(&details, &meter, 88);
        let rows: Vec<&str> =
            text.lines().skip_while(|row| *row != "Who used them").skip(1).take(3).collect();
        for word in [" in ", " out ", " credits"] {
            let at: Vec<_> = rows.iter().map(|row| row.find(word)).collect();
            assert!(at[0].is_some() && at.iter().all(|one| *one == at[0]), "{word}: {text}");
        }
        let models: Vec<_> =
            ["one", "two", "three"].iter().map(|name| rows.iter().find_map(|row| row.find(name))).collect();
        assert!(models[0].is_some() && models.iter().all(|at| *at == models[0]), "{text}");
    }

    /// 4P14: credits are Blink's. What a provider of one's own got is dollars with its name, whatever it answers.
    #[test]
    fn another_provider_gets_dollars_under_its_name() {
        let mut meter = meter(19_000);
        let used = blinkcode_protocol::Usage { input: 1_000, output: 10, ..Default::default() };
        let paid = Some(PaidInCredits { credits: 0.2, whole: true });
        meter.add(None, Some("work"), "work:quick", used, Some(Cost { paid, ..Cost::reported(0.05) }));
        let mut usage = usage(Some(account()));
        let shown = text(&usage, &meter, 88);
        assert!(shown.contains("$0.25 in all   6 prompts"), "{shown}");
        usage.has_details = true;
        let shown = text(&usage, &meter, 88);
        assert!(shown.lines().any(|row| row.contains("work:quick") && row.ends_with("$0.050")), "{shown}");
        // Alone.
        let mut alone = Receivers::default();
        alone.add(Some("work"), Spent { usd: 0.05, in_dollars: 0.05, ..Spent::default() });
        assert_eq!(received(&usage, &alone, ""), "$0.050 at work");
        alone.add(Some("local"), Spent { has_unknown: true, ..Spent::default() });
        assert_eq!(received(&usage, &alone, ""), "over $0.050 at 2 other providers");
    }

    /// 4P14: the account counts in dollars, also what credits paid for. Whoever pays in credits reads credits, and
    /// once what one is worth.
    #[test]
    fn the_details_speak_in_what_pays() {
        let details = |account: Account| {
            let account = Account { spent: Some([0.12, 0.7, 1.84]), ..account };
            text(&Usage { has_details: true, ..usage(Some(account)) }, &meter(19_000), 88)
        };
        let note = "1 credit is $0.25";
        let text = details(account());
        assert!(text.contains("0.48 credits today, 2.8 this week, 7.36 this month\n"), "{text}");
        assert!(text.matches('$').count() == 1 && text.contains(note), "{text}");
        // Both have paid, and nobody knows which part.
        let both = details(Account { balance: Some(12.5), ..account() });
        assert!(both.contains("$1.84 this month") && both.contains(note), "{both}");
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
        assert!(
            shown.starts_with("AI balance            $20.00\n") && !shown.contains("credits left"),
            "{shown}"
        );
        assert_eq!(shown.matches("AI balance").count(), 1, "{shown}");
        let own = Usage { payer: Some(Payer::Other("anthropic, ANTHROPIC_API_KEY".into())), ..usage(None) };
        let shown = text(&own, &meter(19_000), 88);
        assert!(!shown.contains("Plan credits") && shown.contains("Context"), "{shown}");
        assert_eq!(payer(&own), "anthropic, ANTHROPIC_API_KEY");
        let mut late = account();
        late.allowance = Some(Allowance { limit: 100.0, used: 130.0, period: None, new_on: None });
        let shown = text(&usage(Some(late)), &meter(19_000), 88);
        assert!(
            shown.contains("100% used") && shown.contains("0 of 100 left") && !shown.contains("resets"),
            "{shown}"
        );
    }

    /// What was known stays until the account has said more, with its age, and nothing moves.
    #[test]
    fn known_numbers_stand_there_at_once() {
        use crate::usage::Known;
        const MINUTE: u64 = 60_000;
        let page = |usage: &Usage, now: u64| {
            rows(usage, &meter(19_000), now, 88).iter().map(|row| row.text.clone() + "\n").collect::<String>()
        };
        let allowance = |period| Allowance {
            limit: 214_494.0,
            used: 91.0,
            period: Some(period),
            new_on: Some("Jan 4".into()),
        };
        let known = Account { allowance: Some(allowance(Period::Week)), extra: None, ..account() };
        let mut usage = Usage { is_asking: true, ..Usage::default() };
        usage.knew(Known { payer: Payer::Blink, account: Some(known.clone()), week: None, at: 0 });
        let first = page(&usage, 5 * MINUTE);
        assert!(first.contains("This week's credits   ▏") && first.contains("under 1% used"), "{first}");
        assert!(first.contains("214,403 of 214,494 left, resets Jan 4   as of 5 min ago"), "{first}");
        assert!(!usage.may_ask_again(5 * MINUTE), "it is asked already");
        // The first answer has only the plan.
        let part = Account { is_whole: false, ..known.clone() };
        usage.learn(News::Account(Some(part)), 5 * MINUTE);
        assert!(page(&usage, 5 * MINUTE).contains("as of 5 min ago"));
        usage.learn(News::Account(Some(known.clone())), 5 * MINUTE);
        let fresh = page(&usage, 5 * MINUTE);
        assert!(!fresh.contains("ago") && fresh.lines().count() == first.lines().count(), "{fresh}");
        assert!(!usage.may_ask_again(5 * MINUTE) && usage.may_ask_again(7 * MINUTE));
        // Everything else has an answer, and the plan has not.
        let kept = Account { plan_at: Some(0), ..known.clone() };
        usage.learn(News::Account(Some(kept)), 5 * MINUTE);
        assert!(page(&usage, 5 * MINUTE).contains("as of 5 min ago") && usage.may_ask_again(5 * MINUTE));
        usage.learn(News::Account(Some(known.clone())), 5 * MINUTE);
        // It is asked again and says nothing.
        for (news, words) in
            [(News::Account(None), "   as of 3 hours ago"), (News::Offline, "   offline, as of 3 hours ago")]
        {
            usage.learn(news, 190 * MINUTE);
            let late = page(&usage, 190 * MINUTE);
            assert!(late.contains(words) && late.contains("214,403 of 214,494 left"), "{late}");
            assert!(usage.may_ask_again(190 * MINUTE));
        }
        let month = Account { allowance: Some(allowance(Period::Month)), ..known };
        let text = |width| rows(&self::usage(Some(month.clone())), &meter(0), 0, width)[0].text.clone();
        assert!(text(88).starts_with("This month's credits  ") && text(50).starts_with("This month  "));
    }

    /// Extra credits are seen without a key in every window, and with old numbers too: when the week is used up, they are
    /// what counts.
    #[test]
    fn extra_credits_are_always_in_sight() {
        let allowance = Allowance {
            limit: 214_494.0,
            used: 91.0,
            period: Some(Period::Week),
            new_on: Some("Jan 4".into()),
        };
        let account = Account { allowance: Some(allowance), extra: Some(841_731.0), ..account() };
        let usage = usage(Some(account));
        assert!(
            text(&usage, &meter(19_000), 88)
                .contains("214,403 of 214,494 left, resets Jan 4, and 841,731 extra\n")
        );
        for (width, now) in [(66, 0), (50, 0), (36, 0), (88, 300_000), (66, 300_000), (50, 300_000)] {
            let page = rows(&usage, &meter(19_000), now, width);
            let page: String = page.iter().map(|row| row.text.clone() + "\n").collect();
            assert!(page.contains("and 841,731 extra"), "{width}: {page}");
            assert!(now == 0 || page.contains("as of 5 min ago"), "{width}: {page}");
        }
    }

    /// Where the plan pays, every amount on the page is in credits, however small and whoever worked it out.
    #[test]
    fn the_page_has_one_unit() {
        let little = Spent { usd: 0.0001, credits: 0.0004, ..Spent::default() };
        let worked_out = Spent { usd: 0.0013, unrecorded: 0.0013, ..Spent::default() };
        let of = |account: Account, spent: Spent| {
            received(&usage(Some(account)), &Receivers { blink: spent, others: Vec::new() }, "")
        };
        for spent in [little, worked_out] {
            assert_eq!(of(account(), spent), "under 0.1 credits");
        }
        // The balance has paid, or more of it than the plan did.
        let balance = Account { balance: Some(12.5), ..account() };
        let paid = Spent { usd: 0.0013, in_dollars: 0.0013, ..Spent::default() };
        assert_eq!(of(balance.clone(), paid), "less than a cent");
        let both = Spent { usd: 3.0, credits: 4.0, in_dollars: 2.0, ..Spent::default() };
        assert_eq!(of(balance.clone(), both), "$3.00");
        assert_eq!(of(balance, Spent { usd: 3.0, credits: 8.0, in_dollars: 1.0, ..both }), "12 credits");
    }

    /// An account that has only said a part is still asked for the rest, and nothing is said to be missing.
    #[test]
    fn a_part_that_is_missing_is_not_none() {
        let part = Account { is_whole: false, plan: Some("Max".into()), ..Account::default() };
        let text = text(&usage(Some(part)), &meter(19_000), 88);
        assert!(text.contains("Asking your account") && !text.contains("none"), "{text}");
    }

    /// One number for the week, and what it is made of for who wants to know.
    #[test]
    fn a_week_costs_one_number() {
        let with = |blink: Spent, others: Vec<(String, Spent)>| {
            let mut usage = usage(Some(account()));
            if let Some(Some(week)) = &mut usage.week {
                week.spent = Receivers { blink, others };
            }
            let shown = text(&usage, &meter(19_000), 88);
            usage.has_details = true;
            (shown, text(&usage, &meter(19_000), 88))
        };
        let blink =
            Spent { usd: 0.643, credits: 2.52, in_dollars: 0.003, unrecorded: 0.01, has_unknown: true };
        let (shown, details) = with(blink, Vec::new());
        let row = shown.lines().find(|row| row.contains("Last 7 days")).unwrap_or_default();
        assert!(row.trim_end().ends_with("2.57 credits") && !shown.contains("recorded"), "{shown}");
        for part in [
            "From your plan",
            "From your balance",
            "Paid, not written down how",
            "Calls without a known price",
        ] {
            assert!(details.contains(part), "{part}: {details}");
        }
        let own = Spent { usd: 0.05, in_dollars: 0.05, ..Spent::default() };
        let (shown, details) =
            with(Spent { usd: 0.63, credits: 2.52, ..Spent::default() }, vec![("work".into(), own)]);
        assert!(shown.contains("$0.68 in all") && details.contains("At work"), "{shown}{details}");
    }

    #[test]
    fn whoever_hears_it_gets_the_same() {
        insta::assert_snapshot!(read_out(&usage(Some(account())), &meter(19_000)).join("\n"));
    }
}
