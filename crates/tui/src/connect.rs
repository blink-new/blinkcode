//! The page before the first session: one question with its answers, and a place to paste a key into.
//!
//! [`Connect`] is all of its state, without a terminal or a clock.

use blinkcode_protocol::Secret;
use serde::Deserialize;

use crate::{
    areas::{Area, Hit},
    choices,
    field::Field,
    input::{Code, Input, Key},
    look::{
        frame::{Place, put_row, put_rows},
        signs::{self, GAP},
        start::{self, Head, Start},
    },
    screen::Screen,
    style::{Paper, SOFT, TEXT},
    terminal::Copied,
    text::{self, Line, wrap},
};

/// One question with its answers. Everything is plain text, in the order it is read.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Page {
    /// What went wrong with the last answer.
    pub trouble: Option<String>,
    pub question: String,
    /// Said beside the question, where there is room for it.
    pub aside: String,
    pub ways: Vec<Way>,
    /// A key can be pasted here.
    pub key: Option<KeyHere>,
    pub hints: Vec<String>,
    /// A page for the browser. It is one link over all of its rows, and the key `c` copies it.
    pub address: Option<String>,
    /// Nothing is marked until the person marks it. For answers that can't be taken back, where Enter alone must not
    /// take one.
    pub starts_unmarked: bool,
    /// The question in a few words, for somebody who presses what means nothing here.
    pub in_short: String,
    /// Esc goes to the page before, and else leaves the program.
    pub has_a_page_before: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Way {
    pub name: String,
    pub about: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct KeyHere {
    /// It stands below this answer, and else below all of them.
    pub below: Option<usize>,
    /// Stands there as long as nothing else does.
    pub hint: String,
    /// The same for a screen reader, which shows no dots. Without it the hint is said.
    pub said: String,
    /// How the keys that we know begin. With them no other letter that is typed begins one, only a paste. Without
    /// them the page is for the key, and everything belongs to it.
    pub begins: Vec<String>,
}

/// What the person did with a page.
#[derive(Debug, Clone, PartialEq)]
pub enum Picked {
    Way(usize),
    /// As it was pasted or typed, with whatever stood around it.
    Key(Secret),
    Back,
}

/// The widest its text gets, as on the first screen of a session.
const WIDEST: usize = 76;
/// The choice behind the key 0.
const TENTH: usize = 9;
/// Less room than this says too little about an answer to stand beside it.
const LEAST_ABOUT: usize = 24;
/// A number alone is a choice. With a letter right behind it, it begins a key.
const TOGETHER_MS: u64 = 20;
/// What comes in one piece without the marks of a paste is one from this length on. Less can be a word.
const SHORTEST_KEY: usize = 16;
/// It copies the address of a page, where one stands.
const COPIES: char = 'c';
/// Somebody who presses Enter once more right after the one that took a key doesn't mean the next page.
const ENTER_OF_KEY_MS: u64 = 1_000;

#[derive(Debug, Default)]
pub struct Connect {
    folder: String,
    branch: Option<String>,
    is_inline: bool,
    page: Page,
    marked: Option<usize>,
    key: Option<Field>,
    /// The page with the field went away while somebody typed a key. The rest of it goes nowhere, until Enter or Esc.
    drops_rest: bool,
    /// What may still become a key, and when its last letter came: so far the beginning of one that we know, or
    /// too short.
    begun: (String, u64),
    number: Option<(char, u64)>,
    /// When Enter took a key.
    taken_at: Option<u64>,
    /// Somebody has pressed what means nothing here, and is told what does.
    is_lost: bool,
    /// The address, until somebody has taken it to the clipboard.
    to_copy: Option<String>,
    /// What came of that.
    copied: Option<String>,
}

/// How much air there is.
#[derive(Clone, Copy)]
struct Dense {
    head: Option<Head>,
    has_air: bool,
    has_abouts: bool,
}

struct Row {
    line: Line,
    way: Option<usize>,
    /// It begins where the signs stand.
    is_title: bool,
}

impl Row {
    fn new(line: Line) -> Self {
        Self { line, way: None, is_title: false }
    }
}

struct Layout {
    place: Place,
    dense: Dense,
    top: usize,
    body: Vec<Row>,
    keys: usize,
}

impl Connect {
    pub fn new(folder: &str, branch: Option<&str>, is_inline: bool) -> Self {
        let (folder, branch) = (folder.to_owned(), branch.map(str::to_owned));
        Self { folder, branch, is_inline, ..Self::default() }
    }

    pub fn set(&mut self, page: Page) {
        self.marked = (!page.starts_unmarked).then_some(0);
        self.is_lost = false;
        self.drops_rest |= self.has_key();
        (self.page, self.key, self.number) = (page, None, None);
        (self.to_copy, self.copied) = (None, None);
        self.begun.0.clear();
    }

    /// What was asked to be copied since the last time.
    pub fn take_copy(&mut self) -> Option<String> {
        self.to_copy.take()
    }

    pub fn said_of_copy(&self) -> Option<&str> {
        self.copied.as_deref()
    }

    pub fn copied(&mut self, how: &Copied) {
        self.copied = Some(how.words("the address"));
    }

    // ---- What the person does ----

    pub fn input(&mut self, input: Input, now: u64) -> Option<Picked> {
        if self.drops_rest {
            let Input::Key(key) = input else { return None };
            let is_way_out = key.ctrl && matches!(key.code, Code::Char('c' | 'd'));
            self.drops_rest =
                !is_way_out && !(matches!(key.code, Code::Enter | Code::Escape) && key.is_alone());
            if !is_way_out {
                // That key chooses nothing. From a page with nothing to choose it leads on.
                return (!self.drops_rest && self.page.ways.is_empty()).then_some(Picked::Back);
            }
        }
        let input = match (input, self.number) {
            // The first digit of a key can arrive by itself, right before the rest.
            (Input::Burst(text), Some((number, _))) => Input::Burst(format!("{number}{text}")),
            (input, _) => input,
        };
        match input {
            Input::Key(key) => self.press(key, now),
            // Not every terminal puts marks around a paste, and a word that is typed quickly is none.
            Input::Burst(text) if !self.has_key() && !self.may_be_a_key(&text) => {
                (self.number, self.is_lost) = (None, true);
                None
            }
            Input::Paste(text) | Input::Burst(text) => {
                // It is shown as dots, so that somebody sees that it is there. What stood there before can't
                // be read, so nobody can want to add to it.
                self.number = None;
                if self.page.key.is_some() && !text.trim().is_empty() {
                    let mut field = Field::hidden();
                    self.key = field.paste(&text).then_some(field);
                }
                None
            }
            _ => None,
        }
    }

    /// While a key waits for Enter, a click would throw it away.
    pub fn click(&self, way: usize) -> Option<Picked> {
        (!self.has_key() && way < self.page.ways.len()).then_some(Picked::Way(way))
    }

    /// When a number that was pressed counts, if nothing follows.
    pub fn wakes_at(&self) -> Option<u64> {
        self.number.map(|(_, at)| at)
    }

    pub fn tick(&mut self, now: u64) -> Option<Picked> {
        let (number, _) = self.number.take_if(|(_, at)| *at <= now)?;
        self.numbered(number)
    }

    pub fn has_key(&self) -> bool {
        self.key.as_ref().is_some_and(|field| !field.is_empty())
    }

    fn numbered(&self, number: char) -> Option<Picked> {
        // On a keyboard the 0 stands behind the 9.
        let at = usize::try_from(number.to_digit(10)?).ok()?.checked_sub(1).unwrap_or(TENTH);
        (at < self.page.ways.len()).then_some(Picked::Way(at))
    }

    fn press(&mut self, key: Key, now: u64) -> Option<Picked> {
        let is_letter = matches!(key.code, Code::Char(_)) && !key.ctrl && !key.alt;
        let number = self.number.take().map(|(number, _)| number);
        if !is_letter && let Some(picked) = number.and_then(|number| self.numbered(number)) {
            return Some(picked);
        }
        if !is_letter {
            self.begun.0.clear();
            self.is_lost = false;
        }
        // However often it is pressed until then.
        let is_once_more = self.taken_at.is_some_and(|at| now < at + ENTER_OF_KEY_MS);
        match key.code {
            Code::Char('c' | 'd') if key.ctrl => return Some(Picked::Back),
            Code::Escape if self.has_key() => self.key = None,
            Code::Escape => return Some(Picked::Back),
            Code::Enter if self.has_key() => {
                self.taken_at = Some(now);
                return self.key.take().map(|mut key| Picked::Key(key.take()));
            }
            Code::Enter if is_once_more || key.burst || key.repeat => {}
            Code::Enter => {
                self.is_lost = self.marked.is_none();
                return self.marked.filter(|at| *at < self.page.ways.len()).map(Picked::Way);
            }
            Code::Up => self.marked = Some(self.marked.map_or(0, |at| at.saturating_sub(1))),
            Code::Down => {
                let last = self.page.ways.len().saturating_sub(1);
                self.marked = Some(self.marked.map_or(0, |at| (at + 1).min(last)));
            }
            // Another digit begins a key.
            Code::Char(number)
                if is_letter && !key.burst && !self.has_key() && self.numbered(number).is_some() =>
            {
                if self.page.key.is_none() {
                    return self.numbered(number);
                }
                self.number = Some((number, now + TOGETHER_MS));
            }
            Code::Char(COPIES) if self.may_copy() && is_letter && !key.burst => {
                self.to_copy.clone_from(&self.page.address);
            }
            _ if self.page.key.is_some() => {
                let before: String = number.into_iter().collect();
                let before = self.begins_a_key(&before, key, now)?;
                self.is_lost = false;
                let field = self.key.get_or_insert_with(Field::hidden);
                for letter in before.chars() {
                    field.key(Key::new(Code::Char(letter)));
                }
                field.key(key);
            }
            _ => self.is_lost |= is_letter,
        }
        None
    }

    /// What stood before this letter, when the two begin a key or go on with one.
    fn begins_a_key(&mut self, number: &str, key: Key, now: u64) -> Option<String> {
        if self.has_key() || self.begins().is_empty() {
            return Some(number.to_owned());
        }
        let (begun, at) = std::mem::take(&mut self.begun);
        // A paste that comes later has nothing to do with it.
        let begun = if key.burst && now > at + TOGETHER_MS { String::new() } else { begun };
        let before = begun + number;
        let Code::Char(letter) = key.code else { return None };
        let text = format!("{before}{letter}");
        if self.begins().contains(&text) || key.burst && is_long_enough(&text) {
            return Some(before);
        }
        // `ssk-` is a slip of the finger, and the second letter begins again.
        let goes_on = |text: &String| self.begins().iter().any(|begin| begin.starts_with(text.as_str()));
        let is_lost = !goes_on(&text) && !goes_on(&letter.to_string());
        let begun = if key.burst && !letter.is_whitespace() {
            Some(text)
        } else {
            [text, letter.to_string()].into_iter().find(goes_on)
        };
        (self.begun, self.is_lost) = ((begun.unwrap_or_default(), now), is_lost);
        None
    }

    fn begins(&self) -> &[String] {
        self.page.key.as_ref().map_or(&[], |key| &key.begins)
    }

    fn may_be_a_key(&self, text: &str) -> bool {
        let text = text.trim();
        let is_known = self.begins().iter().any(|begin| text.starts_with(begin.as_str()));
        self.begins().is_empty() || is_known || is_long_enough(text)
    }

    /// No key that is pasted beside an address begins with that letter.
    fn may_copy(&self) -> bool {
        self.page.address.is_some() && !self.has_key()
    }

    /// What to press, once somebody has pressed something else.
    pub fn way_out(&self) -> Option<String> {
        let Page { ways, key, in_short, .. } = &self.page;
        if !self.is_lost || self.has_key() {
            return None;
        }
        let numbers = match ways.len() {
            0 if key.is_some() => return Some("Paste a key, or press esc to go back".into()),
            0 => return None,
            count @ 1..=4 => {
                let (last, start): (usize, Vec<_>) = (count, (1..count).map(|n| n.to_string()).collect());
                if start.is_empty() { last.to_string() } else { format!("{} or {last}", start.join(", ")) }
            }
            count @ ..TENTH => format!("1 to {count}"),
            _ => "1 to 9, or 0".to_owned(),
        };
        Some(match (in_short.is_empty(), key) {
            (false, _) => format!("Press {numbers}: {in_short}"),
            (true, Some(_)) => format!("Choose {numbers}, or paste a key"),
            (true, None) => format!("Choose {numbers}"),
        })
    }

    // ---- How it looks ----

    pub fn draw(&self, screen: &mut Screen) {
        screen.clear();
        let Layout { place, dense, top, body, keys } = self.layout(screen.cols(), screen.rows());
        let mut row = top;
        if let Some(head) = &dense.head {
            let start = Start {
                folder: &self.folder,
                branch: self.branch.as_deref(),
                is_before: true,
                ..Start::default()
            };
            head.draw(screen, &place, row, &start);
            row += head.height + head.below();
        }
        for Row { line, way, is_title } in &body {
            if *is_title {
                screen.put_line(place.mark, row, place.right, line);
            } else {
                put_row(screen, &place, row, line);
            }
            if let Some(way) = way {
                screen.areas.push(Area::new(row, place.mark..place.right, Hit::Choice(*way)));
            }
            row += 1;
        }
        put_rows(screen, &place, keys, &[self.keys(place.width)]);
    }

    /// The rows it needs in the terminal's own scrollback, in a window with so many.
    pub fn height(&self, cols: usize, rows: usize) -> usize {
        self.layout(cols, rows).keys + 1
    }

    /// The parts with as much air as fits, in the middle of the window, and the keys at its foot.
    fn layout(&self, cols: usize, rows: usize) -> Layout {
        let place = start::place(cols, WIDEST);
        let (large, small) = (Some(Head::largest(&place, rows)), Some(Head::small(&place)));
        let all = [
            (large, true, true),
            (small, true, true),
            (small, false, true),
            (None, false, true),
            (None, false, false),
        ];
        let may_be_large = !self.is_inline;
        let mut out = None;
        for (head, has_air, has_abouts) in all.into_iter().skip(usize::from(!may_be_large)) {
            let dense = Dense { head, has_air, has_abouts };
            let body = self.body(&place, dense);
            let height = head.map_or(0, |head| head.height + head.below()) + body.len();
            // An empty row above, one before the keys, and one below them.
            let around = if head.is_some() { 3 } else { 1 };
            let fits = height + around <= rows;
            out = Some((dense, body, height));
            if fits {
                break;
            }
        }
        let (dense, mut body, height) = out.unwrap_or((Dense::NONE, Vec::new(), 0));
        if dense.head.is_none() {
            self.keep_marked(&mut body, rows.saturating_sub(1));
            return Layout { place, dense, top: 0, body, keys: rows.saturating_sub(1) };
        }
        let top = if self.is_inline { 1 } else { (rows.saturating_sub(height + 2) / 2).max(1) };
        let keys = if self.is_inline { top + height + 1 } else { rows.saturating_sub(2) };
        Layout { place, dense, top, body, keys }
    }

    /// Where not all answers fit, those around the marked one.
    fn keep_marked(&self, body: &mut Vec<Row>, room: usize) {
        if body.len() > room {
            let first = body.iter().position(|row| row.way.is_some()).unwrap_or(0).min(room);
            let marked =
                body.iter().rposition(|row| row.way.is_some() && row.way == self.marked).unwrap_or(0);
            let end = (first + (marked + 1).saturating_sub(room)).min(body.len());
            body.drain(first..end);
            body.truncate(room);
        }
    }

    fn body(&self, place: &Place, dense: Dense) -> Vec<Row> {
        let page = &self.page;
        let width = place.width;
        let mut rows = Vec::new();
        if let Some(trouble) = &page.trouble {
            let mut lines = wrapped(&Line::with_code(&text::prose(trouble), TEXT), width);
            if let Some(first) = lines.first_mut() {
                first.sign = Some(signs::NOT_PROVED);
            }
            rows.extend(lines.into_iter().map(Row::new));
            rows.push(Row::new(Line::default()));
        }
        let widest = place.right - place.mark;
        let mut question = wrapped(&Line::with_code(&text::prose(&page.question), TEXT.bold()), widest);
        if let [one] = &mut question[..]
            && one.width() + GAP.len() + page.aside.len() <= widest
        {
            let gap = widest - one.width() - page.aside.len();
            one.push(&" ".repeat(gap), TEXT);
            one.push(&page.aside, SOFT);
        }
        rows.extend(question.into_iter().map(|line| Row { line, way: None, is_title: true }));
        let below = page.key.as_ref().map(|key| key.below);
        for at in 0..page.ways.len() {
            if at == 0 || dense.has_air && self.says_more() {
                rows.push(Row::new(Line::default()));
            }
            rows.extend(
                self.way(at, width, dense).into_iter().map(|line| Row { way: Some(at), ..Row::new(line) }),
            );
            if below == Some(Some(at)) {
                rows.push(Row::new(self.key_row(width)));
            }
        }
        if below == Some(None) {
            rows.push(Row::new(Line::default()));
            rows.push(Row::new(self.key_row(width)));
        }
        // It takes the place of other words, so nothing moves away from the person. Where a key can be pasted, that is
        // where what they typed would stand.
        let instead = self.way_out().filter(|_| page.key.is_none());
        for (at, hint) in page.hints.iter().enumerate() {
            let line = match &instead {
                Some(words) if at + 1 == page.hints.len() => Line::new(words, TEXT.bold()),
                _ => Line::with_code(&text::prose(hint), SOFT),
            };
            rows.push(Row::new(Line::default()));
            rows.extend(wrapped(&line, width).into_iter().map(Row::new));
        }
        if let Some(address) = &page.address {
            rows.push(Row::new(Line::default()));
            for part in address_rows(&text::exact(address), width) {
                let mut line = Line::default();
                line.push_link(&part, SOFT, Some(address.as_str().into()));
                rows.extend(wrapped(&line, width).into_iter().map(Row::new));
            }
            if let Some(words) = &self.copied {
                rows.push(Row::new(Line::default()));
                rows.extend(wrapped(&Line::new(&text::exact(words), TEXT), width).into_iter().map(Row::new));
            }
        }
        rows
    }

    /// Do the answers say more than their names?
    fn says_more(&self) -> bool {
        self.page.ways.iter().any(|way| !way.about.is_empty())
    }

    fn way(&self, at: usize, width: usize, dense: Dense) -> Vec<Line> {
        let Way { name, about } = &self.page.ways[at];
        // While a key waits, that is what Enter takes.
        let is_marked = Some(at) == self.marked && !self.has_key();
        let style = if is_marked || self.says_more() { TEXT.bold() } else { TEXT };
        let mut line = Line::new(&text::shorten(&text::exact(name), width), style);
        let about = Line::new(&text::exact(about), if is_marked { TEXT } else { SOFT });
        let column = self.page.ways.iter().map(|way| text::width(&way.name)).max().unwrap_or(0) + GAP.len();
        let mut lines = Vec::new();
        if about.is_empty() || !dense.has_abouts {
            lines.push(line);
        } else if column + LEAST_ABOUT.max(about.width()) <= width || column + 2 * LEAST_ABOUT <= width {
            line.push(&" ".repeat(column.saturating_sub(line.width())), TEXT);
            line.push(&text::shorten(&about.text, width - column), about.runs[0].style);
            lines.push(line);
        } else {
            lines.push(line);
            lines.push(Line::new(&text::shorten(&about.text, width), about.runs[0].style));
        }
        choices::number(&mut lines, at, is_marked);
        if at == TENTH
            && let Some(first) = lines.first_mut()
        {
            first.sign = Some(signs::tenth(is_marked));
        }
        lines
    }

    fn key_row(&self, width: usize) -> Line {
        let hint = self.page.key.as_ref().map_or("", |key| &key.hint);
        let empty = Field::hidden();
        let line = match self.way_out() {
            Some(words) => Line::new(&text::shorten(&words, width), TEXT.bold()),
            None => self.key.as_ref().unwrap_or(&empty).row(width, hint).0,
        };
        // Without answers it is what the page is for.
        if self.has_key() || self.page.ways.is_empty() {
            line.with_fill(TEXT.on(Paper::Field)).with_sign(signs::PROMPT)
        } else {
            line
        }
    }

    fn keys(&self, width: usize) -> Line {
        let leave = if self.page.has_a_page_before { "back" } else { "quit" };
        let mut line = if self.has_key() {
            choices::keys_of(&[("enter", "use this key"), ("esc", "drop it")], width)
        } else if self.may_copy() {
            choices::keys_of(&[("c", "copy the address"), ("esc", leave)], width)
        } else if self.page.ways.is_empty() {
            choices::keys_of(&[("esc", leave)], width)
        } else if self.marked.is_none() {
            let numbers = match self.page.ways.len() {
                1 => "1".to_owned(),
                count @ ..TENTH => format!("1 to {count}"),
                _ => "1 to 9, 0".to_owned(),
            };
            // The arrows mark a row, and so far none is marked.
            choices::keys_of(&[(&numbers, "choose"), ("esc", leave)], width)
        } else {
            choices::keys("choose", leave, true, width)
        };
        let reader = format!("Screen reader{GAP}blinkcode --plain");
        if !self.page.has_a_page_before && line.width() + reader.len() + 2 * GAP.len() <= width {
            line.push(&" ".repeat(width - line.width() - reader.len()), TEXT);
            line.push(&reader, SOFT);
        }
        line
    }

    // ---- In words, for a screen reader ----

    /// The whole page, said once.
    pub fn words(&self) -> String {
        let page = &self.page;
        let mut out: Vec<String> = page.trouble.iter().map(|text| text::spoken(text)).collect();
        if !page.has_a_page_before {
            out.push(format!("{}.", start::WHAT_IT_IS));
        }
        out.push(text::spoken(&page.question));
        for (at, Way { name, about }) in page.ways.iter().enumerate() {
            let about = if about.is_empty() { String::new() } else { format!(": {}", text::exact(about)) };
            out.push(format!("{}. {}{about}", at + 1, text::exact(name)));
        }
        out.extend(
            page.key.iter().map(|key| if key.said.is_empty() { &key.hint } else { &key.said }.clone()),
        );
        out.extend(page.hints.iter().map(|hint| text::spoken(hint)));
        if let Some(address) = &page.address {
            out.extend([address.clone(), "C copies the address.".into()]);
        }
        let leaves = if page.has_a_page_before { "Esc goes back." } else { "Esc leaves." };
        out.push(match page.ways.len() {
            0 => leaves.to_owned(),
            1 if !page.starts_unmarked => format!("Enter takes it. {leaves}"),
            count @ ..=TENTH => format!("Type a number from 1 to {count}. {leaves}"),
            _ => format!("Type a number from 1 to 9, or 0 for the tenth. {leaves}"),
        });
        out.join("\n")
    }

    /// Said when somebody begins to type a key.
    pub const TYPING: &str = "What you type is not shown. Enter takes it as your key, esc drops it.";
}

impl Dense {
    const NONE: Self = Self { head: None, has_air: false, has_abouts: false };
}

/// For a key of somebody whose keys we don't know.
fn is_long_enough(text: &str) -> bool {
    text.len() >= SHORTEST_KEY && !text.contains(char::is_whitespace)
}

/// An address that is too long for one row goes on in the next where a new part of it begins.
fn address_rows(address: &str, width: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    for (at, part) in address.split('&').enumerate() {
        let part = if at == 0 { part.to_owned() } else { format!("&{part}") };
        match rows.last_mut() {
            Some(row) if row.is_empty() || text::width(row) + text::width(&part) <= width => {
                row.push_str(&part);
            }
            _ => rows.push(part),
        }
    }
    rows
}

fn wrapped(line: &Line, width: usize) -> Vec<Line> {
    let mut out = Vec::new();
    wrap(line, width, &Line::default(), &Line::default(), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Abilities, Depth, Theme};

    fn page() -> Page {
        serde_json::from_str(include_str!("../tests/sessions/connect.json")).unwrap()
    }

    fn connect(page: Page) -> Connect {
        let mut connect = Connect::new("~/code/orders", Some("main"), false);
        connect.set(page);
        connect
    }

    fn drawn(connect: &Connect, cols: usize, rows: usize) -> Vec<String> {
        let mut screen = Screen::new(cols, rows);
        connect.draw(&mut screen);
        screen.text().lines().map(str::to_owned).collect()
    }

    fn typed(connect: &mut Connect, text: &str) {
        for (at, letter) in text.chars().enumerate() {
            assert_eq!(connect.input(Input::Key(Key::new(Code::Char(letter))), at as u64), None);
        }
    }

    /// So fast that a machine has typed it, as a paste comes in a terminal without marks for one.
    fn at_once(connect: &mut Connect, text: &str, now: u64) {
        for letter in text.chars() {
            let key = Key { burst: true, ..Key::new(Code::Char(letter)) };
            assert_eq!(connect.input(Input::Key(key), now), None);
        }
    }

    fn press(connect: &mut Connect, code: Code, now: u64) -> Option<Picked> {
        connect.input(Input::Key(code.into()), now)
    }

    /// The rows and columns of the look that was agreed on, counted from 1.
    #[test]
    fn everything_stands_where_it_was_drawn() {
        let rows = drawn(&connect(page()), 120, 36);
        for (row, col, words) in [
            (15, 20, "An AI agent that writes"),
            (16, 20, "~/code/orders   on main"),
            (18, 20, "How do you want to connect?"),
            (20, 26, "Sign in with Blink"),
            (20, 57, "One balance"),
            (22, 26, "Use my own API key"),
            (22, 57, "OpenAI"),
            (23, 26, "or paste a key right here"),
            (25, 26, "Run a model on this computer"),
            (35, 26, "↑↓ move"),
        ] {
            let found = rows[row - 1].find(words).map(|at| text::width(&rows[row - 1][..at]) + 1);
            assert_eq!(found, Some(col), "{words} in row {row}:\n{}", rows.join("\n"));
        }
        assert!(rows[35].is_empty());
    }

    /// 4P42: in the middle of a word it looks like two addresses.
    #[test]
    fn an_address_is_broken_only_where_a_part_of_it_begins() {
        let address = format!(
            "https://blink.new/auth/cli?port=33557&state={}&code_challenge={}",
            "s".repeat(32),
            "c".repeat(43)
        );
        let page = Page { address: Some(address.clone()), has_a_page_before: true, ..Page::default() };
        let whole = |cols| {
            let rows = drawn(&connect(page.clone()), cols, 36);
            let first = rows.iter().position(|row| row.contains("https://")).unwrap();
            let rows = rows[first..].iter().map(|row| row.trim().to_owned());
            rows.take_while(|row| !row.is_empty()).collect::<Vec<_>>()
        };
        let rows = whole(120);
        assert_eq!(rows.concat(), address);
        assert!(rows.len() == 2 && rows[1].starts_with("&code_challenge="), "{rows:?}");
        // Where not even a part fits, it is all there.
        assert_eq!(whole(40).concat(), address);
    }

    /// 4P42: where nothing is marked, nothing is there to move.
    #[test]
    fn the_keys_say_only_what_is_there() {
        let keys = |page| drawn(&connect(page), 120, 36)[34].clone();
        assert!(keys(page()).contains("move"));
        let unmarked = keys(Page { starts_unmarked: true, ..page() });
        assert!(unmarked.contains("1 to 3 choose") && !unmarked.contains("move"), "{unmarked}");
    }

    #[test]
    fn it_fits_every_window_and_shows_what_enter_takes() {
        let ways = (1..=14).map(|n| Way { name: format!("Provider {n}"), ..Way::default() }).collect();
        let long = Page { question: "Whose key is this?".into(), ways, ..Page::default() };
        for page in [page(), long, Page { ways: Vec::new(), ..page() }] {
            for (cols, rows) in (1..130).step_by(7).flat_map(|cols| (1..40).map(move |rows| (cols, rows))) {
                let mut connect = connect(page.clone());
                (0..page.ways.len()).for_each(|_| drop(press(&mut connect, Code::Down, 0)));
                let text = drawn(&connect, cols, rows).join("\n");
                let last = page.ways.last().map_or("", |way| &way.name);
                assert!(cols < 40 || rows < 4 || text.contains(last), "{cols}x{rows}:\n{text}");
            }
        }
    }

    #[test]
    fn a_number_alone_is_a_choice_and_begins_a_key_otherwise() {
        let mut one = connect(page());
        typed(&mut one, "2");
        assert_eq!(one.tick(5), None);
        assert_eq!(one.tick(20), Some(Picked::Way(1)));
        let mut one = connect(page());
        typed(&mut one, "2b");
        assert_eq!(one.tick(1_000), None);
        assert!(drawn(&one, 120, 36).iter().any(|row| row.contains("2 characters, not shown")));
        assert_eq!(one.click(0), None, "a click would throw the key away");
        assert_eq!(press(&mut one, Code::Enter, 2_000), Some(Picked::Key(Secret::new("2b"))));
        // Esc drops the key first, and only then goes back.
        typed(&mut one, "abc");
        assert_eq!(press(&mut one, Code::Escape, 0), None);
        assert_eq!(press(&mut one, Code::Escape, 0), Some(Picked::Back));
        // With ten answers the last one has the 0, and with fewer it begins a key.
        let ways = (1..=10).map(|n| Way { name: format!("Provider {n}"), ..Way::default() }).collect();
        let mut ten = connect(Page { ways, key: None, ..page() });
        assert!(drawn(&ten, 120, 36).iter().any(|row| row.contains("0") && row.contains("Provider 10")));
        assert_eq!(press(&mut ten, Code::Char('0'), 0), Some(Picked::Way(9)));
        let mut one = connect(page());
        typed(&mut one, "0123abcd");
        assert!(drawn(&one, 120, 36).iter().any(|row| row.contains("8 characters")));
        // A page without a place for a key takes a number at once.
        let mut one = connect(Page { key: None, ..page() });
        assert_eq!(press(&mut one, Code::Char('3'), 0), Some(Picked::Way(2)));
        assert_eq!(press(&mut one, Code::Char('9'), 0), None);
    }

    /// N6: a paste is seen at once, as dots, and Enter takes it. Pressed twice, it isn't for the next page.
    #[test]
    fn enter_behind_a_paste_is_not_for_the_next_page() {
        let mut one = connect(page());
        assert_eq!(one.input(Input::Paste("sk-old\n".into()), 10), None);
        assert_eq!(one.input(Input::Paste("sk-1234\n".into()), 20), None);
        let rows = drawn(&one, 120, 36);
        assert!(rows.iter().any(|row| row.contains("•••••••  7 characters")), "{}", rows.join("\n"));
        assert!(rows[34].contains("enter use this key"), "{}", rows[34]);
        assert_eq!(press(&mut one, Code::Enter, 100), Some(Picked::Key(Secret::new("sk-1234"))));
        one.set(Page { key: None, ..page() });
        assert_eq!(press(&mut one, Code::Enter, 200), None);
        assert_eq!(press(&mut one, Code::Enter, 1_300), Some(Picked::Way(0)));
    }

    /// A key can't be taken back from the wrong provider. Where nothing says whose it is, nothing is marked, and Enter
    /// says what to press.
    #[test]
    fn whose_key_it_is_nobody_says_by_accident() {
        let whose = || Page {
            key: None,
            starts_unmarked: true,
            in_short: "whose key is it?".into(),
            hints: vec!["It goes only to the one you choose.".into()],
            ..page()
        };
        let mut one = connect(whose());
        let before = drawn(&one, 120, 36);
        assert!(before[34].contains("1 to 3 choose") && !before[34].contains("enter"), "{}", before[34]);
        assert_eq!(press(&mut one, Code::Enter, 5_000), None);
        let after = drawn(&one, 120, 36);
        assert!(
            after.iter().any(|row| row.contains("Press 1, 2 or 3: whose key is it?")),
            "{}",
            after.join("\n")
        );
        let moved: Vec<_> = (0..36).filter(|row| before[*row] != after[*row]).collect();
        assert_eq!(moved.len(), 1, "no other row has changed: {moved:?}");
        // An arrow marks the first one, and then Enter counts.
        press(&mut one, Code::Down, 5_001);
        let rows = drawn(&one, 120, 36);
        assert!(
            rows[34].contains("enter choose") && !rows.join("").contains("Press 1"),
            "{}",
            rows.join("\n")
        );
        assert_eq!(press(&mut one, Code::Enter, 5_002), Some(Picked::Way(0)));
        one.set(whose());
        assert_eq!(press(&mut one, Code::Char('2'), 5_003), Some(Picked::Way(1)));
    }

    /// Where one is marked, no Enter of the paste takes it: not the line break behind it, not a held one, and none
    /// within a second, however many they are.
    #[test]
    fn a_quick_enter_takes_nothing_that_is_marked() {
        let mut one = connect(page());
        typed(&mut one, "sk-1234");
        assert!(press(&mut one, Code::Enter, 100).is_some());
        one.set(Page { key: None, ..page() });
        for now in [101, 300, 600, 1_099] {
            assert_eq!(press(&mut one, Code::Enter, now), None, "{now}");
        }
        let held = Key { repeat: true, ..Key::new(Code::Enter) };
        assert_eq!(one.input(Input::Key(held), 5_000), None);
        assert_eq!(press(&mut one, Code::Enter, 5_001), Some(Picked::Way(0)));
    }

    /// 3N2: a word did nothing, and nobody was told what does.
    #[test]
    fn a_word_that_means_nothing_is_answered_with_what_does() {
        let begins = ["sk-", "blnk_"].map(str::to_owned).to_vec();
        let key = KeyHere { below: Some(1), begins, ..KeyHere::default() };
        let mut one = connect(Page { key: Some(key), ..page() });
        let says = |one: &Connect| {
            drawn(one, 120, 36).iter().any(|row| row.contains("Choose 1, 2 or 3, or paste a key"))
        };
        typed(&mut one, "s");
        assert!(!says(&one), "a key can begin like that");
        typed(&mut one, "udo");
        assert!(says(&one));
        press(&mut one, Code::Down, 10);
        assert!(!says(&one), "they have found it");
        at_once(&mut one, "make me a page", 20);
        assert!(says(&one));
        one.input(Input::Paste("sk-1234".into()), 30);
        assert!(!says(&one) && one.has_key());
        // Where nothing can be chosen or pasted, there is nothing to say.
        let mut waits = connect(Page { key: None, ways: Vec::new(), ..page() });
        typed(&mut waits, "x");
        assert_eq!(waits.way_out(), None);
    }

    /// 2N7: `q` and `hello` became the dots of a key, and somebody who wanted to leave or to look around was asked to use it.
    #[test]
    fn a_letter_begins_a_key_only_where_a_known_one_begins_like_that() {
        let begins = ["sk-", "sk-ant-", "blnk_", "AIza"].map(str::to_owned).to_vec();
        let known = || {
            let key = KeyHere { below: Some(1), begins: begins.clone(), ..KeyHere::default() };
            connect(Page { key: Some(key), ..page() })
        };
        for word in ["q", "hello", "exit", "sudo", "s"] {
            let mut one = known();
            typed(&mut one, word);
            assert!(!one.has_key(), "{word}");
            assert_eq!(press(&mut one, Code::Enter, 100), Some(Picked::Way(0)), "{word}");
        }
        for key in ["sk-1234", "blnk_ak_1", "AIzaSy"] {
            let mut one = known();
            typed(&mut one, key);
            assert_eq!(press(&mut one, Code::Enter, 100), Some(Picked::Key(Secret::new(key))), "{key}");
        }
        let mut one = known();
        typed(&mut one, "ssk-1");
        assert_eq!(press(&mut one, Code::Enter, 100), Some(Picked::Key(Secret::new("sk-1"))));
        // A paste is one, whatever it begins with, and in a terminal without marks when it is as long as one.
        let mut one = known();
        one.input(Input::Paste("hello".into()), 0);
        assert!(one.has_key());
        let long = "0123abcdef.4567ghijkl";
        for (text, is_key) in
            [("hello", false), ("fix the tests in this folder", false), (long, true), ("sk-12", true)]
        {
            let (mut one, mut lines) = (known(), known());
            at_once(&mut one, text, 0);
            lines.input(Input::Burst(format!("{text}\n")), 0);
            assert_eq!((one.has_key(), lines.has_key()), (is_key, is_key), "{text}");
            if is_key {
                assert_eq!(press(&mut one, Code::Enter, 100), Some(Picked::Key(Secret::new(text))));
            }
        }
        // Its first digit can arrive by itself.
        let mut one = known();
        typed(&mut one, "1");
        at_once(&mut one, long, 0);
        assert_eq!(press(&mut one, Code::Enter, 100), Some(Picked::Key(Secret::new(format!("1{long}")))));
        // What was typed long before doesn't belong to it.
        for before in ["s", "hello"] {
            let mut one = known();
            typed(&mut one, before);
            at_once(&mut one, before, 10);
            at_once(&mut one, "sk-1234", 5_000);
            assert_eq!(
                press(&mut one, Code::Enter, 6_000),
                Some(Picked::Key(Secret::new("sk-1234"))),
                "{before}"
            );
        }
    }

    /// 2N3: an address over two rows was two halves for a terminal, and nobody could click or copy it.
    #[test]
    fn an_address_is_one_link_and_can_be_copied() {
        let address = format!("https://example.com/auth/cli?state={}", "x1y2z3".repeat(20));
        let hint = "or paste a Blink key".to_owned();
        let waits = Page {
            ways: Vec::new(),
            key: Some(KeyHere { hint, ..KeyHere::default() }),
            address: Some(address.clone()),
            ..page()
        };
        let mut one = connect(waits);
        let mut screen = Screen::new(80, 24);
        one.draw(&mut screen);
        let mut out = Vec::new();
        screen.flush(
            &Theme::new(Depth::True, None),
            Abilities { whole_frames: false, links: true },
            &mut out,
        );
        let out = String::from_utf8(out).unwrap();
        let links: Vec<_> = out.split("\x1b]8;").skip(1).filter(|link| !link.starts_with(';')).collect();
        assert!(!links.is_empty(), "{out:?}");
        // The same id on each row tells the terminal that it is one.
        assert!(links.iter().all(|link| link.starts_with(&format!("id=b1;{address}\x1b\\"))), "{out:?}");
        assert!(drawn(&one, 80, 24)[22].contains("c copy the address"));

        typed(&mut one, "c");
        assert_eq!((one.has_key(), one.take_copy()), (false, Some(address)));
        assert_eq!(one.take_copy(), None, "once for each time");
        one.copied(&Copied::Yes);
        assert!(drawn(&one, 80, 24).iter().any(|row| row.contains("Copied the address")));
        // A paste that begins with it is a paste, and behind the first letter of a key it is one more letter.
        one.input(Input::Paste("cabc".into()), 0);
        typed(&mut one, "c");
        assert!(drawn(&one, 80, 24).iter().any(|row| row.contains("5 characters")));
        assert_eq!(one.take_copy(), None);
    }

    #[test]
    fn a_key_is_nowhere_to_be_read() {
        let mut one = connect(page());
        typed(&mut one, "sk-live-4eC39HqLyjWDarjtT1zdp7dc");
        let all = format!("{one:?}{}{}", one.words(), drawn(&one, 120, 36).join("\n"));
        assert!(!all.contains("sk-live") && !all.contains("4eC39"), "{all}");
    }

    /// 80 columns are the usual window.
    #[test]
    fn what_it_is_stands_there_whole_in_80_columns() {
        for rows in [24, 40] {
            let shown = drawn(&connect(page()), 80, rows).join("\n");
            assert!(shown.contains(start::WHAT_IT_IS), "{shown}");
        }
    }

    #[test]
    fn code_in_a_setup_error_is_readable_on_screen_and_in_words() {
        let trouble = Some("Start `ollama serve`. Set `baseUrl` under `providers`.".to_owned());
        let shown = connect(Page { trouble, ..page() });
        for words in [drawn(&shown, 100, 36).join("\n"), shown.words()] {
            assert!(words.contains("Start ollama serve. Set baseUrl under providers."), "{words}");
        }
    }

    #[test]
    fn in_words_it_says_everything() {
        let words = connect(Page { trouble: Some("That key was refused.".into()), ..page() }).words();
        assert_eq!(
            words,
            "That key was refused.\nAn AI agent that writes and runs code in this folder.\nHow do you want to connect?\n\
             1. Sign in with Blink: One balance for every model, on a paid plan\n\
             2. Use my own API key: OpenAI, Anthropic, OpenRouter and others\n\
             3. Run a model on this computer: Start one: ollama run qwen3.5\n\
             or paste a key right here. It shows as dots.\n\
             Type a number from 1 to 3. Esc leaves."
        );
    }
}
