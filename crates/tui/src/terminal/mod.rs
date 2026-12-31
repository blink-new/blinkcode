//! The real terminal: its modes, its keys, and the loop between it and the screen.

mod clipboard;
mod editor;
mod finder;
mod inbox;
mod inline;
mod modes;
mod notify;
mod open;
mod parser;
mod sessions;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use blinkcode_protocol::Command;

pub use clipboard::{Copied, base64};
use finder::Finder;
pub use finder::Host;
use inbox::{Batch, Message};
pub use inbox::{Inbox, Message as Arrived, keep_end};
use inline::Inline;
use modes::Kind;
use parser::{Answer, Parser, Report};
pub use sessions::{Alone, Opened, Opener};
use sessions::{Session, Sessions, Way};
#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

use crate::{
    Abilities, App, Depth, Ground, Rgb, Screen, Theme, app::Effect, attach, history, input::Input, own,
    secret::Given, shortcuts, small, theme::Wish,
};

/// The shortest time between two frames. While text streams in, a word waits half of it on
/// average, and every frame costs work.
const FRAME: Duration = Duration::from_millis(14);
/// How long the first frame waits for the terminal to say its colors.
const PATIENCE: Duration = Duration::from_millis(30);
/// Events are handled in pieces of this length, so that a key never waits for long.
const SLICE: Duration = Duration::from_millis(6);

/// Where the screen runs.
#[derive(Clone)]
pub struct Setup {
    /// `TERM`.
    pub term: String,
    pub depth: Depth,
    /// Can show OSC 8 links.
    pub links: bool,
    /// Can draw pictures where characters stand for them.
    pub pictures: bool,
    /// Where text goes that something prints to standard error meanwhile.
    pub log: Option<PathBuf>,
    /// The file of earlier prompts.
    pub history: Option<PathBuf>,
    /// Keep to the terminal's own scrollback instead of using the whole window.
    pub inline: bool,
    /// The mouse belongs to the terminal.
    pub no_mouse: bool,
}

impl Setup {
    /// Read the environment.
    pub fn from_environment() -> Self {
        let variable = |name: &str| std::env::var(name).unwrap_or_default();
        Self::new(&variable)
    }

    fn new(variable: &dyn Fn(&str) -> String) -> Self {
        let term = variable("TERM");
        let program = variable("TERM_PROGRAM");
        let is_old = matches!(term.as_str(), "" | "dumb" | "linux" | "vt100" | "screen");
        let known = ["kitty", "ghostty", "alacritty", "foot", "wezterm"];
        let depth = if !variable("NO_COLOR").is_empty() || term == "dumb" {
            Depth::None
        } else if matches!(variable("COLORTERM").as_str(), "truecolor" | "24bit")
            || !variable("WT_SESSION").is_empty()
            || known.iter().any(|name| term.contains(name))
        {
            Depth::True
        } else if term.contains("256color") {
            Depth::Many
        } else {
            Depth::Sixteen
        };
        // Old versions of the terminal in GNOME print the codes of a link.
        let old_vte = variable("VTE_VERSION").parse::<u32>().is_ok_and(|version| version < 5_000);
        let links = !is_old && !old_vte && program != "Apple_Terminal";
        let pictures = small::can_draw(variable);
        Self { term, depth, links, pictures, log: None, history: None, inline: false, no_mouse: false }
    }
}

/// Why the screen closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The person left, or the engine closed the inbox.
    Left,
    /// The program was told to end. Save, then call [`end_by`].
    Signal(i32),
    /// The window is gone.
    Gone,
}

/// End the program the way this signal would have.
pub fn end_by(signal: i32) -> ! {
    system::end_by(signal)
}

