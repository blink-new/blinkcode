//! All of one call on a page: everything it printed or changed, with a search in it.

use std::ops::Range;

use super::*;
use crate::{
    all_output::AllOutput,
    choices,
    find::Find,
    look::signs::GAP,
    menu::{Kind, Menu},
    page::{Did, Sheet},
    rules_page::Step,
    transcript::{Detail, State, Tool},
};

/// Cells for what is looked for. The keys make room for it.
const LEAST_WORDS: usize = 12;

/// What the conversation doesn't have of an output, and its file does.
#[derive(Debug, Default)]
pub enum Rest {
    #[default]
    NotAsked,
    Asked,
    Here(AllOutput),
    /// The file `is gone`, or what else is wrong with it.
    Gone(String),
}

/// Where the calls stand in the conversation, and after which change of it that was so.
#[derive(Debug, Default)]
pub struct CallPlaces {
    made_at: Option<u64>,
    items: Vec<usize>,
}

impl CallPlaces {
    /// Which of them it is, counted from 0.
    fn number_of(&self, item: usize) -> usize {
        self.items.partition_point(|at| *at < item)
    }
}

/// The call that a page is about, and its rows for the width they were made for.
#[derive(Debug)]
pub struct Call {
    /// Where it stands in the conversation. The id says whether it is still the same one there.
    pub(super) item: usize,
    id: String,
    rows: Vec<Line>,
    made_for: Option<Made>,
    rest: Rest,
    /// The row where something is missing.
    gap: Option<usize>,
    pub find: Find,
}

/// What the rows were made of. With another width, or when more was printed, they are made anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Made {
    width: usize,
    lines: usize,
    bytes: usize,
    is_running: bool,
}

impl Call {
    fn lay(&mut self, tool: &Tool, width: usize) {
        let (lines, bytes) = tool.size();
        let is_running = matches!(tool.state, State::Running { .. });
        let made = Some(Made { width, lines, bytes, is_running });
        if self.made_for != made {
            (self.made_for, self.rows) = (made, Vec::new());
            self.gap = tool.whole(width, &self.rest, &mut self.rows);
            self.find.look(&self.rows);
        }
    }

    pub fn is_running(&self) -> bool {
        self.made_for.is_some_and(|made| made.is_running)
    }

    /// They come back after the frame, so that nobody copies thousands of them for each one.
    pub fn take_back(&mut self, rows: Vec<Line>) {
        self.rows = rows;
    }
}

impl App {
    /// `ctrl+o`: all of the call that is cut short before one's eyes, or else of the newest with something more.
    pub(super) fn read_more(&mut self) {
        let seen: Vec<usize> = self.places.spots.iter().map(|spot| spot.item).collect();
        match self.transcript.call_to_read(&seen) {
            Some(item) => self.open_call(item, Find::default()),
            None => self.start_reading(),
        }
    }

    pub(super) fn open_call(&mut self, item: usize, find: Find) {
        let Some(tool) = self.transcript.call(item) else { return };
        let (title, id) = (tool.title(), tool.call_id.clone());
        let is_running = matches!(tool.state, State::Running { .. });
        let mut page = Page::new(
            &title,
            About::Call(Box::new(Call {
                item,
                id,
                rows: Vec::new(),
                made_for: None,
                rest: Rest::NotAsked,
                gap: None,
                find,
            })),
        );
        // What is being printed is read at its end, and everything else from the beginning.
        page.scroll = if is_running { usize::MAX } else { 0 };
        // Two calls can have the same title.
        self.page = None;
        self.open_page(page);
        self.ask_for_the_rest();
    }

    /// What the page lacks is read from the file of the command, once and as soon as it has ended.
    pub(super) fn ask_for_the_rest(&mut self) {
        let Some((call, tool)) = self.call_on_page() else { return };
        let Detail::Output(printed) = &tool.detail else { return };
        if !matches!(call.rest, Rest::NotAsked) || matches!(tool.state, State::Running { .. }) {
            return;
        }
        let Some(file) = printed.to_read() else { return };
        self.effects.push(Effect::ReadOutput { call: call.id.clone(), file: file.to_owned() });
        if let Some(Page { about: About::Call(call), .. }) = &mut self.page {
            call.rest = Rest::Asked;
        }
    }

