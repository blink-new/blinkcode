//! Reading: the keyboard moves through the conversation instead of the prompt.

use super::*;
use crate::{composer::Composer, look::frame, search, transcript::Direction};

/// Time a search may take from one frame.
const SLICE_MS: u128 = 4;

#[derive(Debug, Default)]
pub struct Reading {
    /// The item that is marked.
    pub item: usize,
    /// The search box, and whether it has the keyboard.
    pub query: Composer,
    pub is_typing: bool,
    /// What is searched for, folded.
    pub wanted: String,
    /// Items that hold it, newest first, and which of them is marked.
    hits: Vec<usize>,
    hit: usize,
    /// Items below this one are still to be searched.
    left: usize,
}

impl App {
    pub(super) fn start_reading(&mut self) {
        let Some(item) = self.transcript.step(None, Direction::Up) else {
            return self.say("There is nothing to read yet");
        };
        self.reading = Some(Reading { item, ..Reading::default() });
    }

    pub(super) fn read_from(&mut self, item: usize) {
        self.reading = Some(Reading { item, ..Reading::default() });
        self.transcript.show_top(item);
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
                self.reading = None;
                self.transcript.go_to_end();
            }
            Code::Char('o') if key.ctrl => {
                self.reading = None;
                self.transcript.go_to_end();
            }
            Code::Up | Code::Char('k') => self.mark(self.transcript.step(Some(item), Direction::Up)),
            Code::Down | Code::Char('j') => self.mark(self.transcript.step(Some(item), Direction::Down)),
            Code::Char('{' | '[') => self.mark(self.transcript.prompt(item, Direction::Up)),
            Code::Char('}' | ']') => self.mark(self.transcript.prompt(item, Direction::Down)),
            Code::Home | Code::Char('g') => self.mark(self.transcript.step(None, Direction::Down)),
            Code::End | Code::Char('G') => self.mark(self.transcript.step(None, Direction::Up)),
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

    fn copy_item(&mut self, item: usize) {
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
                reading.hits.clear();
            }
            Code::Enter => reading.is_typing = false,
            Code::Up => self.next_hit(1),
            Code::Down => self.next_hit(-1),
            _ => {
                reading.query.key(key);
                let wanted = search::query(&reading.query.full_text());
                if wanted != reading.wanted {
                    (reading.wanted, reading.left) = (wanted, self.transcript.len());
                    (reading.hits, reading.hit) = (Vec::new(), 0);
                    self.go_on_searching();
                }
            }
        }
    }

    /// Search a little further, newest first. What is found first is shown at once.
    pub(super) fn go_on_searching(&mut self) {
        let Some(reading) = &mut self.reading else { return };
        let begun = std::time::Instant::now();
        let had_none = reading.hits.is_empty();
        while reading.left > 0 && begun.elapsed().as_millis() < SLICE_MS {
            reading.left -= 1;
            if self.transcript.holds(reading.left, &reading.wanted) {
                reading.hits.push(reading.left);
            }
        }
        if had_none && let Some(first) = reading.hits.first().copied() {
            self.show_hit(first);
        }
    }

    fn next_hit(&mut self, by: isize) {
        let Some(reading) = &mut self.reading else { return };
        let count = reading.hits.len() as isize;
        if count == 0 {
            return self.say("Nothing found");
        }
        reading.hit = (reading.hit as isize + by).rem_euclid(count) as usize;
        let item = reading.hits[reading.hit];
        self.show_hit(item);
    }

    fn show_hit(&mut self, item: usize) {
        let Some(reading) = &mut self.reading else { return };
        reading.item = item;
        self.transcript.show_word(item, &reading.wanted);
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
        let end = screen.put(place.left, top, place.right, "/", SOFT);
        let rows = reading.query.rows(place.width.saturating_sub(24).max(1));
        let (col, row) = reading.query.place(&rows);
        screen.put_line(end, top, place.right, &rows[row].line);
        if reading.is_typing {
            screen.cursor = Some(((end + col).min(screen.cols() - 1), top));
        }
        let found = match (reading.hits.len(), reading.left) {
            (0, 0) if reading.wanted.is_empty() => String::new(),
            (0, 0) => "not found".to_owned(),
            (0, _) => "searching …".to_owned(),
            (count, 0) => format!("{} of {count}   n next   N back", reading.hit + 1),
            (count, _) => format!("{} of {count} so far", reading.hit + 1),
        };
        screen.put(place.right.saturating_sub(text::width(&found) + 2), top, place.right, &found, SOFT);
        screen.highlight(place.left, top, place.right, Paper::Field);
        first
    }
}