/// Runs the screen until the person leaves. `first` is the session it begins with, whose events come
/// through `inbox`, and `opener` opens others. The terminal is as it was when this returns, and also
/// after a panic or a signal.
pub fn run(first: Opened, setup: &Setup, inbox: &Inbox, opener: &mut dyn Opener) -> io::Result<Ended> {
    if setup.term == "dumb" {
        return Err(io::Error::other("this terminal (TERM=dumb) can't show a screen. --plain works in it"));
    }
    restore_after_a_panic();
    let kind = match Kind::of(&setup.term) {
        Kind::Modern if setup.inline => Kind::Inline,
        kind => kind,
    };
    modes::leave_out_mouse(setup.no_mouse);
    let system = system::System::open(kind, setup.log.as_deref(), inbox)?;
    let (cols, rows) = system.size();
    let mut window = Window {
        system: &system,
        writer: Writer::start(inbox)?,
        inbox,
        parser: Parser::default(),
        screen: Screen::new(cols, rows),
        kind,
        depth: setup.depth,
        ground: (None, None),
        theme: Theme::new(setup.depth, None),
        wish: Wish::default(),
        abilities: Abilities { whole_frames: false, links: setup.links },
        clock: Clock::start(),
        drawn_at: None,
        has_backlog: false,
        is_dirty: true,
        wakes_at: None,
        is_first_read: true,
        stored_at: None,
        draws_pictures: setup.pictures && matches!(setup.depth, Depth::Many | Depth::True),
        has_pictures: false,
        history: setup.history.clone(),
        title: String::new(),
        codes: Vec::new(),
        inline: (kind == Kind::Inline).then(Inline::default),
    };
    let first = Session::new(first, None, inbox.clone());
    window.begin(&first);
    let mut sessions = Sessions::new(first);
    let result = window.run(&mut sessions, opener);
    window.end_inline(&mut sessions.front().app);
    if window.has_pictures {
        window.writer.wait_until_free(Duration::from_millis(500));
        let _ = system::write_all(small::FORGET_ALL);
    }
    window.writer.stop();
    system.close(inbox);
    result
}

fn restore_after_a_panic() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // The release build aborts right after this, so no destructor will ever run.
            let was_active = system::is_active();
            system::restore();
            before(info);
            if was_active {
                std::process::exit(101);
            }
        }));
    });
}

struct Window<'a> {
    system: &'a system::System,
    writer: Writer,
    inbox: &'a Inbox,
    parser: Parser,
    screen: Screen,
    kind: Kind,
    depth: Depth,
    /// Text and background, as the terminal says them.
    ground: (Option<Rgb>, Option<Rgb>),
    theme: Theme,
    wish: Wish,
    abilities: Abilities,
    clock: Clock,
    drawn_at: Option<Instant>,
    is_dirty: bool,
    /// Events went back, because there was no time for all of them.
    has_backlog: bool,
    /// When the screen changes by itself, as the app said before the last wait.
    wakes_at: Option<u64>,
    /// Nothing has been read yet.
    is_first_read: bool,
    /// The terminal draws pictures, and it has got some.
    draws_pictures: bool,
    has_pictures: bool,
    /// When the files were asked last about sessions, and `None` while nobody wants to know.
    stored_at: Option<Instant>,
    history: Option<PathBuf>,
    title: String,
    /// Codes that aren't part of the picture. They go out in front of the next frame: written
    /// beside it they could land in the middle of one.
    codes: Vec<u8>,
    inline: Option<Inline>,
}

