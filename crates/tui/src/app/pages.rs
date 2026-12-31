//! Pages over the conversation: opening them, their keys, and what stands on each.

use blinkcode_protocol::report::ContextReport;

use super::{draw::HIGH, *};
use crate::{
    areas::Hit,
    choices,
    look::{
        context,
        frame::{choose, put_row},
        signs::GAP,
    },
    page::{About, Did, Page, Sheet},
};

impl App {
    // ---- For whoever brings a page ----

    /// Show it in the place of the conversation. One about the same thing takes the place of the one before, and
    /// stays where somebody has scrolled to.
    pub(super) fn open_page(&mut self, mut page: Page) {
        if let Some(before) = self.page.take().filter(|before| before.title == page.title) {
            (page.scroll, page.selected) = (before.scroll, before.selected);
        }
        self.menu = None;
        self.agent_list = None;
        self.page = Some(page);
    }

    /// A page of words, in Markdown.
    pub fn open_words(&mut self, title: &str, markdown: &str) {
        self.open_page(Page::words(title, markdown));
    }

    /// The agent has to look what fills the conversation, and until then the bar is there.
    pub(super) fn open_context(&mut self) {
        self.open_page(Page::new("Context", About::Context(Box::default())));
        self.commands.push(Command::Context);
    }

    /// It has looked. Whoever has gone on meanwhile isn't interrupted.
    pub(super) fn knows_context(&mut self, report: ContextReport) {
        if let Some(About::Context(context)) = self.page.as_mut().map(|page| &mut page.about) {
            context.report = Some(report);
        }
    }

    /// What stands on it now, in a window with room for so many columns.
    fn sheet(&self, about: &mut About, width: usize) -> Sheet {
        match about {
            About::Words(document) => {
                document.height(width);
                Sheet { rows: document.drawn().cloned().collect(), ..Sheet::default() }
            }
            About::Changes(files) => {
                let mut sheet = Sheet { enter: "opens it", ..Sheet::default() };
                for file in files {
                    if sheet.rows.last().is_some_and(|line| !line.is_empty()) && file.open == Some(true) {
                        sheet.rows.push(Line::default());
                    }
                    sheet.choices.push(sheet.rows.len());
                    file.rows(width, false, &mut sheet.rows);
                    if file.open == Some(true) {
                        sheet.rows.push(Line::default());
                    }
                }
                sheet
            }
            About::Context(context) => Sheet {
                rows: {
                    // Names from the person's home begin with `~`, and the session knows the whole path.
                    let folders = [&*self.options.folder, &*self.folder];
                    context::rows(context, &self.meter, folders, self.turn.is_some(), width)
                },
                aside: self.model_name(),
                keys: match &context.report {
                    Some(_) if context.has_details => vec![('d', "overview")],
                    Some(_) => vec![('d', "every part")],
                    None => Vec::new(),
                },
                ..Sheet::default()
            },
        }
    }

    /// Somebody chose something on it, or pressed one of its keys.
    fn page_does(&mut self, did: Did) {
        let Some(page) = &mut self.page else { return };
        match (&mut page.about, did) {
            (About::Changes(files), Did::Choice(at)) => {
                if let Some(file) = files.get_mut(at) {
                    file.open = Some(file.open != Some(true));
                }
            }
            (About::Context(context), Did::Key('d', _)) => {
                context.has_details = !context.has_details;
                page.scroll = 0;
            }
            (About::Words(_) | About::Changes(_) | About::Context(_), _) => {}
        }
    }

    // ---- The same for all of them ----

    /// A question of the agent goes before it, and it comes back afterwards.
    pub(super) fn has_page(&self) -> bool {
        self.page.is_some() && self.questions.is_empty()
    }

    /// Every key while a page is open. Whoever begins to type goes on in the prompt.
    pub(super) fn page_key(&mut self, key: Key) {
        let Some(page) = &mut self.page else { return };
        let is_letter = !(key.ctrl || key.alt);
        let screen = page.room.saturating_sub(2).max(1) as isize;
        match key.code {
            Code::Escape => self.page = None,
            Code::Up => page.step(-1),
            Code::Down => page.step(1),
            Code::PageUp => page.scroll(-screen),
            Code::PageDown => page.scroll(screen),
            Code::Char(' ') if is_letter && page.choices == 0 => page.scroll(screen),
            Code::Home => (page.scroll, page.selected) = (0, 0),
            Code::End => {
                page.selected = page.choices.saturating_sub(1);
                page.scroll(isize::MAX);
            }
            Code::Enter if page.choices > 0 => {
                let did = Did::Choice(page.selected);
                if page.quiet.is_armed() && !key.repeat && !key.burst {
                    page.quiet.begin_again(self.now);
                    self.page_does(did);
                }
            }
            Code::Char(letter) if is_letter && page.letters.contains(&letter) => {
                let did = Did::Key(letter, page.selected);
                self.page_does(did);
            }
            Code::Enter => {}
            _ => {
                self.page = None;
                self.known_key(key);
            }
        }
    }

