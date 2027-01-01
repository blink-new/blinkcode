//! The page to choose a model on: a line to look for one, a short list, and below it what the marked one is
//! and what the change costs.

use blinkcode_protocol::Effort;

use super::{
    foot::effort_name,
    frame::{self, Place, choose, put_row},
    signs::{self, GAP},
};
use crate::{
    app::OWN_LEVEL,
    areas::{Area, Hit},
    choices,
    commands::Model,
    format,
    screen::Screen,
    style::{ACCENT, Paper, SOFT, Style, TEXT, WARN},
    text::{self, Line},
};

pub struct Row<'a> {
    /// What is typed for it. It may be a short name.
    pub value: &'a str,
    pub model: Option<&'a Model>,
    pub is_in_use: bool,
}

pub struct Page<'a> {
    pub rows: Vec<Row<'a>>,
    pub selected: usize,
    pub filter: &'a str,
    /// In `filter`, in bytes.
    pub cursor: usize,
    /// How many are there only for those who type.
    pub hidden: usize,
    /// In the conversation. Another model has to read them all.
    pub tokens: u64,
    /// The level of the marked one. `None` leaves it to the model.
    pub effort: Option<Effort>,
    /// It can be left to the model.
    pub has_own_level: bool,
    pub more_come: bool,
    /// How many credits a dollar of a price takes, when credits pay for the models of Blink.
    pub pays_in: Option<f64>,
}

/// With so many rows there is air between the parts, and a word over each part of the list.
const HIGH: usize = 24;
/// With fewer the list stands over the prompt, as others do.
pub const LEAST: usize = 16;
/// With so many columns the window has one in the table.
const WIDE: usize = 90;
/// With fewer the name is all there is room for beside the price.
const NARROW: usize = 56;

/// Where a column ends, counted from the right edge, or begins, counted from the left.
struct Columns {
    good_for: Option<usize>,
    window: Option<usize>,
    prices: [usize; 2],
}

/// What stands in a row of the list.
enum Shown<'a> {
    Head(&'a str),
    Model(usize),
    Blank,
}

/// What a million tokens cost, read and written, in what pays for them.
struct Cost {
    each: [f64; 2],
    sign: &'static str,
}

fn is_own(row: &Row<'_>) -> bool {
    row.model.is_some_and(|model| model.is_own)
}

/// What stands over the part of the list this one is in.
fn head_of<'a>(row: &Row<'a>) -> &'a str {
    match row.model {
        Some(model) if model.is_own => &model.provider,
        Some(model) if row.is_in_use || model.is_known => "Used lately",
        None if row.is_in_use => "Used lately",
        Some(model) if model.good_for.is_empty() => "Others",
        _ => "Recommended",
    }
}