impl Window<'_> {
    /// Everything a session needs that isn't there for its first frame.
    fn begin(&self, session: &Session) {
        self.read_history(session);
        read_shortcuts(session);
        let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
        thread::spawn(move || inbox.system(Message::Models(host.models())));
    }

    fn run(&mut self, sessions: &mut Sessions, opener: &mut dyn Opener) -> io::Result<Ended> {
        let started = Instant::now();
        if self.inline.is_some() {
            system::write_all(inline::QUESTION)?;
        }
        if self.kind.is_modern() {
            self.parser.expects_answers = true;
            system::write_all(modes::QUESTIONS)?;
        }
        loop {
            self.wakes_at = sessions.front().app.wakes_at();
            // With a frame to come anyway, what arrives until then is drawn with it.
            let collects = self.is_dirty && !std::mem::take(&mut self.has_backlog);
            let batches = self.inbox.take_all(self.wait(started), collects);
            let now = self.clock.now();
            sessions.iter_mut().for_each(|session| session.app.set_time(now));
            if let Some(ended) = self.handle(sessions, batches)? {
                return Ok(ended);
            }
            for effect in sessions.front().app.take_effects() {
                if self.moves(sessions, opener, &effect)? {
                    continue;
                }
                if effect == Effect::Quit {
                    opener.leaves(sessions.close_all());
                    return Ok(Ended::Left);
                }
                self.act(sessions.front(), effect)?;
            }
            let front = sessions.front().number();
            for session in sessions.iter_mut() {
                session.app.take_commands().into_iter().for_each(&mut session.send);
                // What it would have told the terminal is told by the one on the screen.
                if session.number() != front {
                    session.app.take_effects();
                }
            }
            self.look_around(sessions);
            if self.is_dirty && self.may_draw(started) {
                let app = &mut sessions.front().app;
                self.show_title(app);
                self.draw(app);
            }
        }
    }

    /// From one session to another. False when it is about something else.
    fn moves(
        &mut self,
        sessions: &mut Sessions,
        opener: &mut dyn Opener,
        effect: &Effect,
    ) -> io::Result<bool> {
        let before = sessions.front().number();
        match effect {
            Effect::Switch(id) => self.open(sessions, opener, id.clone(), Way::Settle),
            Effect::Visit(id) => self.open(sessions, opener, Some(id.clone()), Way::Visit),
            Effect::Go(number) => sessions.go(*number, Way::Visit),
            Effect::GoToNext => sessions.go_to_next(),
            Effect::GoBack => sessions.go_back(),
            Effect::StopOther(number) => {
                if let Some(session) = sessions.get(*number) {
                    (session.send)(Command::Interrupt);
                }
            }
            _ => return Ok(false),
        }
        self.is_dirty = true;
        if !sessions.is_front(before) && self.inline.is_some() {
            // What was said stays above, and the other one begins below it.
            if let Some(left) = sessions.get(before) {
                self.end_inline(&mut left.app);
            }
            self.inline = Some(Inline::default());
            self.screen.forget();
            system::write_all(inline::QUESTION)?;
        }
        Ok(true)
    }

    fn open(&mut self, sessions: &mut Sessions, opener: &mut dyn Opener, id: Option<String>, way: Way) {
        if let Some(number) = id.as_deref().and_then(|id| sessions.with_id(id)) {
            return sessions.go(number, way);
        }
        let inbox = self.inbox.beside();
        let Some(opened) = opener.open(id.clone(), inbox.clone()) else {
            return sessions.front().app.say("There is only one session here");
        };
        let mut session = Session::new(opened, id, inbox);
        session.app.set_time(self.clock.now());
        self.begin(&session);
        sessions.add(session, way);
    }

    /// What the other sessions do, and what the files say about the rest.
    fn look_around(&mut self, sessions: &mut Sessions) {
        let (said, is_changed) = sessions.look_around();
        self.is_dirty |= is_changed || !said.is_empty();
        let front = sessions.front();
        for words in said {
            if front.app.is_away() {
                self.codes.extend(notify::notice(&words, &variable));
            }
            front.app.say(&words);
        }
        let is_due = self.stored_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(1));
        if !front.app.is_listing() {
            self.stored_at = None;
        } else if is_due {
            self.stored_at = Some(Instant::now());
            let (host, inbox) = (Arc::clone(&front.host), front.inbox.clone());
            thread::spawn(move || inbox.system(Message::Stored(host.stored())));
        }
    }

    /// Everything stays where it can be read, and what comes next goes on below it.
    fn end_inline(&mut self, app: &mut App) {
        if let Some(inline) = self.inline.take() {
            self.writer.wait_until_free(Duration::from_millis(500));
            let end = inline.end(app, &self.screen, &self.theme, self.abilities);
            let _ = system::write_all(&end);
        }
    }

    /// Something for the session on the screen that only the outside can do.
    fn act(&mut self, session: &mut Session, effect: Effect) -> io::Result<()> {
        match effect {
            Effect::FindSessions { asked, query } => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || {
                    let sessions = host.sessions(&query);
                    inbox.system(Message::Sessions { asked, sessions });
                });
            }
            Effect::Suspend => self.suspend(&mut session.app)?,
            Effect::Redraw => self.screen.forget(),
            Effect::FindFiles { asked, query } => session.finder.ask(asked, query),
            Effect::Drop { text, paths } => read_dropped(&session.inbox, text, paths, self.draws_pictures),
            Effect::FindPaths { asked, folder, word } => {
                let inbox = session.inbox.clone();
                thread::spawn(move || {
                    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
                    let folder = folder.unwrap_or_else(|| ".".into());
                    let paths = own::paths(&folder, home.as_deref().map(Path::new), &word);
                    inbox.system(Message::Paths { asked, paths });
                });
            }
            Effect::Remember { text, is_own } => self.remember(&session.app, text, is_own),
            Effect::Copy { text, what } => copy(&session.inbox, text, what),
            Effect::Open(address) => open_address(&session.inbox, address),
            Effect::Save { key, value } => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || {
                    let said = match host.save(key, &value) {
                        Ok(()) => format!("{value}, from now on"),
                        Err(why) => format!("{value}, for this session: {why}"),
                    };
                    inbox.system(Message::Said(said));
                });
            }
            Effect::Changes(since) => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || {
                    let found = host.changes(&since);
                    inbox.system(Message::Changes { since, found });
                });
            }
            Effect::SaveKey { key, action } => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || {
                    let old = host.shortcuts();
                    let new = shortcuts::with(&old, &key, action)
                        .and_then(|text| host.save_shortcuts(&text).map(|()| text));
                    inbox.system(match new {
                        Ok(text) => Message::Shortcuts(text, Some(format!("{key} is {action} from now on"))),
                        Err(why) => Message::Shortcuts(old, Some(format!("{key} was not kept: {why}"))),
                    });
                });
            }
            Effect::TakeClipboard => {
                let (inbox, draws) = (session.inbox.clone(), self.draws_pictures);
                thread::spawn(move || {
                    inbox.system(match clipboard::take() {
                        clipboard::Taken::Picture(bytes) => {
                            let files = Some(vec![attach::picture("from the clipboard", &bytes, draws)]);
                            Message::Dropped { text: String::new(), files }
                        }
                        clipboard::Taken::Text(text) => Message::Pasted(text),
                        clipboard::Taken::Nothing(why) => Message::Said(why),
                    });
                });
            }
            Effect::Server { name, order } => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || {
                    let said = host.server(&name, order).unwrap_or_else(|why| why);
                    inbox.system(Message::Said(said));
                });
            }
            Effect::ReadOutput { title, file } => {
                let inbox = session.inbox.clone();
                thread::spawn(move || {
                    let output = open::end_of_file(Path::new(&file));
                    inbox.system(Message::Output { title, output });
                });
            }
            Effect::GiveSecret { request_id, given } => {
                let given = given.map(|(Given(value), keep)| (value, keep));
                if let Err(why) = session.host.give_secret(&request_id, given) {
                    session.app.say(&why);
                }
            }
            Effect::ShowPicture(small) => {
                self.has_pictures = true;
                self.codes.extend(small.codes());
                self.is_dirty = true;
            }
            Effect::SaveLine(parts) => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || {
                    if let Err(why) = host.save_line(&parts) {
                        inbox.system(Message::Said(format!("Not kept: {why}")));
                    }
                });
            }
            Effect::WriteLine(wish) => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || {
                    inbox.system(host.write_line(&wish).map_or_else(Message::Said, Message::Words));
                });
            }
            Effect::FindThemes => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || inbox.system(Message::Themes(host.themes())));
            }
            Effect::Session(wish) => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || inbox.system(Message::Session(host.session(&wish))));
            }
            Effect::Status => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                thread::spawn(move || inbox.system(Message::Status(host.status())));
            }
            Effect::Trust(which) => {
                let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
                // It reads and writes files, and may start what was off.
                thread::spawn(move || inbox.system(Message::Trusted(host.trust(&which))));
            }
            Effect::Edit(text) => self.edit(&mut session.app, &text)?,
            Effect::Notify(text) => {
                self.codes.extend(notify::notice(&text, &variable));
                self.is_dirty = true;
            }
            // They are done before it gets here.
            Effect::Quit
            | Effect::Switch(_)
            | Effect::Visit(_)
            | Effect::Go(_)
            | Effect::GoToNext
            | Effect::GoBack
            | Effect::StopOther(_) => {}
        }
        Ok(())
    }

    /// How long nothing needs to happen, if nothing arrives.
    fn wait(&self, started: Instant) -> Option<Duration> {
        let now = self.clock.now();
        let from_now = |at: u64| Duration::from_millis(at.saturating_sub(now));
        let frame = (self.is_dirty && self.writer.is_free()).then(|| match self.drawn_at {
            Some(at) => FRAME.saturating_sub(at.elapsed()),
            None => PATIENCE.saturating_sub(started.elapsed()),
        });
        [self.parser.deadline().map(from_now), self.wakes_at.map(from_now), frame].into_iter().flatten().min()
    }

    fn may_draw(&self, started: Instant) -> bool {
        self.writer.is_free()
            && match self.drawn_at {
                Some(at) => at.elapsed() >= FRAME,
                None => !self.parser.expects_answers || started.elapsed() >= PATIENCE,
            }
    }

    fn handle(&mut self, sessions: &mut Sessions, batches: Vec<Batch>) -> io::Result<Option<Ended>> {
        let now = self.clock.now();
        // Time alone changes clocks and lets questions take answers.
        self.is_dirty |= self.wakes_at.is_some_and(|at| at <= now);
        let mut events = Vec::new();
        for (number, batch) in batches.into_iter().enumerate() {
            for mut bytes in batch.bytes {
                if std::mem::take(&mut self.is_first_read) {
                    drop_early_enter(&mut bytes);
                }
                let reports = self.parser.feed(&bytes, now);
                self.reports(sessions.front(), reports);
            }
            for message in batch.system {
                match message {
                    Message::Written => sessions.front().app.shown(),
                    Message::Resized => self.is_dirty = true,
                    Message::Continued => {
                        self.screen.forget();
                        self.refresh();
                    }
                    Message::Suspend => self.suspend(&mut sessions.front().app)?,
                    Message::Signal(signal) => return Ok(Some(Ended::Signal(signal))),
                    Message::Gone => return Ok(Some(Ended::Gone)),
                    Message::Codes(codes) => {
                        self.codes.extend(codes);
                        self.is_dirty = true;
                    }
                    message => {
                        // One that was closed has nothing to say any more.
                        if let Some(session) = sessions.get(number) {
                            tell(session, message);
                            self.is_dirty = true;
                        }
                    }
                }
            }
            if let Some(session) = sessions.get(number) {
                session.is_over |= batch.closed;
                // The one on the screen comes first.
                let is_front = sessions.is_front(number);
                self.is_dirty |= is_front && !batch.events.is_empty();
                events.push((!is_front, number, batch.events));
            }
        }
        let late = self.parser.tick(now);
        self.reports(sessions.front(), late);
        events.sort_by_key(|(is_hidden, ..)| *is_hidden);
        let begun = Instant::now();
        for (_, number, mut events) in events {
            let Some(session) = sessions.get(number) else { continue };
            while begun.elapsed() <= SLICE
                && let Some(event) = events.pop_front()
            {
                session.app.event(event);
            }
            if !events.is_empty() {
                session.inbox.give_back(events);
                self.has_backlog = true;
            }
        }
        let is_over = sessions.front().is_over && !self.has_backlog;
        Ok((is_over && self.writer.is_free() && !self.is_dirty).then_some(Ended::Left))
    }

    fn reports(&mut self, session: &mut Session, reports: Vec<Report>) {
        for report in reports {
            self.is_dirty = true;
            match report {
                Report::Input(input) => {
                    if let Input::Focus(is_front) = input {
                        session.host.in_front(is_front);
                    }
                    if input == Input::Focus(true) {
                        // While we were in the back the theme may have changed, or another
                        // terminal been attached.
                        self.refresh();
                        read_shortcuts(session);
                    }
                    session.app.input(input);
                }
                Report::Answer(answer) => self.answer(answer),
            }
        }
    }

    fn answer(&mut self, answer: Answer) {
        match answer {
            Answer::Text(color) => self.ground.0 = Some(color),
            Answer::Paper(color) => self.ground.1 = Some(color),
            Answer::Keyboard => self.parser.has_keyboard_protocol = true,
            Answer::WholeFrames => self.abilities.whole_frames = true,
            Answer::SchemeChanged => self.codes.extend_from_slice(modes::COLOR_QUESTIONS),
            Answer::Attributes => self.parser.expects_answers = false,
            Answer::Cursor(row) => {
                if let Some(inline) = &mut self.inline {
                    inline.cursor(row, &self.screen);
                }
            }
            Answer::Name(_) => {}
        }
        self.mix_colors();
    }

    fn mix_colors(&mut self) {
        let ground = self.ground.0.zip(self.ground.1).map(|(text, paper)| Ground { text, paper });
        let theme = Theme::wanted(&self.wish, self.depth, ground);
        if theme != self.theme {
            self.theme = theme;
            self.screen.forget();
        }
    }

    /// Ask for the colors again, and set the modes again that others may have reset.
    fn refresh(&mut self) {
        if self.kind.is_modern() {
            self.codes.extend_from_slice(&self.kind.refresh());
            self.codes.extend_from_slice(modes::COLOR_QUESTIONS);
            self.is_dirty = true;
        }
    }

    /// The first frame doesn't wait for a file.
    fn read_history(&self, session: &Session) {
        let Some(path) = self.history.clone() else { return };
        let (folder, inbox) = (session.app.folder().to_owned(), session.inbox.clone());
        thread::spawn(move || inbox.system(Message::History(history::read(&path, &folder))));
    }

    fn remember(&self, app: &App, text: String, is_own: bool) {
        let Some(path) = self.history.clone() else { return };
        let folder = app.folder().to_owned();
        // A full disk costs the history, not the work.
        thread::spawn(move || history::add(&path, &folder, &text, is_own));
    }

    /// The editor gets the whole terminal. Meanwhile everything else goes on, and what
    /// arrives is shown afterwards.
    fn edit(&mut self, app: &mut App, text: &str) -> io::Result<()> {
        self.writer.wait_until_free(Duration::from_millis(200));
        self.system.pause();
        system::restore();
        let result = editor::edit(text);
        self.system.resume()?;
        self.parser.forget();
        self.screen.forget();
        self.is_dirty = true;
        self.refresh();
        app.edited(result);
        Ok(())
    }

    /// The window's title, when it changed.
    fn show_title(&mut self, app: &App) {
        let title = app.title();
        if title != self.title && self.kind.is_modern() {
            self.codes.extend(notify::title(&title));
            self.title = title;
        }
    }

    fn suspend(&mut self, app: &mut App) -> io::Result<()> {
        self.writer.wait_until_free(Duration::from_millis(200));
        if self.system.suspend()? {
            self.parser.forget();
            self.screen.forget();
            self.is_dirty = true;
            self.refresh();
        } else {
            app.say("Nothing could wake it up again from here, so it goes on");
        }
        Ok(())
    }

    /// Only what isn't part of the picture. The picture stays to be drawn.
    fn write_codes(&mut self) {
        self.drawn_at = Some(Instant::now());
        if !self.codes.is_empty() {
            self.writer.write(std::mem::take(&mut self.codes));
        }
    }

    fn draw(&mut self, app: &mut App) {
        let (cols, rows) = self.system.size();
        if self.inline.as_mut().is_some_and(|inline| inline.is_waiting((cols, rows), &mut self.codes)) {
            // Asked, and drawn as soon as the answer is here.
            return self.write_codes();
        }
        self.screen.resize(cols, rows);
        if app.colors() != self.wish {
            self.wish = app.colors();
            self.mix_colors();
        }
        let mut frame = std::mem::take(&mut self.codes);
        match &mut self.inline {
            Some(inline) => inline.draw(app, &mut self.screen, &self.theme, self.abilities, &mut frame),
            None => {
                app.draw(&mut self.screen);
                self.screen.flush(&self.theme, self.abilities, &mut frame);
            }
        }
        self.is_dirty = false;
        self.drawn_at = Some(Instant::now());
        if frame.is_empty() {
            app.shown();
        } else {
            self.writer.write(frame);
        }
    }
}