    /// A click on a choice marks it, and a click on the marked one does what Enter does.
    pub(super) fn click_on_page(&mut self, at: usize) {
        let Some(page) = &mut self.page else { return };
        if page.selected == at && page.quiet.is_armed() {
            page.quiet.begin_again(self.now);
            self.page_does(Did::Choice(at));
        } else {
            page.selected = at;
        }
    }

    pub(super) fn draw_page(&mut self, screen: &mut Screen, place: &Place, floor: usize) -> bool {
        if !self.has_page() {
            return false;
        }
        let Some(mut page) = self.page.take() else { return false };
        let is_high = screen.rows() >= HIGH;
        let bottom = self.draw_meter(screen, place, floor).saturating_sub(usize::from(screen.rows() >= 20));
        let head = if self.is_inline || !is_high { 0 } else { self.draw_header(screen, place) };
        let sheet = self.sheet(&mut page.about, place.width);
        // The title and the keys, each with a blank row. In a very low window only the content.
        let height = bottom.saturating_sub(head);
        let around = if height >= 8 { 2 } else { 0 };
        let room = height.saturating_sub(2 * around).max(1);
        page.fit(&sheet, room);
        let shown = page.height.min(room);
        // In the terminal's own scrollback it takes no more rows than it needs.
        let top = if self.is_inline { bottom.saturating_sub(shown + 2 * around) } else { head };
        if around > 0 {
            let title = Line::new(&text::shorten(&page.title, place.width), TEXT.bold());
            put_row(screen, place, top, &title);
            let aside = text::shorten(&sheet.aside, place.width.saturating_sub(title.width() + GAP.len()));
            screen.put(place.right.saturating_sub(text::width(&aside)), top, place.right, &aside, SOFT);
            put_row(screen, place, bottom.saturating_sub(1), &page_keys(&page, &sheet, place.width));
        }
        let first = top + around;
        for (at, line) in sheet.rows.iter().skip(page.scroll).take(room).enumerate() {
            put_row(screen, place, first + at, line);
        }
        for (at, row) in sheet.choices.iter().enumerate() {
            let end = sheet.choices.get(at + 1).copied().unwrap_or(page.height);
            for row in (*row..end).filter_map(|row| row.checked_sub(page.scroll)).filter(|row| *row < room) {
                screen.areas.push(Area::new(first + row, place.mark..place.right, Hit::Choice(at)));
            }
            if at == page.selected
                && let Some(row) = row.checked_sub(page.scroll).filter(|row| *row < room)
            {
                choose(screen, place, first + row, signs::CHOSEN);
            }
        }
        if page.choices > 0 {
            // It has to be read before Enter does something to it.
            page.quiet.shown(self.now);
        }
        self.page = Some(page);
        (self.places.prompt, self.places.transcript) = ((0, 0, 0), (0, 0));
        self.places.spots.clear();
        true
    }
}

/// `↑↓ choose    enter opens it    esc back`, and how much there is below.
fn page_keys(page: &Page, sheet: &Sheet, width: usize) -> Line {
    let letters: Vec<(String, &str)> =
        sheet.keys.iter().map(|(letter, does)| (letter.to_string(), *does)).collect();
    let mut keys = Vec::new();
    if page.choices > 0 {
        keys.extend([("↑↓", "choose"), ("enter", sheet.enter)]);
    } else if page.height > page.room {
        keys.push(("↑↓", "scroll"));
    }
    keys.extend(letters.iter().map(|(letter, does)| (letter.as_str(), *does)));
    keys.push(("esc", "back"));
    let mut line = choices::keys_of(&keys, width);
    let more = match page.below() {
        0 => String::new(),
        below => format!("{below} more ↓"),
    };
    if !more.is_empty() && line.width() + GAP.len() + text::width(&more) <= width {
        line.push(&" ".repeat(width - line.width() - text::width(&more)), TEXT);
        line.push(&more, SOFT);
    }
    line
}