impl Page<'_> {
    /// Gives the place of the cursor.
    pub fn draw(&self, screen: &mut Screen, place: &Place, top: usize, bottom: usize) -> (usize, usize) {
        let width = place.width;
        let pad = usize::from(bottom - top >= HIGH);
        let columns = Columns {
            good_for: (width >= NARROW).then_some(if width >= WIDE { 40 } else { 35 }),
            window: (width >= WIDE).then_some(30),
            prices: [
                if width >= WIDE {
                    14
                } else if width >= NARROW {
                    10
                } else {
                    9
                },
                0,
            ],
        };
        let mut title = Line::new("Choose a model", TEXT.bold());
        push_to(&mut title, width, &self.per_million(), SOFT);
        put_row(screen, place, top, &title.slice(0, text::byte_at(&title.text, width)));

        let field = frame::field(screen, place, top + 2 + pad, (1, 0), signs::PROMPT);
        let filter = text::shorten(self.filter, width.saturating_sub(1));
        if filter.is_empty() {
            screen.put(
                place.left + 1,
                field,
                place.right,
                "Type a model, its maker or its provider",
                SOFT.on(Paper::Field),
            );
        }
        frame::put_in_field(screen, place, field, &Line::new(&filter, TEXT));

        let labels = field + 1 + pad;
        put_row(screen, place, labels, &labels_of(width, &columns));

        let keys = bottom - 1;
        let panel = self.panel(width);
        let first = keys - pad - panel.len();
        for (at, line) in panel.iter().enumerate() {
            put_row(screen, place, first + at, line);
        }
        put_row(screen, place, keys, &choices::keys_of(KEYS, width));
        self.draw_rows(screen, place, (labels + 1, first - 1 - pad), &columns, pad > 0);

        let before = self.filter.get(..self.cursor).unwrap_or(self.filter);
        (place.left + text::width(before).min(width - 1), field)
    }

    /// How many credits a dollar takes for this one. Only Blink is ever paid in credits.
    fn credits_for(&self, row: &Row<'_>) -> Option<f64> {
        self.pays_in.filter(|_| row.model.is_some_and(|model| model.provider.is_empty()))
    }

    fn price_of(&self, row: &Row<'_>) -> Option<Cost> {
        let price = row.model?.price?;
        let each = [price.read, price.written];
        Some(match self.credits_for(row) {
            Some(credits) => Cost { each: each.map(|usd| rounded(usd * credits)), sign: "" },
            None => Cost { each, sign: "$" },
        })
    }

    fn per_million(&self) -> String {
        let signs: Vec<&str> = self.rows.iter().filter_map(|row| Some(self.price_of(row)?.sign)).collect();
        let (credits, dollars) = (signs.contains(&""), signs.contains(&"$"));
        let what = match (credits, dollars) {
            (true, false) => "Credits",
            (true, true) => "Credits or $",
            (false, _) if self.pays_in.is_some() && signs.is_empty() => "Credits",
            (false, _) => "$",
        };
        format!("{what} per million tokens")
    }

    /// The list up to the row `end`, which says what isn't shown.
    fn draw_rows(
        &self,
        screen: &mut Screen,
        place: &Place,
        (top, end): (usize, usize),
        columns: &Columns,
        has_heads: bool,
    ) {
        let shown = self.shown(has_heads && self.filter.is_empty());
        let has_heads = shown.iter().any(|row| matches!(row, Shown::Head(_)));
        // All prices of a column have their points below each other.
        let longest = |at: usize| {
            let prices = self.rows.iter().filter_map(|row| self.price_of(row));
            prices.map(|price| digits_of(price.each[at])).max().unwrap_or(2)
        };
        let digits = [longest(0), longest(1)];
        let room = end - top;
        let marked = shown.iter().position(|row| matches!(row, Shown::Model(at) if *at == self.selected));
        let first = (marked.unwrap_or(0) + 1).saturating_sub(room);
        for (on, row) in (top..end).zip(&shown[first..]) {
            match row {
                Shown::Blank => {}
                Shown::Head(words) => put_row(screen, place, on, &Line::new(words, SOFT)),
                Shown::Model(at) => {
                    let is_marked = *at == self.selected;
                    put_row(
                        screen,
                        place,
                        on,
                        &self.row_of(&self.rows[*at], (is_marked, has_heads), (place.width, digits), columns),
                    );
                    if is_marked {
                        choose(screen, place, on, signs::CHOSEN);
                    }
                    screen.areas.push(Area::new(on, place.mark..place.right, Hit::Item(*at)));
                }
            }
        }
        let count = |rows: &[Shown<'_>]| rows.iter().filter(|row| matches!(row, Shown::Model(_))).count();
        let above = count(&shown[..first]);
        let below = count(shown.get(first + room..).unwrap_or_default());
        let mut foot = Vec::new();
        let is_unknown = self.rows.is_empty() && !self.more_come;
        foot.extend(is_unknown.then(|| "No model fits. enter tries the name as it is".to_owned()));
        foot.extend((above > 0).then(|| format!("{above} more ↑")));
        foot.extend((below > 0).then(|| format!("{below} more ↓")));
        foot.extend((self.hidden > 0).then(|| {
            format!("Type to find {} other{}", self.hidden, if self.hidden == 1 { "" } else { "s" })
        }));
        foot.extend(self.more_come.then(|| "Loading models for your account".to_owned()));
        put_row(screen, place, end, &Line::new(&text::shorten(&foot.join(GAP), place.width), SOFT));
    }

    fn shown(&self, has_heads: bool) -> Vec<Shown<'_>> {
        let heads: Vec<&str> = self.rows.iter().map(head_of).collect();
        let has_own = self.rows.iter().any(is_own);
        // One head over all of them says nothing, and neither does one over all there are.
        let says_something = has_own || self.hidden > 0 && heads.iter().any(|head| *head != heads[0]);
        if !has_heads || !says_something {
            return (0..self.rows.len()).map(Shown::Model).collect();
        }
        let mut out = Vec::new();
        for (at, head) in heads.iter().enumerate() {
            if at == 0 || heads[at - 1] != *head {
                out.extend((at > 0).then_some(Shown::Blank));
                out.push(Shown::Head(head));
            }
            out.push(Shown::Model(at));
        }
        out
    }

    /// What the marked one is. Always as many rows, so that nothing jumps while the mark moves.
    fn panel(&self, width: usize) -> Vec<Line> {
        let row = self.rows.get(self.selected);
        let model = row.and_then(|row| row.model);
        let mut about = Line::default();
        if let Some(row) = row {
            let window = model
                .and_then(|model| model.window)
                .map(|window| format!("{} context", format::count(window)));
            about.push(&text::exact(model.map_or(row.value, |model| &model.id)), TEXT);
            let others = model.into_iter().flat_map(|model| &model.about).map(String::as_str);
            for part in window.as_deref().into_iter().chain(others) {
                if about.width() + text::width(part) + GAP.len() > width {
                    break;
                }
                about.push(&format!("{GAP}{part}"), SOFT);
            }
        }
        vec![about, row.map_or_else(Line::default, |row| self.change(row, width)), self.levels(model, width)]
    }

    /// What the change to it costs, and who gets the conversation when that isn't Blink.
    fn change(&self, row: &Row<'_>, width: usize) -> Line {
        let model = row.model;
        if let Some(why) = model.and_then(|model| model.unavailable.as_ref()) {
            return Line::with_code(&text::prose(why), WARN).shortened(width, WARN);
        }
        if row.is_in_use {
            return Line::new("In use", ACCENT);
        }
        if self.tokens == 0 {
            return Line::default();
        }
        let host = model.map_or("", |model| &model.host);
        let mut line =
            Line::new(if host.is_empty() { "Switching reads the " } else { "Switching sends the " }, SOFT);
        line.push(&format!("{} tokens", format::count(self.tokens)), TEXT);
        line.push(" of this conversation again", SOFT);
        if !host.is_empty() {
            line.push(", to ", SOFT);
            line.push(&text::exact(host), TEXT);
        }
        if let Some(price) = model.and_then(|model| model.price) {
            let usd = self.tokens as f64 * price.read / 1_000_000.0;
            line.push(": ", SOFT);
            let costs = match self.credits_for(row) {
                Some(credits) if usd * credits < 0.01 => "under 0.01 credits".to_owned(),
                Some(credits) => format!("about {}", format::in_credits(usd * credits)),
                None if usd < 0.01 => "under $0.01".to_owned(),
                None => format!("about {}", format::dollars(usd)),
            };
            line.push(&costs, TEXT);
        }
        line.slice(0, text::byte_at(&line.text, width))
    }

    fn row_of(
        &self,
        row: &Row<'_>,
        (is_marked, has_heads): (bool, bool),
        (width, digits): (usize, [usize; 2]),
        columns: &Columns,
    ) -> Line {
        let style = if is_marked { TEXT.bold() } else { TEXT };
        // Without a column behind it the name may go up to the price.
        let price = self.price_of(row);
        let first =
            price.as_ref().map_or(0, |price| price.in_full(0).len() + digits[0] - digits_of(price.each[0]));
        let room = columns.good_for.map_or(width - columns.prices[0] - first - 1, |from| from - 2);
        let name = row.model.map_or(row.value, |model| &model.name);
        let mut line = Line::new(&text::shorten(&text::exact(name), room), style);
        // Its version tells a model from the next one, so the name goes first. The panel says it as well.
        if row.is_in_use && line.width() + IN_USE.len() <= room {
            line.push(IN_USE, ACCENT);
        }
        let Some(model) = row.model else { return line };
        // Under the name of its provider there is no need to say it again.
        let about = if model.is_own && !has_heads { &model.provider } else { &model.good_for };
        if let Some(from) = columns.good_for.filter(|_| !about.is_empty()) {
            // Up to what stands to the right of it.
            let room = columns.window.map_or(columns.prices[0] + first, |end| end + LONGEST_WINDOW) + 1;
            push_from(&mut line, from, &text::shorten(about, width.saturating_sub(from + room)), SOFT);
        }
        if let Some((end, window)) = columns.window.zip(model.window) {
            push_to(&mut line, width - end, &format::count(window), style);
        }
        if let Some(price) = price {
            for (at, (end, digits)) in columns.prices.iter().zip(digits).enumerate() {
                push_to(
                    &mut line,
                    width - end - (digits - digits_of(price.each[at])),
                    &price.in_full(at),
                    style,
                );
            }
        }
        line
    }

    fn levels(&self, model: Option<&Model>, width: usize) -> Line {
        let levels = model.map_or(&[][..], |model| &model.efforts);
        let mut line = Line::new("Thinking", SOFT);
        line.push("  ", SOFT);
        let mut level = |words: &str, is_chosen: bool| {
            line.push(&format!(" {words} "), if is_chosen { TEXT.bold().on(Paper::Chosen) } else { SOFT });
        };
        if self.has_own_level {
            level(OWN_LEVEL, model.is_some() && self.effort.is_none());
        }
        levels.iter().for_each(|known| level(effort_name(*known), Some(*known) == self.effort));
        line.slice(0, text::byte_at(&line.text, width))
    }
}