/// Something for one session, wherever it stands.
fn tell(session: &mut Session, message: Message) {
    let app = &mut session.app;
    match message {
        Message::Named(id) => session.id = Some(id),
        Message::Stored(stored) => app.set_stored(stored),
        Message::Themes(files) => app.set_themes(&files),
        Message::Words(words) => app.send_words(words),
        Message::Output { title, output } => app.show_output(&title, output),
        Message::Found { asked, files, is_first } => {
            app.found(asked, files, is_first);
        }
        Message::Sessions { asked, sessions } => {
            app.found_sessions(asked, sessions);
        }
        Message::Paths { asked, paths } => {
            app.found_paths(asked, paths);
        }
        Message::History(earlier) => app.set_history(earlier),
        Message::Models(models) => {
            app.set_models(models);
        }
        Message::Look(look) => {
            app.set_look(look);
        }
        Message::Preview { request_id, path, change } => {
            app.preview(request_id, &path, &change);
        }
        Message::Changes { since, found } => {
            app.show_changes(&since, found);
        }
        Message::Shortcuts(text, said) => {
            // Read again whenever the window comes to the front, and seldom different.
            if text != session.shortcuts {
                app.set_shortcuts(&text);
                session.shortcuts = text;
            }
            if let Some(said) = said {
                app.say(&said);
            }
        }
        Message::Pasted(text) => app.clipboard(text),
        Message::Commands(commands) => app.set_commands(commands),
        Message::StatusLine(text) => {
            app.set_status_line(&text);
        }
        Message::Servers(servers) => app.set_servers(servers),
        Message::WithoutSandbox => app.without_sandbox(),
        Message::Session(reply) => app.session_replied(reply),
        Message::Status(more) => {
            app.show_status(&more);
        }
        Message::Held(held) => {
            app.hold(held);
        }
        Message::Trusted(result) => {
            app.trusted(result);
        }
        Message::Said(text) => {
            app.say(&text);
        }
        Message::Dropped { text, files } => {
            app.dropped(&text, files);
        }
        Message::Copied { what, how } => {
            app.copied(&what, &how);
        }
        // They are for the window, and it has taken them.
        Message::Written
        | Message::Resized
        | Message::Continued
        | Message::Suspend
        | Message::Signal(_)
        | Message::Gone
        | Message::Codes(_) => {}
    }
}

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn read_shortcuts(session: &Session) {
    let (host, inbox) = (Arc::clone(&session.host), session.inbox.clone());
    thread::spawn(move || inbox.system(Message::Shortcuts(host.shortcuts(), None)));
}

