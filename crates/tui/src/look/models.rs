//! The page to choose a model on: a line to narrow it down, a table, and below it what the marked one is and
//! what the change costs.

use blinkcode_protocol::Effort;

use super::{
    foot::effort_name,
    frame::{self, Place, choose, put_row},
    signs::{self, GAP},
};
use crate::{
    areas::{Area, Hit},
    choices,
    commands::{Model, Price},
    format,
    screen::Screen,
    style::{ACCENT, FAINT, Paper, SOFT, Style, TEXT, WARN},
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
    /// In the conversation. Another model has to read them all.
    pub tokens: u64,
    /// The level of the marked one.
    pub effort: Option<Effort>,
    pub more_come: bool,
}

/// With so many rows there is air between the parts.
const HIGH: usize = 29;
/// With fewer the list stands over the prompt, as others do.
pub const LEAST: usize = 16;
/// With so many columns the prices stand in the table.
const WIDE: usize = 90;

/// Where a number ends, counted from the right edge of the text.
struct Columns {
    window: usize,
    prices: Option<[usize; 3]>,
    switch: usize,
}

impl Page<'_> {
    /// Gives the place of the cursor.
    pub fn draw(&self, screen: &mut Screen, place: &Place, top: usize, bottom: usize) -> (usize, usize) {
        let width = place.width;
        let has_air = bottom - top >= HIGH;
        let columns = if width >= WIDE {
            Columns { window: 66, prices: Some([53, 38, 24]), switch: 2 }
        } else {
            Columns { window: 18, prices: None, switch: 0 }
        };
        let unit = "USD per million tokens";
        let mut title = Line::new("Choose a model", TEXT.bold());
        if columns.prices.is_some() && !has_air {
            push_to(&mut title, width, unit, SOFT);
        }
        put_row(screen, place, top, &title);

        let pad = usize::from(has_air);
        let field = frame::field(screen, place, top + 3 + 2 * pad, (1, pad), signs::PROMPT) + pad;
        let filter = text::shorten(self.filter, width.saturating_sub(1));
        let hint = "Type a model or its maker";
        if filter.is_empty() {
            screen.put(place.left + 1, field, place.right, hint, SOFT.on(Paper::Field));
        }
        frame::put_in_field(screen, place, field, &Line::new(&filter, TEXT));

        let mut row = field + pad + 2;
        if let Some([.., cached, written]) = columns.prices.filter(|_| has_air) {
            // Over the middle of the three prices.
            let middle = place.right - (cached + written) / 2 - 7;
            screen.put(middle - unit.len() / 2, row, place.right, unit, SOFT);
            row += 1;
        }
        put_row(screen, place, row, &self.labels(width, &columns));
        put_row(screen, place, row + 1, &frame::line(width, FAINT));
        row += 2 + pad;

        let panel = self.panel(width, &columns);
        let keys = bottom - 1;
        let first = keys - (panel.len() * (1 + pad) + 1);
        for (at, line) in panel.iter().enumerate() {
            put_row(screen, place, first + at * (1 + pad), line);
        }
        put_row(screen, place, first - 1 - pad, &frame::line(width, FAINT));
        put_row(screen, place, keys, &self.keys(width));

        self.draw_rows(screen, place, (row, first - 2 - pad), &columns);
        (place.left + text::width(&filter), field)
    }

    /// The table, with a blank row between two when all of them have that much room.
    fn draw_rows(&self, screen: &mut Screen, place: &Place, (top, end): (usize, usize), columns: &Columns) {
        let room = end - top;
        let step = if self.rows.len() * 2 <= room + 1 { 2 } else { 1 };
        let first = (self.selected + 1).saturating_sub(room);
        for (at, row) in
            self.rows.iter().enumerate().skip(first).take(if step == 2 { usize::MAX } else { room })
        {
            let is_marked = at == self.selected;
            let on = top + (at - first) * step;
            put_row(screen, place, on, &self.row(row, is_marked, place.width, columns));
            if is_marked {
                choose(screen, place, on, signs::CHOSEN);
            }
            screen.areas.push(Area::new(on, place.mark..place.right, Hit::Item(at)));
        }
        let below = self.rows.len().saturating_sub(first + room);
        let mut foot = Vec::new();
        foot.extend(
            (self.rows.is_empty() && !self.more_come)
                .then(|| "Nothing known fits. Enter takes it as it is typed".to_owned()),
        );
        foot.extend((first > 0).then(|| format!("{first} more ↑")));
        foot.extend((below > 0).then(|| format!("{below} more ↓")));
        foot.extend(self.more_come.then(|| "The models of your account are still coming".to_owned()));
        put_row(screen, place, end, &Line::new(&text::shorten(&foot.join(GAP), place.width), SOFT));
    }

    fn labels(&self, width: usize, columns: &Columns) -> Line {
        let mut line = Line::new("Model", SOFT);
        push_to(&mut line, width - columns.window, "Context", SOFT);
        for (end, label) in columns.prices.iter().flatten().zip(["Input", "Cached", "Output"]) {
            push_to(&mut line, width - end, label, SOFT);
        }
        if self.tokens > 0 {
            push_to(&mut line, width - columns.switch, "Cost to switch", SOFT);
        }
        line
    }

    fn row(&self, row: &Row<'_>, is_marked: bool, width: usize, columns: &Columns) -> Line {
        let style = if is_marked { TEXT.bold() } else { TEXT };
        let window = row.model.and_then(|model| model.window).map(format::count).unwrap_or_default();
        let current = if row.is_in_use { "  Current" } else { "" };
        let room = (width - columns.window).saturating_sub(window.len() + 2 + current.len());
        let name = row.model.map_or(row.value, |model| &model.name);
        let mut line = Line::new(&text::shorten(&text::exact(name), room), style);
        line.push(current, ACCENT);
        push_to(&mut line, width - columns.window, &window, style);
        let Some(price) = row.model.and_then(|model| model.price) else { return line };
        for (at, (end, usd)) in columns.prices.iter().flatten().zip(three(&price)).enumerate() {
            // Its point stands below that of the others.
            let price = in_full(usd);
            let spare = self.digits(at).saturating_sub(digits(&price));
            push_to(&mut line, width - end, &format!("{price}{}", " ".repeat(spare)), style);
        }
        if self.tokens > 0 {
            let usd = if row.is_in_use { 0.0 } else { self.to_switch(&price) };
            push_to(&mut line, width - columns.switch, &exactly(usd), style);
        }
        line
    }

    /// Digits behind the point of the longest price in this column.
    fn digits(&self, column: usize) -> usize {
        let prices = self.rows.iter().filter_map(|row| row.model?.price);
        prices.map(|price| digits(&in_full(three(&price)[column]))).max().unwrap_or(0)
    }

    /// Another model has read nothing yet, so all of it is new to it.
    fn to_switch(&self, price: &Price) -> f64 {
        self.tokens as f64 * price.read / 1_000_000.0
    }

    /// What the marked one is. Always as many rows, so that nothing jumps while the mark moves.
    fn panel(&self, width: usize, columns: &Columns) -> Vec<Line> {
        let row = self.rows.get(self.selected);
        let model = row.and_then(|row| row.model);
        let mut name = Line::default();
        if let Some(row) = row {
            name.push(&text::exact(model.map_or(row.value, |model| &model.name)), TEXT.bold());
            let id = model.map_or("", |model| &model.id);
            for part in [id, model.map_or("", |model| &model.about)] {
                if !part.is_empty() && name.width() + text::width(part) + 2 * GAP.len() < width {
                    name.push(&format!("{GAP}·{GAP}"), SOFT);
                    name.push(&text::exact(part), if part == id { TEXT } else { SOFT });
                }
            }
        }
        let mut out = vec![name];
        if columns.prices.is_none() {
            let price = model.and_then(|model| model.price).map_or_else(String::new, |price| {
                let [read, cached, written] = [price.read, price.cached, price.written].map(in_full);
                format!("{read} in   {cached} cached   {written} out, per million")
            });
            out.push(Line::new(&text::shorten(&price, width), TEXT));
        }
        out.push(row.map_or_else(Line::default, |row| self.change(row, width)));
        out.push(self.levels(model, width));
        out
    }

    /// Who gets the conversation with the change, and for how much.
    fn change(&self, row: &Row<'_>, width: usize) -> Line {
        let model = row.model;
        if let Some(why) = model.and_then(|model| model.unavailable.as_ref()) {
            return Line::new(&text::shorten(&text::prose(why), width), WARN);
        }
        if row.is_in_use {
            return Line::new("This session runs on it", SOFT);
        }
        if self.tokens == 0 {
            return Line::new("Nothing was sent yet, so changing costs nothing", SOFT);
        }
        let mut line = Line::new("Switching sends about ", TEXT);
        line.push(&format!("{} tokens", format::count(self.tokens)), TEXT.bold());
        if let Some(host) = model.map(|model| &model.host).filter(|host| !host.is_empty()) {
            line.push(" to ", TEXT);
            line.push(&text::exact(host), TEXT.bold());
        }
        if let Some(price) = model.and_then(|model| model.price) {
            let cost = exactly(self.to_switch(&price));
            let words = ". Reading them again costs about ";
            if line.width() + words.len() + cost.len() < width {
                line.push(words, TEXT);
                line.push(&cost, TEXT.bold());
            }
        }
        line.slice(0, text::byte_at(&line.text, width))
    }

    fn levels(&self, model: Option<&Model>, width: usize) -> Line {
        let levels = model.map_or(&[][..], |model| &model.efforts);
        let mut line = Line::new("Thinks", SOFT);
        if levels.is_empty() {
            line.push(&format!("{GAP}as it wants"), SOFT);
            return line;
        }
        line.push("  ", SOFT);
        if self.effort.is_none() {
            // Nobody chose, and nothing is known of what its maker does then.
            line.push(" as it wants ", TEXT.bold().on(Paper::Chosen));
        }
        for level in levels {
            let is_chosen = Some(*level) == self.effort;
            let style = if is_chosen { TEXT.bold().on(Paper::Chosen) } else { SOFT };
            line.push(&format!(" {} ", effort_name(*level)), style);
        }
        line.slice(0, text::byte_at(&line.text, width))
    }

    fn keys(&self, width: usize) -> Line {
        choices::keys_of(&[("↑↓", "move"), ("← →", "thinks"), ("enter", "switch"), ("esc", "cancel")], width)
    }
}