    /// The answer to [`Effect::ReadOutput`]. Whoever reads the page already stays where they are.
    pub fn output_is_read(&mut self, call_id: &str, read: Result<AllOutput, String>) {
        if read.is_err() {
            self.transcript_of(None).output_is_gone(call_id);
            self.transcript.output_is_gone(call_id);
        }
        let Some((Call { item, .. }, _)) = self.call_on_page().filter(|(call, _)| call.id == call_id) else {
            return;
        };
        let item = *item;
        let (Some(page), Some(tool)) = (&mut self.page, self.transcript.call(item)) else { return };
        let About::Call(call) = &mut page.about else { return };
        call.rest = read.map_or_else(Rest::Gone, Rest::Here);
        let Some(made) = call.made_for.take() else { return };
        let before = call.rows.len();
        let is_at_end = page.scroll > 0 && page.scroll + page.room >= page.height;
        let is_behind = is_at_end || call.gap.is_some_and(|gap| page.scroll > gap);
        // Somebody was quicker than the file, and looked for something in the part that was there.
        let is_waiting = call.find.is_on() && call.find.row().is_none();
        call.lay(tool, made.width);
        // The next key can come before the next frame, and has to know how long the page is now.
        page.height = call.rows.len();
        if is_behind {
            // What stands there is as far from the end as it was.
            page.scroll = (page.scroll + call.rows.len()).saturating_sub(before);
        }
        call.find.start_at(page.scroll);
        if let Some(row) = call.find.row().filter(|_| is_waiting) {
            page.show(row);
        }
    }

    /// The call on the page, as long as the conversation has it.
    pub(super) fn call_on_page(&self) -> Option<(&Call, &Tool)> {
        let About::Call(call) = &self.page.as_ref()?.about else { return None };
        let tool = self.transcript.call(call.item).filter(|tool| tool.call_id == call.id)?;
        Some((call, tool))
    }

    pub(super) fn call_sheet(&self, call: &mut Call, width: usize) -> Sheet {
        let Some(tool) = self.transcript.call(call.item) else { return Sheet::default() };
        call.lay(tool, width);
        let result = &tool.result.text;
        let mut sheet = Sheet {
            rows: std::mem::take(&mut call.rows),
            aside: result.clone(),
            keys: vec![('/', "search"), ('c', "copy")],
            ..Sheet::default()
        };
        let count = self.call_places.items.len();
        if count > 1 {
            let at = self.call_places.number_of(call.item) + 1;
            sheet.aside = format!("{at} of {count}{}{result}", if result.is_empty() { "" } else { GAP });
            sheet.beside = "other calls";
            sheet.keys.insert(0, ('l', "list"));
        }
        sheet
    }

    /// Goes through the conversation, and only when something has happened in it since the last time.
    pub(super) fn look_for_calls(&mut self) {
        if self.call_places.made_at != Some(self.changes) {
            let items = self.transcript.calls().collect();
            self.call_places = CallPlaces { made_at: Some(self.changes), items };
        }
    }

    /// A row for each call. There can be tens of thousands.
    pub(super) fn calls_sheet(&self) -> Sheet {
        let count = self.call_places.items.len();
        Sheet { long: Some(count), choices: (0..count).collect(), enter: "open", ..Sheet::default() }
    }

    /// Of the list of calls, as in the conversation.
    pub(super) fn rows_in_sight(&self, rows: Range<usize>, width: usize) -> impl Iterator<Item = Line> {
        let seen = self.call_places.items.iter().skip(rows.start).take(rows.len());
        seen.map(move |item| {
            self.transcript.call(*item).map_or_else(Line::default, |tool| tool.row(width, false))
        })
    }

    /// The list of all calls, with the mark on the one that was read.
    fn open_calls(&mut self, item: usize) {
        self.look_for_calls();
        let mut page = Page::new("Calls", About::Calls);
        page.selected = self.call_places.number_of(item);
        self.page = None;
        self.open_page(page);
    }

    /// The call in this row of the list, as it was on the screen.
    pub(super) fn listed_call(&self, row: usize) -> Option<usize> {
        self.call_places.items.get(row).copied()
    }

    pub(super) fn call_does(&mut self, did: Did) {
        let Some(Page { about: About::Call(call), scroll, was_scrolled, .. }) = &mut self.page else {
            return;
        };
        match did {
            Did::Key('/', _) => {
                // The page of a command opens at its end. Unless somebody has moved there, the first place counts.
                if !*was_scrolled {
                    *scroll = 0;
                }
                call.find.begin();
            }
            Did::Key('l', _) => {
                let item = call.item;
                self.open_calls(item);
            }
            Did::Key('c', _) => match &call.rest {
                Rest::Here(all) if all.missing.is_none() => {
                    let (text, what) = (all.start.clone(), "the output".to_owned());
                    self.effects.push(Effect::Copy { text, what });
                }
                _ => {
                    let item = call.item;
                    self.copy_item(item);
                }
            },
            Did::Beside(to) => {
                let (from, words) = (call.item, call.find.query.full_text());
                if let Some(item) = self.transcript.call_beside(from, to) {
                    self.open_call(item, Find::with(&words));
                }
            }
            Did::Choice(_) | Did::Key(..) => {}
        }
    }

