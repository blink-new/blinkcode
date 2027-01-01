//! A list to pick one thing from, or several: sessions, prompts, services, the models of a server. Letters
//! narrow it down, and what comes later doesn't move the mark.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::{
    areas::{Area, Hit},
    choices,
    field::Field,
    fuzzy,
    input::{Code, Key},
    look::signs::{self, GAP},
    question::Panel,
    style::{ACCENT, SOFT, TEXT},
    text::{self, Line},
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// The heading it stands under. Entries of one group come one after the other.
    pub group: String,
    pub label: String,
    /// In a second, quiet column.
    pub detail: String,
    /// What comes back when it is taken. No two are the same.
    pub value: String,
    /// It is what is in use now. Where several can be taken, it begins ticked.
    pub is_marked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    Take(String),
    /// All that are ticked, in the order of the list, or the one under the mark.
    Several(Vec<String>),
    /// None of the list, with those that are ticked and what was typed to look for it.
    Other {
        ticked: Vec<String>,
        typed: String,
    },
    Leave,
}

/// Where the mark is. It stays there while others come and go.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum At {
    #[default]
    Nowhere,
    Value(String),
    Other,
}

const FILTER: &str = "Filter  ";
/// So much room at least for what is typed there.
const TYPED: usize = 16;
/// More than this nobody wants to hear one by one.
const MOST_SAID: usize = 30;

#[derive(Debug, Default)]
pub struct Pick {
    entries: Vec<Entry>,
    /// Those that fit what was typed, as places in `entries`.
    shown: Vec<usize>,
    filter: Field,
    at: At,
    /// More are on their way.
    pub is_waiting: bool,
    /// Space ticks, and Enter takes all that are ticked.
    takes_several: bool,
    /// The last row, for what isn't in the list. No letters hide it.
    other: Option<String>,
    ticked: BTreeSet<String>,
}

impl Pick {
    pub fn new(takes_several: bool, other: Option<String>) -> Self {
        Self { takes_several, other, ..Self::default() }
    }

    /// All there are now. The mark begins on what is in use.
    pub fn set(&mut self, entries: Vec<Entry>) {
        self.entries = entries;
        let mut in_use = self.entries.iter().filter(|entry| entry.is_marked).map(|entry| entry.value.clone());
        if self.at == At::Nowhere {
            if self.takes_several {
                self.ticked = in_use.collect();
            } else if let Some(value) = in_use.next() {
                self.at = At::Value(value);
            }
        }
        self.narrow();
    }

    fn narrow(&mut self) {
        let query = self.filter.text().trim();
        let texts: Vec<String> =
            self.entries.iter().map(|entry| format!("{} {}", entry.label, entry.detail)).collect();
        let order = fuzzy::best(query, texts.iter().map(String::as_str), texts.len(), || false);
        self.shown =
            if query.is_empty() { (0..self.entries.len()).collect() } else { order.unwrap_or_default() };
        // Under their headings, in the order in which a group fits best.
        let groups: Vec<&str> = self.shown.iter().map(|at| self.entries[*at].group.as_str()).collect();
        let first = |group: &str| groups.iter().position(|other| *other == group);
        let mut shown = self.shown.clone();
        shown.sort_by_key(|at| first(&self.entries[*at].group));
        self.shown = shown;
        if self.place().is_none() {
            self.at = self.at_place(0);
        }
    }

    /// Where the mark is among those that are shown. The row for another one comes behind them.
    fn place(&self) -> Option<usize> {
        match &self.at {
            At::Nowhere => None,
            At::Value(value) => self.shown.iter().position(|at| self.entries[*at].value == *value),
            At::Other => self.other.is_some().then_some(self.shown.len()),
        }
    }

    fn at_place(&self, place: usize) -> At {
        match self.shown.get(place) {
            Some(at) => At::Value(self.entries[*at].value.clone()),
            None if self.other.is_some() => At::Other,
            None => At::Nowhere,
        }
    }

    pub fn step(&mut self, by: isize) {
        let last = (self.shown.len() + usize::from(self.other.is_some())).saturating_sub(1);
        self.at = self.at_place(self.place().unwrap_or(0).saturating_add_signed(by).min(last));
    }

    fn tick(&mut self, value: String) {
        if !self.ticked.remove(&value) {
            self.ticked.insert(value);
        }
    }

    /// All that are shown, and when they are ticked already, none of them.
    fn tick_all(&mut self) {
        let shown: Vec<String> = self.shown.iter().map(|at| self.entries[*at].value.clone()).collect();
        if shown.iter().all(|value| self.ticked.contains(value)) {
            self.ticked.retain(|value| !shown.contains(value));
        } else {
            self.ticked.extend(shown);
        }
    }

