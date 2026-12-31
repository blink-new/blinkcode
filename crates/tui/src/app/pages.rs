//! Pages over the conversation: opening them, their keys, and what stands on each.

use super::{draw::HIGH, *};
use crate::{
    areas::Hit,
    choices,
    look::{
        frame::{choose, put_row},
        signs::GAP,
    },
    page::{About, Did, Page, Sheet},
    server_page::{Enter, Row, ServerPage},
    servers::MoreServers,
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

    /// What stands on it now, in a window with room for so many columns.
    fn sheet(&self, about: &mut About, marked: usize, width: usize) -> Sheet {
        match about {
            About::Words(document) => {
                document.height(width);
                Sheet { rows: document.drawn().cloned().collect(), ..Sheet::default() }
            }
            About::Changes(files) => {
                let mut sheet = Sheet { enter: "opens it".to_owned(), ..Sheet::default() };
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
            About::Servers(page) => page.sheet(&self.servers, marked, width),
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
            (About::Servers(servers), Did::Key(' ', at)) => servers.tick(at, &self.servers),
            (About::Servers(servers), Did::Key('a', at)) => {
                page.selected = servers.tick_all(at, &self.servers)
            }
            (About::Servers(servers), Did::Choice(at)) => match servers.enter(at, &self.servers) {
                Enter::Open(name) => {
                    self.open_server(&name);
                }
                Enter::Tick => servers.tick(at, &self.servers),
                Enter::Add(which) => {
                    servers.is_adding();
                    self.effects.push(Effect::AddServers(which));
                }
                Enter::Nothing => {}
            },
            (About::Words(_) | About::Changes(_) | About::Servers(_), _) => {}
        }
    }

    // ---- The servers ----

    /// At once, with those that are here. What other tools have comes when their files were read.
    pub(super) fn open_servers(&mut self) {
        self.open_page(Page::new("Servers", About::Servers(ServerPage::default())));
        self.effects.push(Effect::MoreServers);
    }

    /// One of them, over the page, which is there again afterwards.
    pub(super) fn open_server(&mut self, name: &str) -> bool {
        let Some(server) = self.servers.iter().find(|server| server.name == name).cloned() else {
            return false;
        };
        let page = self.page.take();
        self.open(What::Server(Box::new(server), 0));
        self.page = page;
        true
    }

    /// What the page of the servers is about changes, and the mark stays on the same one. When that one is
    /// gone, what the mark stands on has to be read before a key does something to it.
    pub(super) fn change_servers(&mut self, change: impl FnOnce(&mut Self)) {
        let row = |app: &Self| {
            let page = app.page.as_ref()?;
            let About::Servers(servers) = &page.about else { return None };
            Some((servers.rows(&app.servers), page.selected))
        };
        let before = row(self).and_then(|(rows, at)| rows.into_iter().nth(at));
        change(self);
        let Some((rows, _)) = row(self) else { return };
        let Some(page) = &mut self.page else { return };
        match before.and_then(|before| rows.iter().position(|row| *row == before)) {
            Some(at) => page.selected = at,
            None => page.quiet = Quiet::default(),
        }
    }

    /// The servers of other tools, read just now.
    pub fn set_more_servers(&mut self, more: MoreServers) {
        self.change_servers(|app| {
            if let Some(Page { about: About::Servers(servers), .. }) = &mut app.page {
                servers.set_more(more);
            }
        });
        // The marked one was added and is another row now. One begins to read at the first.
        if let Some(page) = &mut self.page
            && let About::Servers(servers) = &mut page.about
            && servers.take_added()
        {
            (page.selected, page.quiet) = (0, Quiet::default());
        }
    }

    /// What came of an order about servers, in all its words where there is room for them.
    pub fn servers_said(&mut self, said: Result<String, String>) {
        match &mut self.page {
            Some(Page { about: About::Servers(servers), scroll, .. }) => {
                servers.has_said(said);
                *scroll = 0;
                self.effects.push(Effect::MoreServers);
            }
            _ => self.say(&said.unwrap_or_else(|why| why)),
        }
    }

    // ---- The same for all of them ----

    /// A question of the agent goes before it, and it comes back afterwards.
    pub(super) fn has_page(&self) -> bool {
        let is_covered = matches!(self.panel, Some(Panel { what: What::Server(..), .. }));
        self.page.is_some() && self.questions.is_empty() && !is_covered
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
            Code::Char(letter) if is_letter && page.letters.contains(&letter) => {
                let did = Did::Key(letter, page.selected);
                self.page_does(did);
            }
            Code::Enter | Code::Char(' ') if is_letter && page.choices > 0 => {
                let did = Did::Choice(page.selected);
                if page.quiet.is_armed() && !key.repeat && !key.burst {
                    page.quiet.begin_again(self.now);
                    self.page_does(did);
                }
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
        if let About::Servers(servers) = &mut page.about
            && matches!(servers.rows(&self.servers).get(at), Some(Row::Other(_)))
        {
            // It is ticked at once, and what that means stands below it.
            servers.tick(at, &self.servers);
            page.selected = at;
        } else if page.selected == at && page.quiet.is_armed() {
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
        let sheet = self.sheet(&mut page.about, page.selected, place.width);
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
            let its_own = (*row..end).filter(|row| !sheet.apart.contains(row));
            for row in its_own.filter_map(|row| row.checked_sub(page.scroll)).filter(|row| *row < room) {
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

fn key_name(letter: char) -> String {
    if letter == ' ' { "space".to_owned() } else { letter.to_string() }
}

/// `↑↓ choose    enter opens it    esc back`, and how much there is below.
fn page_keys(page: &Page, sheet: &Sheet, width: usize) -> Line {
    let letters: Vec<(String, &str)> =
        sheet.keys.iter().map(|(letter, does)| (key_name(*letter), *does)).collect();
    let mut keys = Vec::new();
    if page.choices > 0 {
        keys.push(("↑↓", "choose"));
        // It stands there once it counts.
        let counts = page.quiet.is_armed() && !sheet.enter.is_empty();
        keys.extend(counts.then_some(("enter", sheet.enter.as_str())));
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