/// Add words that end at this column.
fn push_to(line: &mut Line, end: usize, words: &str, style: Style) {
    line.push(&" ".repeat(end.saturating_sub(line.width() + text::width(words))), TEXT);
    line.push(words, style);
}

/// A price with as many digits as it has: `$0.30`, `$0.006`.
fn in_full(usd: f64) -> String {
    let digits = (2..5).find(|digits| {
        let unit = 10f64.powi(*digits);
        ((usd * unit).round() / unit - usd).abs() < 1e-9
    });
    format!("${usd:.*}", digits.unwrap_or(5) as usize)
}

/// In the order of the columns.
fn three(price: &Price) -> [f64; 3] {
    [price.read, price.cached, price.written]
}

/// How many stand behind the point.
fn digits(price: &str) -> usize {
    price.split_once('.').map_or(0, |(_, behind)| behind.len())
}

/// What a change costs is mostly less than a cent.
fn exactly(usd: f64) -> String {
    if usd < 1.0 { format!("${usd:.4}") } else { format::dollars(usd) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_has_as_many_digits_as_it_needs() {
        for (usd, words) in [(0.25, "$0.25"), (0.005, "$0.005"), (10.0, "$10.00"), (0.1375, "$0.1375")] {
            assert_eq!(in_full(usd), words);
        }
        assert_eq!((exactly(0.00114), exactly(3.0)), ("$0.0011".into(), "$3.00".into()));
    }
}