fn read_dropped(inbox: &Inbox, text: String, paths: Vec<String>, draws: bool) {
    let inbox = inbox.clone();
    thread::spawn(move || {
        let files = attach::read(&paths, draws);
        inbox.system(Message::Dropped { text, files });
    });
}

fn open_address(inbox: &Inbox, address: String) {
    let inbox = inbox.clone();
    thread::spawn(move || {
        let said = open::open(&address);
        inbox.system(Message::Said(said));
    });
}

fn copy(inbox: &Inbox, text: String, what: String) {
    let inbox = inbox.clone();
    thread::spawn(move || {
        let write = |bytes: &[u8]| {
            inbox.system(Message::Codes(bytes.to_vec()));
            Ok(())
        };
        let how = clipboard::copy(&text, write);
        inbox.system(Message::Copied { what, how });
    });
}

/// Typed before the keyboard was ours: Enter came as a line feed. The text is kept, but not the
/// Enter, because nobody saw a prompt when it was pressed. Answers of the terminal may follow
/// in the same read.
fn drop_early_enter(bytes: &mut Vec<u8>) {
    let typed = bytes.iter().position(|byte| *byte == 0x1b).unwrap_or(bytes.len());
    if typed > 1 && bytes[typed - 1] == b'\n' {
        bytes.remove(typed - 1);
    }
}

