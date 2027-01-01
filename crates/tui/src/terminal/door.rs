//! The terminal for the page before the first session: drawn on a thread of its own, while whoever opened it
//! does other work.

use std::{
    io,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use super::{
    Clock, PATIENCE, Setup, clipboard,
    inbox::{Inbox, Message},
    modes::{self, Kind},
    parser::{Answer, Parser, Report},
    restore_after_a_panic, system,
};
use crate::{
    Abilities, Ground, Rgb, Screen, Theme,
    app::Look,
    areas::Hit,
    connect::{Connect, Page, Picked},
    input::{Code, Input, Key, MouseKind},
    text,
    theme::Wish,
};

/// What the page shows apart from its question, and how.
#[derive(Clone)]
pub struct Entrance {
    /// `~/code/orders`
    pub folder: String,
    pub branch: Option<String>,
    pub look: Look,
    pub setup: Setup,
    /// In words, each page once.
    pub plain: bool,
}

/// As long as it is open the terminal shows nothing of what is typed or pasted. Closed when it is dropped.
pub struct Door {
    inbox: Inbox,
    thread: Option<JoinHandle<()>>,
    pages: u64,
}

impl Door {
    /// `picked` is told what the person did, and with which page.
    pub fn open(entrance: &Entrance, picked: impl FnMut(u64, Picked) + Send + 'static) -> io::Result<Self> {
        restore_after_a_panic();
        let setup = &entrance.setup;
        let kind = match Kind::of(&setup.term) {
            _ if entrance.plain || setup.term == "dumb" => Kind::Bare,
            Kind::Modern if setup.inline => Kind::Inline,
            kind => kind,
        };
        modes::leave_out_mouse(setup.no_mouse);
        let inbox = Inbox::new();
        let system = system::System::open(kind, setup.log.as_deref(), &inbox)?;
        let (cols, rows) = system.size();
        let mut hall = Hall {
            system,
            kind,
            inbox: inbox.clone(),
            parser: Parser::default(),
            clock: Clock::start(),
            started: Instant::now(),
            screen: Screen::new(cols, rows),
            ground: (None, None),
            wish: Wish::of(&entrance.look),
            theme: Theme::new(setup.depth, None),
            setup: setup.clone(),
            abilities: Abilities { whole_frames: false, links: setup.links },
            connect: Connect::new(&entrance.folder, entrance.branch.as_deref(), kind == Kind::Inline),
            number: 0,
            is_dirty: false,
            is_shown: false,
            printed: 0,
            picked: Box::new(picked),
        };
        hall.connect.in_words = kind == Kind::Bare;
        hall.mix_colors();
        let thread = thread::Builder::new().name("first page".into()).spawn(move || hall.run());
        let thread = thread.inspect_err(|_| system::restore())?;
        Ok(Self { inbox, thread: Some(thread), pages: 0 })
    }

    /// Puts the page in the place of the one before. Gives its number.
    pub fn show(&mut self, page: Page) -> u64 {
        self.pages += 1;
        self.inbox.system(Message::Page(self.pages, Box::new(page)));
        self.pages
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.inbox.close();
        if let Some(thread) = self.thread.take() {
            // It has said why when it broke.
            let _ = thread.join();
        }
    }
}

struct Hall {
    system: system::System,
    kind: Kind,
    inbox: Inbox,
    parser: Parser,
    clock: Clock,
    started: Instant,
    screen: Screen,
    ground: (Option<Rgb>, Option<Rgb>),
    wish: Wish,
    theme: Theme,
    setup: Setup,
    abilities: Abilities,
    connect: Connect,
    /// Of the page that is shown.
    number: u64,
    is_dirty: bool,
    /// Keys from before the first page was there mean something else.
    is_shown: bool,
    /// Rows in the terminal's own scrollback.
    printed: usize,
    picked: Box<dyn FnMut(u64, Picked) + Send>,
}

impl Hall {
    fn run(mut self) {
        if self.serve().is_err() {
            // The terminal is gone, and with it the person.
            (self.picked)(self.number, Picked::Back);
        }
        // Nothing can be done about a terminal that is gone.
        let _ = system::write_all(&self.erased());
        // What was pressed here was meant for a page, and not for the first prompt.
        self.system.close(&self.inbox, false);
        self.system.hand_back();
    }

    fn serve(&mut self) -> io::Result<()> {
        if self.kind.is_modern() {
            self.parser.expects_answers = true;
            let is_inline = self.kind == Kind::Inline;
            system::write_all(if is_inline { modes::QUESTIONS_INLINE } else { modes::QUESTIONS })?;
        }
        loop {
            let batch = self.inbox.take(Some(self.wait()), false);
            if batch.closed {
                return Ok(());
            }
            for message in batch.system {
                self.message(message)?;
            }
            let now = self.clock.now();
            for bytes in batch.bytes {
                let reports = self.parser.feed(&bytes, now);
                self.reports(reports, now)?;
            }
            let late = self.parser.tick(now);
            self.reports(late, now)?;
            if let Some(picked) = self.connect.tick(now) {
                (self.picked)(self.number, picked);
            }
            if self.is_dirty && self.may_draw() {
                self.draw()?;
            }
        }
    }

    /// The first picture waits a moment for the terminal to say its colors.
    fn may_draw(&self) -> bool {
        self.is_shown || !self.parser.expects_answers || self.started.elapsed() >= PATIENCE
    }

    fn wait(&self) -> Duration {
        if self.is_dirty {
            return if self.may_draw() {
                Duration::ZERO
            } else {
                PATIENCE.saturating_sub(self.started.elapsed())
            };
        }
        let now = self.clock.now();
        let at = [self.parser.deadline(), self.connect.wakes_at()].into_iter().flatten().min();
        at.map_or(Duration::from_secs(60), |at| Duration::from_millis(at.saturating_sub(now)))
    }

    fn message(&mut self, message: Message) -> io::Result<()> {
        match message {
            Message::Page(number, page) => {
                self.connect.set(*page);
                self.number = number;
                if self.kind == Kind::Bare {
                    self.say(&self.connect.words())?;
                    self.is_shown = true;
                }
                self.is_dirty = self.kind != Kind::Bare;
            }
            // A page that waits for its first picture goes on waiting for it. Windows tells the size
            // whenever a window like this one opens.
            Message::Resized => self.is_dirty |= self.is_shown && self.kind != Kind::Bare,
            Message::Continued => self.begin_again()?,
            Message::Suspend => self.suspend()?,
            Message::Copied { how, .. } => {
                self.connect.copied(&how);
                if let (Kind::Bare, Some(words)) = (self.kind, self.connect.said_of_copy()) {
                    self.say(words)?;
                }
                self.is_dirty = self.kind != Kind::Bare;
            }
            Message::Codes(bytes) => system::write_all(&bytes)?,
            // Nothing has begun yet, so there is nothing to save.
            Message::Signal(signal) => system::end_by(signal),
            Message::Gone => return Err(io::ErrorKind::BrokenPipe.into()),
            _ => {}
        }
        Ok(())
    }

    fn reports(&mut self, reports: Vec<Report>, now: u64) -> io::Result<()> {
        for report in reports {
            match report {
                Report::Answer(answer) => self.answer(answer),
                Report::Input(_) if !self.is_shown => {}
                Report::Input(Input::Key(Key { code: Code::Char('z'), ctrl: true, .. })) => self.suspend()?,
                Report::Input(input) => self.input(input, now)?,
            }
        }
        Ok(())
    }

    fn input(&mut self, input: Input, now: u64) -> io::Result<()> {
        let (had_key, was_lost) = (self.connect.has_key(), self.connect.way_out().is_some());
        let before = self.connect.typed().map(str::to_owned);
        let had_curl = self.connect.has_curl();
        let picked = match input {
            Input::Mouse(mouse) => {
                let area = self.screen.areas.iter().find(|area| area.covers(mouse.col, mouse.row));
                match area.map(|area| &area.hit) {
                    Some(Hit::Choice(way)) if mouse.kind == MouseKind::Press => self.connect.click(*way),
                    Some(Hit::Item(at)) if mouse.kind == MouseKind::Press => self.connect.click_item(*at),
                    _ => self.connect.input(input, now),
                }
            }
            // Nothing on the page has changed.
            Input::Focus(_) => return Ok(()),
            input => self.connect.input(input, now),
        };
        if let Some(address) = self.connect.take_copy() {
            clipboard::copy_beside(&self.inbox, address, String::new());
        }
        if let Some(picked) = picked {
            if self.kind == Kind::Bare && before.is_some() {
                self.say("")?;
            }
            (self.picked)(self.number, picked);
        } else if self.kind == Kind::Bare {
            if let (Some(before), Some(after)) = (&before, self.connect.typed()) {
                system::write_all(echoed(before, after).as_bytes())?;
            }
            match (had_curl, self.connect.has_curl()) {
                (false, true) => return self.say(&format!("\n{}", Connect::CURL)),
                (true, false) => return self.say("It is dropped."),
                _ => {}
            }
            if let Some(words) = self.connect.take_said() {
                return self.say(&format!("\n{words}"));
            }
            return match (had_key, self.connect.has_key()) {
                (false, true) => self.say(Connect::TYPING),
                (true, false) => self.say("It is dropped."),
                _ => match self.connect.way_out() {
                    Some(words) if !was_lost => self.say(&format!("{words}.").replace("?.", "?")),
                    _ => Ok(()),
                },
            };
        }
        self.is_dirty = self.kind != Kind::Bare;
        Ok(())
    }

    fn answer(&mut self, answer: Answer) {
        match answer {
            Answer::Text(color) => self.ground.0 = Some(color),
            Answer::Paper(color) => self.ground.1 = Some(color),
            Answer::Keyboard => self.parser.has_keyboard_protocol = true,
            Answer::WholeFrames => self.abilities.whole_frames = true,
            Answer::Attributes => self.parser.expects_answers = false,
            Answer::SchemeChanged | Answer::Name(_) | Answer::Cursor(..) => {}
        }
        self.mix_colors();
    }

    fn mix_colors(&mut self) {
        let ground = self.ground.0.zip(self.ground.1).map(|(text, paper)| Ground { text, paper });
        let theme = Theme::wanted(&self.wish, self.setup.depth, ground);
        if theme != self.theme {
            self.theme = theme;
            self.screen.forget();
            self.is_dirty |= self.is_shown;
        }
    }

    fn suspend(&mut self) -> io::Result<()> {
        system::write_all(&self.erased())?;
        self.printed = 0;
        self.system.suspend(&self.inbox)?;
        self.begin_again()
    }

    /// Somebody else had the terminal, and may have reset what we switched on.
    fn begin_again(&mut self) -> io::Result<()> {
        self.parser.forget();
        self.screen.forget();
        self.is_dirty |= self.is_shown && self.kind != Kind::Bare;
        system::write_all(&self.kind.refresh())
    }

    fn say(&self, words: &str) -> io::Result<()> {
        // Raw mode moves down without going back to the left.
        system::write_all(format!("{}\r\n", words.replace('\n', "\r\n")).as_bytes())
    }

    fn draw(&mut self) -> io::Result<()> {
        let (cols, rows) = self.system.size();
        let mut out = Vec::new();
        if self.kind == Kind::Inline {
            out.extend(self.erased());
            let height = self.connect.height(cols, rows);
            self.screen = Screen::new(cols, height);
            self.connect.draw(&mut self.screen);
            out.extend_from_slice(b"\x1b[?25l");
            self.screen.print(0, &self.theme, self.abilities, &mut out);
            self.printed = height;
            if let Some((col, row)) = self.screen.cursor {
                let up = height.saturating_sub(row + 1);
                out.extend(if up == 0 { Vec::new() } else { format!("\x1b[{up}A").into_bytes() });
                out.extend(format!("\r\x1b[{}G\x1b[?25h", col + 1).into_bytes());
                // What is below it goes with it.
                self.printed = row + 1;
            }
        } else {
            self.screen.resize(cols, rows);
            self.connect.draw(&mut self.screen);
            self.screen.flush(&self.theme, self.abilities, &mut out);
        }
        (self.is_dirty, self.is_shown) = (false, true);
        system::write_all(&out)
    }

    /// Takes what stands in the scrollback away again.
    fn erased(&self) -> Vec<u8> {
        match self.printed {
            0 => Vec::new(),
            1 => b"\r\x1b[0m\x1b[J".to_vec(),
            rows => format!("\x1b[{}A\r\x1b[0m\x1b[J", rows - 1).into_bytes(),
        }
    }
}

/// What to write so that a line of plain text says `after` where it said `before`.
fn echoed(before: &str, after: &str) -> String {
    if let Some(more) = after.strip_prefix(before) {
        return text::exact(more).into_owned();
    }
    if before.strip_prefix(after).is_some_and(|gone| text::width(gone) == 1) {
        return "\x08 \x08".into();
    }
    format!("\r\n{}", text::exact(after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_in_words_shows_each_letter() {
        assert_eq!(echoed("loca", "local"), "l");
        assert_eq!(echoed("local", "loca"), "\x08 \x08");
        assert_eq!(echoed("local", "x"), "\r\nx");
        assert_eq!(echoed("", "http://localhost"), "http://localhost");
    }
}