    /// Those that are ticked, also where the letters hide them.
    fn ticked(&self) -> Vec<String> {
        let values = self.entries.iter().map(|entry| &entry.value);
        values.filter(|value| self.ticked.contains(*value)).cloned().collect()
    }

    fn take(&self) -> Option<Picked> {
        self.place()?;
        let ticked = self.ticked();
        match &self.at {
            At::Nowhere => None,
            At::Other => Some(Picked::Other { ticked, typed: self.filter.text().trim().to_owned() }),
            At::Value(value) if !self.takes_several => Some(Picked::Take(value.clone())),
            At::Value(value) if ticked.is_empty() => Some(Picked::Several(vec![value.clone()])),
            At::Value(_) => Some(Picked::Several(ticked)),
        }
    }

    pub fn key(&mut self, key: Key) -> Option<Picked> {
        match key.code {
            Code::Up => self.step(-1),
            Code::Down => self.step(1),
            Code::Char('p') if key.ctrl => self.step(-1),
            Code::Char('n') if key.ctrl => self.step(1),
            Code::PageUp => self.step(-10),
            Code::PageDown => self.step(10),
            Code::Enter => return self.take(),
            // No name of a model has a space in it.
            Code::Char(' ') if self.takes_several => {
                if let (Some(_), At::Value(value)) = (self.place(), self.at.clone()) {
                    self.tick(value);
                }
            }
            Code::Char('a') if self.takes_several && key.ctrl => self.tick_all(),
            // First what was typed goes, then the list.
            Code::Escape if self.filter.is_empty() => return Some(Picked::Leave),
            Code::Escape => {
                self.filter = Field::default();
                self.narrow();
            }
            _ => {
                if self.filter.key(key) {
                    self.at = At::Nowhere;
                    self.narrow();
                }
            }
        }
        None
    }

    pub fn paste(&mut self, pasted: &str) {
        self.filter.paste(pasted);
        self.at = At::Nowhere;
        self.narrow();
    }

    /// The row that was clicked, counted as in [`Hit::Item`].
    pub fn click(&mut self, at: usize) -> Option<Picked> {
        self.at = self.at_place(at);
        if let (true, At::Value(value)) = (self.takes_several, self.at.clone()) {
            self.tick(value);
            return None;
        }
        self.take()
    }

    /// What to press, where they stand in a row of their own.
    pub fn keys(&self, esc: &str, width: usize) -> Line {
        let count = self.ticked().len();
        let takes = match (&self.at, count) {
            (At::Other, _) | (_, 0) => "take".to_owned(),
            _ => format!("use {count}"),
        };
        // In a narrow window the first ones go first, and nobody guesses the space.
        let all = [("ctrl+a", "all"), ("space", "choose"), ("enter", takes.as_str()), ("esc", esc)];
        choices::keys_of(if self.takes_several { &all } else { &all[2..] }, width)
    }

    /// For a screen reader: what there is, each with its number.
    pub fn words(&self) -> String {
        let count = self.entries.len();
        let mut out = Vec::new();
        if count > MOST_SAID {
            out.push(format!("There are {count}. Type a part of a name to hear those that fit."));
        } else {
            out.extend((0..count).map(|at| self.said(at)));
        }
        out.extend(self.other.iter().map(|other| format!("{}. {}", count + 1, text::exact(other))));
        out.push(if self.takes_several {
            "Type a number or a name, several with commas between them, or all. Enter takes them.".into()
        } else {
            "Type a number or a name. Enter takes it.".into()
        });
        out.join("\n")
    }

    fn said(&self, at: usize) -> String {
        let Entry { label, detail, is_marked, .. } = &self.entries[at];
        let detail = if detail.is_empty() { String::new() } else { format!(", {}", text::exact(detail)) };
        let in_use = if *is_marked { ", chosen now" } else { "" };
        format!("{}. {}{detail}{in_use}", at + 1, text::exact(label))
    }

