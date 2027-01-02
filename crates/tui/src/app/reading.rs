//! Reading: the keyboard moves through the conversation instead of the prompt.

use super::{reading_page::foot_of_search, *};
use crate::{composer::Composer, find::Find, look::frame, search, transcript::Direction};

/// Time a search may take from one frame. A key waits no longer than that.
const SLICE_MS: u128 = 8;

#[derive(Debug, Default)]
pub struct Reading {
    /// The item that is marked.
    pub item: usize,
    /// The search box, and whether it has the keyboard.
    pub query: Composer,
    pub is_typing: bool,
    /// What is searched for, folded.
    pub wanted: String,
    /// Items that hold it, newest first, with how often. And which of all places is shown.
    hits: Vec<(usize, usize)>,
    hit: usize,
    /// The item and its row where that place is.
    pub place: Option<(usize, usize)>,
    /// Items below this one are still to be searched.
    left: usize,
    /// The same for the letters before, when all was searched for them: the newest last. Only these can have more.
    among: Option<Vec<usize>>,
    /// How many items there were when that search began, and what the view showed of them.
    searched: (usize, View),
}

impl Reading {
    /// All places that were found so far.
    fn count(&self) -> usize {
        self.hits.iter().map(|(_, count)| count).sum()
    }

    /// The item with the place that is shown, and which of its places it is. They are counted from the end of
    /// the conversation, so the last one of an item comes first.
    fn shown(&self) -> Option<(usize, usize)> {
        let mut before = 0;
        self.hits.iter().find_map(|(item, count)| {
            let at = self.hit - before;
            before += count;
            (at < *count).then(|| (*item, count - 1 - at))
        })
    }
}

impl App {
    pub(super) fn start_reading(&mut self) {
        let Some(item) = self.transcript.step(None, Direction::Up) else {
            return self.say("There is nothing to read yet");
        };
        self.reading = Some(Reading { item, ..Reading::default() });
    }

    /// Back to the prompt, with everything as it was.
    pub(super) fn stop_reading(&mut self) {
        self.reading = None;
        self.transcript.close_peeked();
    }

    /// `/search`: the line to search the conversation with is open, or the words are looked for already.
    pub(super) fn search_conversation(&mut self, words: &str) {
        self.start_reading();
        if let Some(reading) = &mut self.reading {
            reading.is_typing = words.is_empty();
            reading.query.type_text(words);
            self.look_for_query();
        }
    }

    pub(super) fn is_searching(&self) -> bool {
        self.reading.as_ref().is_some_and(|reading| reading.left > 0 && !reading.wanted.is_empty())
    }

    pub(super) fn reading_key(&mut self, key: Key) {
        let Some(reading) = &mut self.reading else { return };
        if reading.is_typing {
            return self.search_key(key);
        }
        let item = reading.item;
        match key.code {
            Code::Escape | Code::Char('q' | 'i') => {
                self.stop_reading();
                self.transcript.go_to_end();
            }
            Code::Char('o') if key.ctrl => {
                self.stop_reading();
                self.transcript.go_to_end();
            }
            Code::Up | Code::Char('k') => self.mark(self.transcript.step(Some(item), Direction::Up)),
            Code::Down | Code::Char('j') => self.mark(self.transcript.step(Some(item), Direction::Down)),
            Code::Char('{' | '[') => self.mark(self.transcript.prompt(item, Direction::Up)),
            Code::Char('}' | ']') => self.mark(self.transcript.prompt(item, Direction::Down)),
            Code::Home | Code::Char('g') => self.mark(self.transcript.step(None, Direction::Down)),
            Code::End | Code::Char('G') => self.mark(self.transcript.step(None, Direction::Up)),
            // A call has a page of its own, so that nothing stays open in the conversation.
            Code::Enter if self.transcript.call(item).is_some() => {
                let words = if reading.wanted.is_empty() { String::new() } else { reading.query.full_text() };
                self.open_call(item, Find::with(&words));
            }
            Code::Enter | Code::Char(' ') => {
                if !self.transcript.toggle(item) {
                    self.say("There is nothing more to show here");
                }
                self.transcript.show(item);
            }
            Code::Char('/') => {
                reading.is_typing = true;
                reading.query.clear();
            }
            Code::Char('?') => self.open_page(Page::new(pages::KEYS, About::Keys)),
            Code::Char('n') => self.next_hit(1),
            Code::Char('N') => self.next_hit(-1),
            Code::Char('c') => self.copy_item(item),
            Code::Char('x') => match self.transcript.code(item) {
                Some(text) => self.effects.push(Effect::Copy { text, what: "the code".to_owned() }),
                None => self.say("There is no code here"),
            },
            Code::Char('C') => {
                let text = self.transcript.as_markdown();
                self.effects
                    .push(Effect::Copy { text, what: "the whole conversation as Markdown".to_owned() });
            }
            Code::Char('o') => match self.transcript.address(item) {
                Some(address) => self.effects.push(Effect::Open(address)),
                None => self.say("There is no link here"),
            },
            _ => {}
        }
    }