/// Milliseconds since 1970 that never go back.
struct Clock {
    started: Instant,
    base: u64,
}

impl Clock {
    fn start() -> Self {
        let base = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        Self { started: Instant::now(), base: u64::try_from(base).unwrap_or(0) }
    }

    fn now(&self) -> u64 {
        self.base + u64::try_from(self.started.elapsed().as_millis()).unwrap_or(0)
    }
}

/// Writes one frame at a time on a thread of its own, so that a slow terminal stops nothing.
/// A new frame is only made when the last one is out, and then shows the newest state.
struct Writer {
    shared: Arc<(Mutex<Slot>, Condvar)>,
}

#[derive(Default)]
struct Slot {
    frame: Option<Vec<u8>>,
    is_busy: bool,
    stop: bool,
}

impl Writer {
    fn start(inbox: &Inbox) -> io::Result<Self> {
        let shared = Arc::new((Mutex::new(Slot::default()), Condvar::new()));
        let (mine, inbox) = (Arc::clone(&shared), inbox.clone());
        thread::Builder::new().name("writer".into()).spawn(move || {
            let (slot, changed) = &*mine;
            loop {
                let mut guard = slot.lock().unwrap_or_else(PoisonError::into_inner);
                let frame = loop {
                    if guard.stop {
                        return;
                    }
                    if let Some(frame) = guard.frame.take() {
                        break frame;
                    }
                    guard = changed.wait(guard).unwrap_or_else(PoisonError::into_inner);
                };
                drop(guard);
                if system::is_active() && system::write_all(&frame).is_err() {
                    return inbox.system(Message::Gone);
                }
                // Said once, right after the frame: a new one may be here a moment later.
                slot.lock().unwrap_or_else(PoisonError::into_inner).is_busy = false;
                changed.notify_all();
                inbox.system(Message::Written);
            }
        })?;
        Ok(Self { shared })
    }