    /// What was meant with an answer in words, or what to say to it.
    pub fn answer(&self, typed: &str) -> Result<Picked, String> {
        let values = |at: usize| self.entries[at].value.clone();
        if self.takes_several && typed.trim().eq_ignore_ascii_case("all") {
            return Ok(Picked::Several((0..self.entries.len()).map(values).collect()));
        }
        let (mut ticked, mut is_other) = (Vec::new(), false);
        for part in typed.split(',').map(str::trim).filter(|part| !part.is_empty()) {
            let named = self.entries.iter().position(|entry| entry.value == part || entry.label == part);
            let numbered = || part.parse::<usize>().ok()?.checked_sub(1);
            match named.or_else(numbered) {
                Some(at) if at < self.entries.len() => ticked.push(values(at)),
                Some(at) if at == self.entries.len() && self.other.is_some() => is_other = true,
                _ => return Err(self.that_fit(part)),
            }
        }
        match (ticked.len(), self.takes_several) {
            _ if is_other => Ok(Picked::Other { ticked, typed: String::new() }),
            (0, _) => Err("Type a number or a name first.".into()),
            (1, false) => Ok(Picked::Take(ticked.remove(0))),
            (_, false) => Err("Only one can be taken.".into()),
            _ => Ok(Picked::Several(ticked)),
        }
    }

    fn that_fit(&self, part: &str) -> String {
        let small = part.to_lowercase();
        let fits = |at: &usize| self.entries[*at].label.to_lowercase().contains(&small);
        let all: Vec<usize> = (0..self.entries.len()).filter(fits).collect();
        if all.is_empty() {
            return format!("Nothing fits {}.", text::exact(part));
        }
        let mut out: Vec<String> = all.iter().take(MOST_SAID).map(|at| self.said(*at)).collect();
        if all.len() > MOST_SAID {
            out.push(format!("And {} more. Type more of the name.", all.len() - MOST_SAID));
        }
        out.join("\n")
    }

    /// `3 of 41`, as not all of a long list can be seen.
    fn where_it_is(&self, marked: Option<usize>) -> Option<String> {
        let all = self.shown.len();
        Some(match marked.filter(|place| *place < all) {
            Some(place) => format!("{} of {all}", place + 1),
            None if all > 0 => format!("{all} in all"),
            None => return None,
        })
    }

    fn how_many_chosen(&self) -> Option<String> {
        let count = self.ticked().len();
        (count > 0).then(|| format!("{count} chosen"))
    }