const KEYS: &[(&str, &str)] = &[("↑↓", "move"), ("tab", "thinking"), ("enter", "switch"), ("esc", "cancel")];

fn labels_of(width: usize, columns: &Columns) -> Line {
    let mut line = Line::new("Model", SOFT);
    if let Some(from) = columns.good_for {
        push_from(&mut line, from, "Good for", SOFT);
    }
    if let Some(end) = columns.window {
        push_to(&mut line, width - end, "Context", SOFT);
    }
    for (end, label) in columns.prices.iter().zip(["Input", "Output"]) {
        push_to(&mut line, width - end, label, SOFT);
    }
    line
}

const IN_USE: &str = "  in use";
/// `1.1M`, `262k`
const LONGEST_WINDOW: usize = 4;

/// Add words that begin at this column.
fn push_from(line: &mut Line, from: usize, words: &str, style: Style) {
    line.push(&" ".repeat(from.saturating_sub(line.width())), TEXT);
    line.push(words, style);
}

/// Add words that end at this column.
fn push_to(line: &mut Line, end: usize, words: &str, style: Style) {
    line.push(&" ".repeat(end.saturating_sub(line.width() + text::width(words))), TEXT);
    line.push(words, style);
}

/// How many digits a price has behind the point: `$0.30`, `$0.006`.
fn digits_of(usd: f64) -> usize {
    let is_enough = |digits: &i32| {
        let unit = 10f64.powi(*digits);
        ((usd * unit).round() / unit - usd).abs() < 1e-9
    };
    (2..5).find(is_enough).unwrap_or(5) as usize
}