    fn is_free(&self) -> bool {
        !self.shared.0.lock().unwrap_or_else(PoisonError::into_inner).is_busy
    }

    fn write(&self, frame: Vec<u8>) {
        let mut slot = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        (slot.frame, slot.is_busy) = (Some(frame), true);
        self.shared.1.notify_all();
    }

    fn wait_until_free(&self, most: Duration) {
        let slot = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.shared.1.wait_timeout_while(slot, most, |slot| slot.is_busy));
    }

    fn stop(&self) {
        self.wait_until_free(Duration::from_millis(100));
        self.shared.0.lock().unwrap_or_else(PoisonError::into_inner).stop = true;
        self.shared.1.notify_all();
    }
}

/// A serial line or a container may not know its size.
fn or_default_size(size: Option<(usize, usize)>) -> (usize, usize) {
    let from = |name: &str| std::env::var(name).ok()?.parse().ok().filter(|count| *count > 0);
    let (cols, rows) = size.unwrap_or((0, 0));
    (
        if cols > 0 { cols } else { from("COLUMNS").unwrap_or(80) },
        if rows > 0 { rows } else { from("LINES").unwrap_or(24) },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(variables: &[(&str, &str)]) -> Setup {
        Setup::new(&|name| {
            variables
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
                .unwrap_or_default()
        })
    }

    /// TUI-282
    #[test]
    fn an_early_enter_is_dropped_also_in_front_of_an_answer() {
        for (given, wanted) in [
            ("fix the bug\n", "fix the bug"),
            ("fix the bug\n\x1b[?62c", "fix the bug\x1b[?62c"),
            ("a\nb\n", "a\nb"),
            ("\x1b[?62c", "\x1b[?62c"),
            ("\n", "\n"),
            ("", ""),
        ] {
            let mut bytes = given.as_bytes().to_vec();
            drop_early_enter(&mut bytes);
            assert_eq!(String::from_utf8(bytes).unwrap(), wanted, "{given:?}");
        }
    }

    /// TUI-160, TUI-163, TUI-147, TUI-286
    #[test]
    fn the_environment_says_what_is_possible() {
        assert_eq!(setup(&[("TERM", "xterm-256color"), ("COLORTERM", "truecolor")]).depth, Depth::True);
        assert_eq!(
            setup(&[("TERM", "xterm-256color"), ("TERM_PROGRAM", "Apple_Terminal")]).depth,
            Depth::Many
        );
        assert_eq!(setup(&[("TERM", "xterm-ghostty")]).depth, Depth::True);
        assert_eq!(setup(&[("TERM", "linux")]).depth, Depth::Sixteen);
        for (value, depth) in [("1", Depth::None), ("", Depth::True), ("0", Depth::None)] {
            assert_eq!(setup(&[("TERM", "foot"), ("NO_COLOR", value)]).depth, depth, "NO_COLOR={value}");
        }
        assert!(!setup(&[("TERM", "linux")]).links && !setup(&[]).links);
        assert!(!setup(&[("TERM", "xterm-256color"), ("VTE_VERSION", "4600")]).links);
        assert!(setup(&[("TERM", "xterm-256color"), ("VTE_VERSION", "7600")]).links);
    }
}