    pub fn rows(&self, width: usize, height: usize) -> Panel {
        let mut body: Vec<(Line, Option<usize>)> = Vec::new();
        let widest = self.shown.iter().map(|at| text::width(&self.entries[*at].label)).max().unwrap_or(0);
        let widest = widest.min(width * 3 / 5);
        // The sign that says whether it is ticked.
        let tick = if self.takes_several { 2 } else { 0 };
        let marked = self.place();
        let mut group = "";
        for (place, at) in self.shown.iter().enumerate() {
            let entry = &self.entries[*at];
            if entry.group != group {
                if !body.is_empty() {
                    body.push((Line::default(), None));
                }
                body.push((Line::new(&text::shorten(&text::exact(&entry.group), width), SOFT), None));
                group = &entry.group;
            }
            let style = if marked == Some(place) { TEXT.bold() } else { TEXT };
            let label = text::exact(&entry.label).replace('\n', " ");
            let room = if entry.detail.is_empty() { width.saturating_sub(tick) } else { widest };
            let mut line = Line::default();
            if self.takes_several {
                let is_ticked = self.ticked.contains(&entry.value);
                let (sign, style) = if is_ticked { signs::DONE } else { signs::TO_DO };
                line.push(&text::shorten(&format!("{sign} "), width), style);
            }
            line.push(&text::shorten(&label, room), style);
            if entry.is_marked && !self.takes_several {
                line.push(&format!(" {}", signs::DONE.0), signs::DONE.1);
            }
            if !entry.detail.is_empty() {
                line.push(&" ".repeat((tick + widest + 4).saturating_sub(line.width())), TEXT);
                let detail = text::exact(&entry.detail).replace('\n', " ");
                line.push(&text::shorten(&detail, width.saturating_sub(line.width())), SOFT);
            }
            body.push((line, Some(place)));
        }
        if self.is_waiting {
            body.push((Line::new("Looking …", SOFT), None));
        } else if self.shown.is_empty() {
            body.push((Line::new("Nothing fits", SOFT), None));
        }
        if let Some(other) = &self.other {
            let place = self.shown.len();
            let style = if marked == Some(place) { TEXT.bold() } else { TEXT };
            body.extend([
                (Line::default(), None),
                (Line::new(&text::shorten(&text::exact(other), width), style), Some(place)),
            ]);
        }

        let room = height.saturating_sub(2).max(1);
        let mark = body.iter().position(|(_, place)| place.is_some() && *place == marked).unwrap_or(0);
        // What comes next can be seen in both directions, and the first heading with the first row.
        let skipped = mark.saturating_sub(room / 2).min(body.len().saturating_sub(room));
        let mut panel = Panel::default();
        for (line, place) in body.into_iter().skip(skipped).take(room) {
            if let Some(place) = place {
                panel.areas.push(Area::new(panel.rows.len(), 0..width, Hit::Item(place)));
            }
            if place.is_some() && place == marked {
                panel.mark = Some(panel.rows.len());
            }
            panel.rows.push(line);
        }
        panel.rows.push(Line::default());
        let mut line = Line::new(&text::shorten(FILTER, width), ACCENT.bold());
        let left = line.width();
        // What was typed needs some room as well, so in a narrow window the first of the two goes.
        let words =
            [self.where_it_is(marked), self.how_many_chosen()].into_iter().flatten().collect::<Vec<_>>();
        let whole = words.join(GAP);
        let end = if left + TYPED + text::width(&whole) <= width {
            whole
        } else {
            words.last().cloned().unwrap_or_default()
        };
        let taken = if end.is_empty() { 0 } else { text::width(&end) + 2 };
        let (typed, cursor) = self.filter.row(width.saturating_sub(left + taken), "type to search");
        line.push_line(&typed);
        if !end.is_empty() && line.width() + text::width(&end) < width {
            line.push(&" ".repeat(width - line.width() - text::width(&end)), TEXT);
            line.push(&end, SOFT);
        }
        panel.cursor = Some(((left + cursor).min(width.saturating_sub(1)), panel.rows.len()));
        panel.rows.push(line);
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(group: &str, label: &str, detail: &str) -> Entry {
        let value = label.to_lowercase();
        Entry { group: group.into(), label: label.into(), detail: detail.into(), value, is_marked: false }
    }

    fn pick() -> Pick {
        let mut pick = Pick::default();
        pick.set(vec![
            entry("Yours", "Anthropic", "a key"),
            Entry { is_marked: true, ..entry("Yours", "OpenAI", "a key") },
            entry("Others", "Mistral", "Paris"),
            entry("Others", "Together", "open models"),
        ]);
        pick
    }

    fn typed(pick: &mut Pick, text: &str) {
        text.chars().for_each(|letter| assert_eq!(pick.key(Key::new(Code::Char(letter))), None));
    }

    fn text(panel: &Panel) -> Vec<&str> {
        panel.rows.iter().map(|row| row.text.trim_end()).collect()
    }

    /// At 80x24 only some rows of a long list can be seen.
    #[test]
    fn a_long_list_says_how_many_there_are_and_where_one_is() {
        let mut pick = Pick { takes_several: true, ..Pick::default() };
        pick.set((0..41).map(|at| entry("", &format!("Model {at}"), "")).collect());
        let last = |pick: &Pick, width| text(&pick.rows(width, 8)).last().unwrap().trim().to_owned();
        assert!(last(&pick, 60).ends_with("  1 of 41"), "{}", last(&pick, 60));
        for (key, place) in [(Code::PageDown, 11), (Code::PageDown, 21), (Code::PageUp, 11), (Code::Down, 12)]
        {
            assert_eq!(pick.key(Key::new(key)), None);
            assert!(last(&pick, 60).ends_with(&format!("  {place} of 41")), "{key:?}: {}", last(&pick, 60));
        }
        assert_eq!(pick.key(Key::new(Code::Char(' '))), None);
        assert!(last(&pick, 60).ends_with("  12 of 41   1 chosen"), "{}", last(&pick, 60));
        // In a narrow window there is room for one of the two beside what is typed.
        assert!(last(&pick, 40).ends_with("  1 chosen") && !last(&pick, 40).contains("41"));
        typed(&mut pick, "4");
        assert!(last(&pick, 60).contains(" of 5   "), "{}", last(&pick, 60));
    }

    #[test]
    fn letters_narrow_it_down_under_its_headings() {
        let mut pick = pick();
        assert!(text(&pick.rows(60, 20))[2].starts_with("OpenAI ✓"));
        assert_eq!(pick.key(Key::new(Code::Enter)), Some(Picked::Take("openai".into())), "what is in use");
        typed(&mut pick, "open");
        let panel = pick.rows(60, 20);
        assert_eq!(
            text(&panel)[..5],
            ["Yours", "OpenAI ✓    a key", "", "Others", "Together    open models"]
        );
        assert_eq!(pick.key(Key::new(Code::Down)), None);
        assert_eq!(pick.key(Key::new(Code::Enter)), Some(Picked::Take("together".into())));
        typed(&mut pick, "zzz");
        assert_eq!(text(&pick.rows(60, 20))[0], "Nothing fits");
        assert_eq!(pick.key(Key::new(Code::Enter)), None);
        assert_eq!(pick.key(Key::new(Code::Escape)), None, "first the letters go");
        assert_eq!(pick.key(Key::new(Code::Escape)), Some(Picked::Leave));
    }

    /// TUI-322: others come and go, and the mark stays on what it was on.
    #[test]
    fn what_comes_later_does_not_move_the_mark() {
        let mut pick = pick();
        pick.key(Key::new(Code::Down));
        let mut more = vec![entry("New", "First", "")];
        more.extend(pick.entries.clone());
        pick.set(more);
        assert_eq!(pick.key(Key::new(Code::Enter)), Some(Picked::Take("mistral".into())));
        pick.set(vec![entry("New", "Only", "")]);
        assert_eq!(pick.key(Key::new(Code::Enter)), Some(Picked::Take("only".into())));
    }

    #[test]
    fn a_long_list_fits_any_window_and_a_click_finds_its_row() {
        let mut pick = Pick::default();
        pick.set(
            (0..300).map(|n| entry(&format!("Group {}", n / 7), &format!("Entry {n}"), "detail")).collect(),
        );
        for (width, height) in [(80, 20), (30, 6), (12, 3)] {
            for _ in 0..300 {
                let panel = pick.rows(width, height);
                assert!(panel.rows.len() <= height && panel.rows.iter().all(|row| row.width() <= width));
                let mark = panel.mark.unwrap();
                let area = panel.areas.iter().find(|area| area.row == mark).unwrap();
                let Hit::Item(at) = area.hit else { panic!("{area:?}") };
                assert_eq!(pick.click(at), pick.key(Key::new(Code::Enter)));
                pick.key(Key::new(Code::Down));
            }
            (0..40).for_each(|_| drop(pick.key(Key::new(Code::PageUp))));
        }
    }

    const FOOT: &str = "Filter  type to search                              1 chosen";

    fn several() -> Pick {
        let mut pick = Pick::new(true, Some("Another one".into()));
        pick.set(vec![entry("", "Large", "200k"), entry("", "Small", "32k"), entry("", "Tiny", "")]);
        pick
    }

    fn ctrl(letter: char) -> Key {
        Key { ctrl: true, ..Key::new(Code::Char(letter)) }
    }

    fn values(all: &[&str]) -> Vec<String> {
        all.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn space_ticks_and_enter_takes_all_of_them() {
        let mut pick = several();
        assert_eq!(
            pick.key(Key::new(Code::Enter)),
            Some(Picked::Several(values(&["large"]))),
            "under the mark"
        );
        pick.key(Key::new(Code::Down));
        typed(&mut pick, " ");
        pick.key(Key::new(Code::Up));
        assert_eq!(
            pick.key(Key::new(Code::Enter)),
            Some(Picked::Several(values(&["small"]))),
            "the ticked one"
        );
        let rows = pick.rows(60, 20);
        assert_eq!(text(&rows), ["○ Large    200k", "✓ Small    32k", "○ Tiny", "", "Another one", "", FOOT]);
        assert_eq!(pick.keys("back", 60).text, "ctrl+a all    space choose    enter use 1    esc back");
        assert_eq!(pick.keys("back", 50).text, "space choose    enter use 1    esc back");
        // Those that the letters show, and no other one.
        typed(&mut pick, "l");
        pick.key(ctrl('a'));
        assert_eq!(pick.ticked(), values(&["large", "small"]));
        pick.key(ctrl('a'));
        assert_eq!(pick.ticked(), values(&[]));
        assert_eq!(pick.click(0), None);
        assert_eq!(pick.ticked().len(), 1, "a click ticks");
    }

    #[test]
    fn the_last_row_is_for_what_is_not_in_the_list() {
        let mut pick = several();
        typed(&mut pick, " qwen9");
        assert!(text(&pick.rows(60, 20)).starts_with(&["Nothing fits", "", "Another one", ""]));
        assert!(text(&pick.rows(60, 20))[4].starts_with("Filter  qwen9  "));
        typed(&mut pick, " ");
        let other = Picked::Other { ticked: values(&["large"]), typed: "qwen9".into() };
        assert_eq!(pick.key(Key::new(Code::Enter)), Some(other.clone()));
        assert_eq!(pick.click(0), Some(other));
    }

    #[test]
    fn what_was_chosen_before_begins_ticked() {
        let mut pick = Pick::new(true, None);
        pick.set(vec![entry("", "Large", ""), Entry { is_marked: true, ..entry("", "Small", "") }]);
        assert_eq!(pick.key(Key::new(Code::Enter)), Some(Picked::Several(values(&["small"]))));
        typed(&mut pick, " ");
        pick.set(pick.entries.clone());
        assert_eq!(pick.ticked(), values(&["large", "small"]), "only the first time");
    }
}
