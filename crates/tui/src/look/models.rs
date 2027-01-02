//! The page to choose a model on: a line to look for one, all there are under their makers, and below the list what the
//! marked one is and what the change costs.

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
    /// What it stands under.
    pub head: &'a str,
    /// It stands for the older models of this maker, which are folded.
    pub is_older: bool,
}

/// Which part of the list is in the window. It moves only as far as the mark needs it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Scroll {
    from: usize,
    /// How many rows it has.
    pub rows: usize,
    /// The head over the marked one goes to the top, for who goes from maker to maker.
    pub is_at_top: bool,
}

pub struct Page<'a> {
    pub rows: Vec<Row<'a>>,
    pub selected: usize,
    pub filter: &'a str,
    /// In `filter`, in bytes.
    pub cursor: usize,
    /// How many models there are.
    pub count: usize,
    /// The heads that are no maker, the one over the favorites first.
    pub above: &'a [&'a str],
    /// The faster way to the marked one, or from that one back to the usual.
    pub other_speed: Option<&'a Model>,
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

/// What stands in a row of the list. A head is that of the row with this number.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Head(usize),
    Model(usize),
    Blank,
}

/// What a million tokens cost, read and written, in what pays for them.
struct Cost {
    each: [f64; 2],
    sign: &'static str,
}