    fn mark(&mut self, item: Option<usize>) {
        if let (Some(reading), Some(item)) = (&mut self.reading, item) {
            reading.item = item;
            self.transcript.show(item);
        }
    }

    pub(super) fn copy_item(&mut self, item: usize) {
        if let Some((what, text)) = self.transcript.source(item) {
            self.effects.push(Effect::Copy { text, what: what.to_owned() });
        }
    }

    fn search_key(&mut self, key: Key) {
        let Some(reading) = &mut self.reading else { return };
        match key.code {
            Code::Escape => {
                reading.is_typing = false;
                (reading.wanted, reading.left) = (String::new(), 0);
                (reading.hits, reading.place) = (Vec::new(), None);
                self.transcript.close_peeked();
            }
            Code::Enter => reading.is_typing = false,
            Code::Up => self.next_hit(1),
            Code::Down => self.next_hit(-1),
            _ => {
                reading.query.key(key);
                self.look_for_query();
            }
        }
    }

    pub(super) fn look_for_query(&mut self) {
        let Some(reading) = &mut self.reading else { return };
        let wanted = search::query(&reading.query.full_text());
        if wanted != reading.wanted {
            // One more letter is found nowhere where the ones before it aren't. Long words that are still in a file
            // are read for the first letter only.
            let all = (self.transcript.len(), self.look.view);
            let is_done = !reading.wanted.is_empty() && reading.left == 0 && reading.searched == all;
            let goes_on = is_done && self.turn.is_none() && wanted.starts_with(&reading.wanted);
            reading.searched = all;
            reading.among = goes_on.then(|| reading.hits.iter().rev().map(|(item, _)| *item).collect());
            let count = reading.among.as_ref().map_or(all.0, Vec::len);
            (reading.wanted, reading.left) = (wanted, count);
            (reading.hits, reading.hit, reading.place) = (Vec::new(), 0, None);
            self.go_on_searching();
        }
    }

    /// Search a little further, newest first. What is found first is shown at once.
    pub(super) fn go_on_searching(&mut self) {
        let Some(reading) = &mut self.reading else { return };
        let begun = std::time::Instant::now();
        let had_none = reading.hits.is_empty();
        while reading.left > 0 && begun.elapsed().as_millis() < SLICE_MS {
            reading.left -= 1;
            let item = reading.among.as_ref().map_or(reading.left, |among| among[reading.left]);
            let count = self.transcript.places(item, &reading.wanted);
            if count > 0 {
                reading.hits.push((item, count));
            }
        }
        if had_none && !reading.hits.is_empty() {
            self.show_hit();
        }
    }

    fn next_hit(&mut self, by: isize) {
        let Some(reading) = &mut self.reading else { return };
        let count = reading.count() as isize;
        if count == 0 {
            return self.say("Nothing found");
        }
        reading.hit = (reading.hit as isize + by).rem_euclid(count) as usize;
        self.show_hit();
    }

    fn show_hit(&mut self) {
        let Some(reading) = &mut self.reading else { return };
        let Some((item, nth)) = reading.shown() else { return };
        reading.item = item;
        let row = self.transcript.show_word(item, &reading.wanted, nth);
        reading.place = row.map(|row| (item, row));
    }

    pub(super) fn draw_reading(&mut self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let Some(reading) = &mut self.reading else { return bottom };
        let pad = usize::from(screen.rows() >= super::draw::HIGH);
        let first = frame::field(screen, place, bottom, (1, pad), signs::PROMPT);
        let top = first + pad;
        if !reading.is_typing && reading.wanted.is_empty() {
            let keys = "↑↓ move   enter open   { } prompts   / search   c copy   x code   o link   esc back";
            frame::put_in_field(screen, place, top, &Line::new(&text::shorten(keys, place.width), SOFT));
            return first;
        }
        let found = match (reading.count(), reading.left) {
            (0, 0) if reading.wanted.is_empty() => String::new(),
            (0, 0) => "not found".to_owned(),
            (0, _) => "searching …".to_owned(),
            (count, 0) => format!("{} of {count}", reading.hit + 1),
            (count, _) => format!("{} of {count} so far", reading.hit + 1),
        };
        let keys: &[(&str, &str)] = match (reading.is_typing, reading.count()) {
            (_, 0) => &[("esc", "close search")],
            (true, _) => &[("↑↓", "move"), ("esc", "close search")],
            (false, _) => &[("n", "next"), ("N", "back"), ("c", "copy"), ("esc", "close search")],
        };
        let foot = foot_of_search(&found, keys, place.width);
        let from = place.right.saturating_sub(foot.width());
        let end = screen.put(place.left, top, from, "/", ACCENT.bold());
        let rows = reading.query.rows(from.saturating_sub(end + 2).max(1));
        let (col, row) = reading.query.place(&rows);
        screen.put_line(end, top, from, &rows[row].line);
        screen.put_line(from, top, place.right, &foot);
        if reading.is_typing {
            screen.cursor = Some(((end + col).min(screen.cols() - 1), top));
        }
        screen.highlight(place.left, top, place.right, Paper::Field);
        first
    }
}