/// Credits have no exact price, so two digits behind the point are enough, and three below a tenth.
fn rounded(credits: f64) -> f64 {
    let unit = if credits < 0.1 { 1_000.0 } else { 100.0 };
    (credits * unit).round() / unit
}

/// The words of the short list with credits in place of dollars: `3.33 credits in, 13.33 out`.
pub fn in_credits(detail: &str, model: &Model, credits: f64) -> Option<String> {
    let price = model.price.filter(|_| model.provider.is_empty())?;
    let dollars = format!("${:.2} in, ${:.2} out", price.read, price.written);
    let cost = Cost { each: [price.read, price.written].map(|usd| rounded(usd * credits)), sign: "" };
    Some(detail.replace(&dollars, &format!("{} credits in, {} out", cost.in_full(0), cost.in_full(1))))
}

impl Cost {
    /// `$0.25`, or `3.33` in credits.
    fn in_full(&self, at: usize) -> String {
        format!("{}{:.*}", self.sign, digits_of(self.each[at]), self.each[at])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_has_as_many_digits_as_it_needs() {
        for (usd, words) in [(0.25, "$0.25"), (0.005, "$0.005"), (10.0, "$10.00"), (0.1375, "$0.1375")] {
            assert_eq!(Cost { each: [usd, 0.0], sign: "$" }.in_full(0), words);
        }
        for (credits, words) in
            [(3.333_33, "3.33"), (13.333_3, "13.33"), (0.066_66, "0.067"), (20.0, "20.00")]
        {
            assert_eq!(Cost { each: [rounded(credits), 0.0], sign: "" }.in_full(0), words);
        }
    }
}
