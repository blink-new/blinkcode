//! A list to pick one thing from, for a panel of its own: sessions, prompts, services. Letters narrow
//! it down, and what comes later doesn't move the mark.

use crate::{
    areas::{Area, Hit},
    field::Field,
    fuzzy,
    input::{Code, Key},
    look::signs,
    question::Panel,
    style::{GOOD, SOFT, TEXT},
    text::{self, Line},
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// The heading it stands under. Entries of one group come one after the other.
    pub group: String,
    pub label: String,
    /// In a second, quiet column.
    pub detail: String,
    /// What comes back when it is taken. No two are the same.
    pub value: String,
    /// It is what is in use now.
    pub is_marked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    Take(String),
    Leave,
}

#[derive(Debug, Default)]
pub struct Pick {
    entries: Vec<Entry>,
    /// Those that fit what was typed, as places in `entries`.
    shown: Vec<usize>,
    filter: Field,
    /// The value under the mark. It stays there while others come and go.
    at: Option<String>,
    /// More are on their way.
    pub is_waiting: bool,
}

impl Pick {
    /// All there are now. The mark begins on what is in use.
    pub fn set(&mut self, entries: Vec<Entry>) {
        self.entries = entries;
        let in_use = || self.entries.iter().find(|entry| entry.is_marked).map(|entry| entry.value.clone());
        if self.at.is_none() {
            self.at = in_use();
        }
        self.narrow();
    }

    /// What was typed. Whoever has more than is in the list can look for it.
    pub fn filter(&self) -> &str {
        self.filter.text()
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
            self.at = self.shown.first().map(|at| self.entries[*at].value.clone());
        }
    }

    /// Where the mark is among those that are shown.
    fn place(&self) -> Option<usize> {
        let value = self.at.as_ref()?;
        self.shown.iter().position(|at| self.entries[*at].value == *value)
    }

    fn step(&mut self, by: isize) {
        let at = self.place().unwrap_or(0).saturating_add_signed(by).min(self.shown.len().saturating_sub(1));
        self.at = self.shown.get(at).map(|at| self.entries[*at].value.clone());
    }

    pub fn key(&mut self, key: Key) -> Option<Picked> {
        match key.code {
            Code::Up => self.step(-1),
            Code::Down => self.step(1),
            Code::Char('p') if key.ctrl => self.step(-1),
            Code::Char('n') if key.ctrl => self.step(1),
            Code::PageUp => self.step(-10),
            Code::PageDown => self.step(10),
            Code::Enter => return self.at.clone().filter(|_| self.place().is_some()).map(Picked::Take),
            // First what was typed goes, then the list.
            Code::Escape if self.filter.is_empty() => return Some(Picked::Leave),
            Code::Escape => {
                self.filter = Field::default();
                self.narrow();
            }
            _ => {
                if self.filter.key(key) {
                    self.at = None;
                    self.narrow();
                }
            }
        }
        None
    }

    pub fn paste(&mut self, pasted: &str) {
        self.filter.paste(pasted);
        self.at = None;
        self.narrow();
    }

    /// The row that was clicked, counted as in [`Hit::Item`].
    pub fn click(&self, at: usize) -> Option<Picked> {
        self.shown.get(at).map(|at| Picked::Take(self.entries[*at].value.clone()))
    }

    pub fn rows(&self, width: usize, height: usize) -> Panel {
        let mut body: Vec<(Line, Option<usize>)> = Vec::new();
        let widest = self.shown.iter().map(|at| text::width(&self.entries[*at].label)).max().unwrap_or(0);
        let widest = widest.min(width * 3 / 5);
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
            let room = if entry.detail.is_empty() { width } else { widest };
            let mut line = Line::new(&text::shorten(&label, room), style);
            if entry.is_marked {
                line.push(&format!(" {}", signs::DONE.0), signs::DONE.1);
            }
            if !entry.detail.is_empty() {
                line.push(&" ".repeat((widest + 4).saturating_sub(line.width())), TEXT);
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
        let (line, cursor) = self.filter.row(width, "Type to filter   ↑↓ move   enter take   esc back");
        panel.cursor = Some((cursor, panel.rows.len()));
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
}