    /// The keys of a search, and the one that opened the page. Says whether it was one of them.
    pub(super) fn call_key(&mut self, key: Key) -> bool {
        let Some(page) = &mut self.page else { return false };
        let About::Call(call) = &mut page.about else { return false };
        let is_plain = !(key.ctrl || key.alt);
        match key.code {
            Code::Char('o') if key.ctrl => {
                self.page = None;
                return true;
            }
            Code::Escape => return call.find.leave(),
            Code::Enter if call.find.is_typing => call.find.is_typing = false,
            Code::Up | Code::Down | Code::PageUp | Code::PageDown => return false,
            _ if call.find.is_typing => {
                call.find.query.key(key);
                call.find.look(&call.rows);
                call.find.start_at(page.scroll);
            }
            Code::Enter | Code::Char('n') if is_plain && call.find.is_on() => call.find.step(1),
            Code::Char('N') if is_plain && call.find.is_on() => call.find.step(-1),
            _ => return false,
        }
        if let Some(row) = call.find.row() {
            page.show(row);
        }
        true
    }

    /// A paste while somebody writes what to look for: on the page of a call or of the skills, in the
    /// conversation, or in the earlier prompts. Says whether it went there.
    pub(super) fn paste_in_search(&mut self, text: &str) -> bool {
        if self.paste_in_form(text) {
            return true;
        }
        let line = text.trim().lines().next().unwrap_or_default();
        let is_free = self.questions.is_empty() && self.page.is_none();
        if let Some(reading) = self.reading.as_mut().filter(|reading| is_free && reading.is_typing) {
            reading.query.type_text(line);
            self.look_for_query();
            return true;
        }
        if let Some(page) = self.page.as_mut().filter(|_| self.questions.is_empty())
            && let About::Skills(filter) = &mut page.about
        {
            filter.type_text(line);
            page.begin();
            return true;
        }
        if let Some(page) = self.page.as_mut().filter(|_| self.questions.is_empty())
            && let About::Rules(rules) = &mut page.about
            && let Some(adding) = rules.adding.as_mut().filter(|adding| adding.step == Step::Words)
        {
            adding.field.paste(line);
            return true;
        }
        let looks_back = |menu: &Menu| matches!(menu.kind, Kind::History | Kind::Turn);
        if self.list_has_keyboard() && self.menu.as_ref().is_some_and(looks_back) {
            self.draft.type_text(line);
            self.search(self.draft.text().to_owned());
            return true;
        }
        let Some(page) = self.page.as_mut().filter(|_| self.questions.is_empty()) else { return false };
        let About::Call(call) = &mut page.about else { return false };
        if !call.find.is_typing {
            return false;
        }
        call.find.query.type_text(line);
        call.find.look(&call.rows);
        call.find.start_at(page.scroll);
        if let Some(row) = call.find.row() {
            page.show(row);
        }
        true
    }

    /// The row at the foot of the page while something is looked for.
    pub(super) fn draw_find(&self, screen: &mut Screen, place: &Place, row: usize, find: &mut Find) {
        let count = find.count();
        let has_places = count.contains(" of ") && !find.is_typing;
        let keys: &[(&str, &str)] = if has_places {
            &[("n", "next"), ("N", "back"), ("esc", "close search")]
        } else {
            &[("esc", "close search")]
        };
        let foot = foot_of_search(&count, keys, place.width);
        let from = place.right.saturating_sub(foot.width());
        let end = screen.put(place.left, row, from, "/", ACCENT.bold());
        let rows = find.query.rows(from.saturating_sub(end + 2).max(1));
        let (col, at) = find.query.place(&rows);
        screen.put_line(end, row, from, &rows[at].line);
        screen.put_line(from, row, place.right, &foot);
        if find.is_typing {
            screen.cursor = Some(((end + col).min(screen.cols() - 1), row));
        }
    }
}

/// `3 of 17    n next    N back    esc close search`, as much of it as leaves room for the words.
pub(super) fn foot_of_search(count: &str, keys: &[(&str, &str)], width: usize) -> Line {
    let mut foot = Line::new(count, SOFT);
    let keys = choices::keys_of(keys, width.saturating_sub(foot.width() + 4 + LEAST_WORDS));
    if !foot.is_empty() && !keys.is_empty() {
        foot.push("    ", TEXT);
    }
    foot.push_line(&keys);
    foot
}