impl Page<'_> {
    /// Gives the place of the cursor, and which part of the list is shown now.
    pub fn draw(
        &self,
        screen: &mut Screen,
        place: &Place,
        (top, bottom): (usize, usize),
        scroll: Scroll,
    ) -> ((usize, usize), Scroll) {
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
        put_row(screen, place, keys, &self.keys(width));
        let scroll = self.draw_rows(screen, place, (labels + 1, first - 1), &columns, (pad > 0, scroll));

        let before = self.filter.get(..self.cursor).unwrap_or(self.filter);
        ((place.left + text::width(before).min(width - 1), field), scroll)
    }

    fn keys(&self, width: usize) -> Line {
        let enter = if self.rows.get(self.selected).is_some_and(|row| row.is_older) { "open" } else { "use" };
        let mut keys = vec![("↑↓", "move"), ("←→", "maker"), ("ctrl+f", "favorite"), ("enter", enter)];
        keys.push(("esc", "cancel"));
        if self.filter.is_empty() {
            return choices::keys_without(&keys, &[0, 2, 1], width);
        }
        // There the arrows are for the words.
        keys.remove(1);
        choices::keys_without(&keys, &[0, 1], width)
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

    /// The list from `top` up to `end`. Its first row is the head over the model below it, wherever somebody is.
    fn draw_rows(
        &self,
        screen: &mut Screen,
        place: &Place,
        (top, end): (usize, usize),
        columns: &Columns,
        (has_gaps, scroll): (bool, Scroll),
    ) -> Scroll {
        let (shown, room) = (self.shown(has_gaps), end.saturating_sub(top).max(2));
        let from = self.first_row(&shown, room, scroll);
        let scroll = Scroll { from, rows: room - 1, is_at_top: false };
        let Some(Shown::Head(first) | Shown::Model(first)) = shown.get(from) else {
            let words = if self.more_come { LOADING } else { "No model fits. enter tries the name as it is" };
            put_row(screen, place, top, &Line::new(&text::shorten(words, place.width), SOFT));
            return scroll;
        };
        let mut head = Line::new(&text::exact(self.rows[*first].head), TEXT.bold());
        let where_it_is = self.where_it_is(&self.rows[*first]);
        if head.width() + text::width(&where_it_is) + GAP.len() <= place.width {
            push_to(&mut head, place.width, &where_it_is, SOFT);
        }
        put_row(screen, place, top, &head.shortened(place.width, SOFT));
        for (on, row) in (top + 1..top + room).zip(&shown[from + 1..]) {
            match row {
                Shown::Blank => {}
                Shown::Head(at) => {
                    let head = Line::new(&text::exact(self.rows[*at].head), TEXT.bold());
                    put_row(screen, place, on, &head.shortened(place.width, SOFT));
                }
                Shown::Model(at) => {
                    let is_marked = *at == self.selected;
                    let line = self.row_of(&self.rows[*at], is_marked, place.width, columns);
                    put_row(screen, place, on, &line);
                    if is_marked {
                        choose(screen, place, on, signs::CHOSEN);
                    }
                    screen.areas.push(Area::new(on, place.mark..place.right, Hit::Item(*at)));
                }
            }
        }
        scroll
    }

    /// The row of the list that the window begins with. Where that is no head, the head over it takes its place, so the
    /// marked one always stands below it.
    fn first_row(&self, shown: &[Shown], room: usize, scroll: Scroll) -> usize {
        let marked = shown.iter().position(|row| *row == Shown::Model(self.selected)).unwrap_or(0);
        let most = shown.len().saturating_sub(room);
        let mut from = scroll.from;
        if scroll.is_at_top {
            from = shown[..marked].iter().rposition(|row| matches!(row, Shown::Head(_))).unwrap_or(from);
        }
        from = from.max((marked + 1).saturating_sub(room)).min(marked.saturating_sub(1)).min(most);
        match shown.get(from) {
            // Also at the end: a blank row below the last one is better than that one out of sight.
            Some(Shown::Blank) => from + 1,
            _ => from,
        }
    }

    /// `3 of 24 makers`, or how many there are of both.
    fn where_it_is(&self, row: &Row<'_>) -> String {
        if self.more_come {
            return LOADING.to_owned();
        }
        if !self.filter.is_empty() {
            return format!("{} found", self.rows.len());
        }
        let is_of_maker =
            |row: &Row<'_>| !row.model.is_some_and(|model| model.is_own) && !self.above.contains(&row.head);
        let mut makers: Vec<&str> = Vec::new();
        for row in self.rows.iter().filter(|row| is_of_maker(row)) {
            if makers.last() != Some(&row.head) {
                makers.push(row.head);
            }
        }
        match makers.iter().position(|maker| *maker == row.head && is_of_maker(row)) {
            Some(at) => format!("{} of {}", at + 1, format::plural(makers.len(), "maker", "makers")),
            None => {
                let models = format::plural(self.count, "model", "models");
                if makers.is_empty() {
                    return models;
                }
                format!("{models} from {}", format::plural(makers.len(), "maker", "makers"))
            }
        }
    }

    fn shown(&self, has_gaps: bool) -> Vec<Shown> {
        let mut out = Vec::new();
        for (at, row) in self.rows.iter().enumerate() {
            if at == 0 || self.rows[at - 1].head != row.head {
                out.extend((at > 0 && has_gaps).then_some(Shown::Blank));
                out.push(Shown::Head(at));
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
        let speed = self.speed(model).unwrap_or_default();
        let room = width.saturating_sub(if speed.is_empty() { 0 } else { speed.width() + GAP.len() });
        if let Some(row) = row.filter(|row| row.is_older) {
            about.push(&format!("Older models of {}", text::exact(row.head)), SOFT);
        } else if let Some(row) = row {
            let window = model
                .and_then(|model| model.window)
                .map(|window| format!("{} context", format::count(window)));
            about.push(&text::exact(model.map_or(row.value, |model| &model.id)), TEXT);
            // In the list a price has one digit behind the point.
            let price = self.price_of(row);
            let price = price.map(|price| format!("{} in, {} out", price.in_full(0), price.in_full(1)));
            let about_it = model.map_or("", |model| &*model.about);
            for part in [window.as_deref().unwrap_or(""), price.as_deref().unwrap_or(""), about_it] {
                if !part.is_empty() && about.width() + text::width(part) + GAP.len() <= room {
                    about.push(&format!("{GAP}{part}"), SOFT);
                }
            }
        }
        if !speed.is_empty() && about.width() <= room {
            about.push(&" ".repeat(width - about.width() - speed.width()), TEXT);
            about.push_line(&speed);
        }
        let change = row.filter(|row| !row.is_older).map(|row| self.change(row, width));
        vec![about.shortened(width, SOFT), change.unwrap_or_default(), self.levels(model, width)]
    }

    /// `ctrl+s fast: 2x the price`, for a model that has a faster way.
    fn speed(&self, model: Option<&Model>) -> Option<Line> {
        let (model, other) = (model?, self.other_speed?);
        let words = match (model.price, other.price) {
            _ if !model.faster_than.is_empty() => "as usual".to_owned(),
            (Some(now), Some(then)) if now.read > 0.0 && then.read > now.read => {
                let times = (then.read / now.read * 10.0).round() / 10.0;
                format!("fast: {times}x the price")
            }
            _ => "fast".to_owned(),
        };
        Some(choices::keys_of(&[("ctrl+s", &words)], usize::MAX / 2))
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
        let costs = model.and_then(|model| model.price).map(|price| {
            let usd = self.tokens as f64 * price.read / 1_000_000.0;
            match self.credits_for(row) {
                Some(credits) if usd * credits < 0.01 => "under 0.01 credits".to_owned(),
                Some(credits) => format!("about {}", format::in_credits(usd * credits)),
                None if usd < 0.01 => "under $0.01".to_owned(),
                None => format!("about {}", format::dollars(usd)),
            }
        });
        // An amount is never cut. Where there is little room fewer words say what it is for.
        let line = |before: &str, after: &str| {
            let mut line = Line::new(before, SOFT);
            line.push(&format!("{} tokens", format::count(self.tokens)), TEXT);
            line.push(after, SOFT);
            if !host.is_empty() {
                line.push(", to ", SOFT);
                line.push(&text::exact(host), TEXT);
            }
            if let Some(costs) = &costs {
                line.push(": ", SOFT);
                line.push(costs, TEXT);
            }
            line
        };
        let does = if host.is_empty() { "reads" } else { "sends" };
        let all = [
            line(&format!("Switching {does} the "), " of this conversation again"),
            line(&format!("Switching {does} "), " again"),
            line("", " again"),
        ];
        let fits = all.iter().position(|line| line.width() <= width);
        fits.map_or_else(Line::default, |at| all[at].clone())
    }

    fn row_of(&self, row: &Row<'_>, is_marked: bool, width: usize, columns: &Columns) -> Line {
        let style = if is_marked { TEXT.bold() } else { TEXT };
        if row.is_older {
            return Line::new(row.value, if is_marked { style } else { SOFT });
        }
        // Without a column behind it the name may go up to the price.
        let price = self.price_of(row);
        let first = price.as_ref().map_or(0, |price| in_column(price.each[0], price.sign).len());
        let room = columns.good_for.map_or(width - columns.prices[0] - first - 1, |from| from - 2);
        let name = row.model.map_or(row.value, |model| &model.name);
        let mut line = Line::new(&text::shorten(&text::exact(name), room), style);
        // Its version tells a model from the next one, so the name goes first. The panel says it as well.
        if row.is_in_use && line.width() + IN_USE.len() <= room {
            line.push(IN_USE, ACCENT);
        }
        let Some(model) = row.model else { return line };
        let is_told = self.above.first() == Some(&row.head);
        if model.is_favorite && !is_told && line.width() + FAVORITE.len() <= room {
            line.push(FAVORITE, SOFT);
        }
        // Whose key it runs on, unless the head over it says so.
        let is_theirs = model.good_for.is_empty() && model.provider != row.head;
        let about = if is_theirs { &model.provider } else { &model.good_for };
        if let Some(from) = columns.good_for.filter(|_| !about.is_empty()) {
            // Up to what stands to the right of it.
            let room = columns.window.map_or(columns.prices[0] + first, |end| end + LONGEST_WINDOW) + 1;
            push_from(&mut line, from, &text::shorten(about, width.saturating_sub(from + room)), SOFT);
        }
        if let Some((end, window)) = columns.window.zip(model.window) {
            push_to(&mut line, width - end, &format::count(window), style);
        }
        if let Some(price) = price {
            for (end, each) in columns.prices.iter().zip(price.each) {
                push_to(&mut line, width - end, &in_column(each, price.sign), style);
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
        let key = choices::keys_of(&[("tab", "changes it")], width);
        if !levels.is_empty() && line.width() + GAP.len() + key.width() <= width {
            line.push(&" ".repeat(width - line.width() - key.width()), TEXT);
            line.push_line(&key);
        }
        line.slice(0, text::byte_at(&line.text, width))
    }
}

const LOADING: &str = "Loading models for your account";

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
const FAVORITE: &str = "  favorite";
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

/// As it stands in a column of the list: one digit behind the point is enough to compare them by.
fn in_column(price: f64, sign: &str) -> String {
    match price {
        0.0 => format!("{sign}0.0"),
        ..0.1 => format!("<{sign}0.1"),
        // Half a digit goes up: nothing looks cheaper than it is.
        _ => format!("{sign}{:.1}", (price * 10.0 + 1e-6).round() / 10.0),
    }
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
        // In the list they stand below each other.
        for (price, words) in [
            (3.333, "3.3"),
            (0.25, "0.3"),
            (266.67, "266.7"),
            (1_066.67, "1066.7"),
            (0.05, "<0.1"),
            (0.1, "0.1"),
            (0.0, "0.0"),
        ] {
            assert_eq!(in_column(price, ""), words);
        }
        assert_eq!(in_column(0.056, "$"), "<$0.1");
    }
}
