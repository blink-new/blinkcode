//! The real terminal: its modes, its keys, and the loop between it and the screen.

mod clipboard;
mod door;
mod editor;
mod finder;
mod inbox;
mod inline;
mod modes;
mod notify;
mod open;
mod parser;
mod saver;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::{
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use blinkcode_protocol::{Command, PermissionMode};

pub use clipboard::{Copied, base64};
pub use door::{Door, Entrance};
use finder::Finder;
pub use finder::Host;
use inbox::{Batch, Message};
pub use inbox::{Inbox, Message as Arrived, keep_end};
use inline::Inline;
use modes::Kind;
use parser::{Answer, Parser, Report};
use saver::Saver;
pub(crate) use system::columns;
#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

pub use system::window;

use crate::{
    Abilities, App, Depth, Ground, Look, Rgb, Screen, Sight, SignedIn, Theme, Waits,
    app::{Effect, key_name},
    attach,
    composer::Kept,
    drafts, history,
    input::Input,
    look::foot::effort_name,
    own, shortcuts, small,
    theme::Wish,
    words::Words,
};

/// The shortest time between two frames. While text streams in, a word waits half of it on
/// average, and every frame costs work.
const FRAME: Duration = Duration::from_millis(14);
/// So long a list waits for files that are read for it.
const LONGEST_LOOK: Duration = Duration::from_secs(5);
/// How long the first frame waits for the terminal to say its colors.
const PATIENCE: Duration = Duration::from_millis(30);
/// A line that takes longer for a frame is a slow one.
const SLOW: Duration = Duration::from_millis(60);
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
    pub host: Arc<dyn Host>,
}

/// Nothing to ask.
struct Nobody;

impl Host for Nobody {}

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
        Self {
            term,
            depth,
            links,
            pictures: small::can_draw(variable),
            log: None,
            history: None,
            inline: false,
            no_mouse: false,
            host: Arc::new(Nobody),
        }
    }
}

/// How many events this terminal sends when the wheel turns by one notch. Ghostty multiplies them by
/// `mouse-scroll-multiplier`, which is 3 for a wheel, and sends one for each line of a trackpad. The others send one, or
/// more only when the wheel turns fast. In tmux the name is that of tmux, and nobody can tell what is around it.
fn events_for_a_notch(name: &str) -> usize {
    if name.to_ascii_lowercase().starts_with("ghostty") { 3 } else { 1 }
}

/// Why the screen closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The person left, or the engine closed the inbox.
    Left,
    /// The person wants to go on with that session, or to begin a new one. What they wrote since comes along.
    Switched {
        session: Option<String>,
        draft: Words,
        /// What waited behind the command that leads there.
        later: Vec<Waits>,
        /// The next one is on the same screen.
        look: Look,
        /// What stands on it.
        mode: PermissionMode,
    },
    /// Go on with the same session on another model. The draft comes along, and `goes_on` says that
    /// the last prompt still waits for its answer.
    Elsewhere { draft: Words, goes_on: bool, look: Look },
    /// The program was told to end. Save, then call [`end_by`].
    Signal(i32),
    /// The window is gone.
    Gone,
}

fn elsewhere(app: &App) -> Ended {
    let (draft, goes_on) = app.left_behind();
    Ended::Elsewhere { draft, goes_on, look: app.look() }
}

/// The large name of the first screen has moved.
static HAS_MOVED: AtomicBool = AtomicBool::new(false);

/// Typed while one session ended, and not read yet by the next.
static TYPED: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// End the program the way this signal would have.
pub fn end_by(signal: i32) -> ! {
    system::end_by(signal)
}

/// Runs the screen until the person leaves. The terminal is as it was when this returns, and
/// also after a panic or a signal.
pub fn run(mut app: App, setup: &Setup, inbox: &Inbox, mut send: impl FnMut(Command)) -> io::Result<Ended> {
    if setup.term == "dumb" {
        return Err(io::Error::other("this terminal (TERM=dumb) can't show a screen. --plain works in it"));
    }
    restore_after_a_panic();
    let kind = match Kind::of(&setup.term) {
        Kind::Modern if setup.inline => Kind::Inline,
        kind => kind,
    };
    modes::leave_out_mouse(setup.no_mouse);
    let typed = std::mem::take(&mut *TYPED.lock().unwrap_or_else(PoisonError::into_inner));
    if !typed.is_empty() {
        inbox.bytes(&typed);
    }
    let system = system::System::open(kind, setup.log.as_deref(), inbox)?;
    let (cols, rows) = system.size();
    if kind == Kind::Inline {
        app.set_inline();
    }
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
        draws_pictures: setup.pictures && matches!(setup.depth, Depth::Many | Depth::True),
        has_pictures: false,
        saver: Saver::start(),
        finder: Finder::new(Arc::clone(&setup.host), inbox),
        host: Arc::clone(&setup.host),
        shortcuts: String::new(),
        history: setup.history.clone(),
        title: String::new(),
        cursor_color: None,
        codes: Vec::new(),
        inline: (kind == Kind::Inline).then(Inline::begin),
        asked: VecDeque::new(),
        questions: 0,
        answers: false,
    };
    window.read_history(&app);
    window.read_shortcuts();
    let (host, models) = (Arc::clone(&setup.host), inbox.clone());
    thread::spawn(move || {
        host.models(&mut |known, more_come| {
            models.system(Message::Models(known, more_come));
        });
    });
    let (host, ideas) = (Arc::clone(&setup.host), inbox.clone());
    thread::spawn(move || {
        host.idea().into_iter().for_each(|idea| ideas.system(Message::Idea(idea)));
        host.tips().into_iter().for_each(|tips| ideas.system(Message::Tips(tips)));
    });
    app.set_unwanted(setup.host.unwanted());
    // Once in the life of the program, where there are colors for it.
    let is_first = !HAS_MOVED.swap(true, Ordering::SeqCst);
    app.let_name_move(is_first && kind == Kind::Modern && matches!(setup.depth, Depth::Many | Depth::True));
    if cfg!(target_os = "macos") {
        app.without_alt();
    }
    let result = window.run(&mut app, &mut send);
    if let Some(inline) = window.inline.take() {
        // Everything stays where it can be read, and the shell goes on below it.
        window.writer.wait_until_free(Duration::from_millis(500));
        let end = inline.end(&mut app, &window.screen, &window.theme, window.abilities);
        let _ = system::write_all(&end);
    }
    if window.has_pictures {
        window.writer.wait_until_free(Duration::from_millis(500));
        let _ = system::write_all(small::FORGET_ALL);
    }
    window.writer.stop();
    let goes_on = matches!(result, Ok(Ended::Switched { .. } | Ended::Elsewhere { .. }));
    let mut typed = window.parser.take_rest();
    typed.extend(system.close(inbox, goes_on));
    if goes_on {
        *TYPED.lock().unwrap_or_else(PoisonError::into_inner) = typed;
    }
    window.saver.finish();
    result
}

fn restore_after_a_panic() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // The release build aborts right after this, so no destructor will ever run.
            let was_active = system::is_active();
            // A second panic in here ends the program at once.
            #[cfg(debug_assertions)]
            if std::env::var("BLINKCODE_TEST_BREAKS").is_ok_and(|asked| asked.contains("giving-back")) {
                panic!("broken on purpose");
            }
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
    saver: Saver,
    finder: Finder,
    host: Arc<dyn Host>,
    history: Option<PathBuf>,
    /// The file with the person's own keys, as it was read last.
    shortcuts: String,
    title: String,
    /// The color we gave the cursor. `None` is the terminal's own.
    cursor_color: Option<Rgb>,
    /// Codes that aren't part of the picture. They go out in front of the next frame: written
    /// beside it they could land in the middle of one.
    codes: Vec<u8>,
    inline: Option<Inline>,
    /// What we asked the terminal and it hasn't answered yet, the oldest first.
    asked: VecDeque<Asked>,
    /// How often we asked for a proof.
    questions: usize,
    /// It says where its cursor is. One that doesn't leaves only the clock.
    answers: bool,
}

/// What an answer of the terminal proves. It stands behind every key that was pressed before, also on a
/// line that was dead for a while, where no clock of ours can tell when a key was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Proof {
    /// Whoever sits there can see it.
    Seen(Sight),
    /// Every key from before this time has been handled.
    NoKeys(u64),
}

/// The cursor is put somewhere else for a moment, and the terminal says where it is. Another place each
/// time says which question an answer belongs to, also after one that got lost.
struct Asked {
    what: What,
    at: Instant,
}

enum What {
    /// With row and column, counted from 0.
    Proof(Proof, (usize, usize)),
    /// Where the part that changes stands now, in the terminal's own scrollback.
    Top,
    /// The same, and it is too late for it: something was drawn since then.
    Late,
}

impl Asked {
    fn is_for(&self, wanted: Proof) -> bool {
        matches!(&self.what, What::Proof(proof, _) if *proof == wanted)
    }

    fn is_at(&self, wanted: (usize, usize)) -> bool {
        matches!(&self.what, What::Proof(_, place) if *place == wanted)
    }
}

/// So long the terminal's own scrollback waits for an answer from a terminal that answers, also over a slow line.
const PATIENCE_INLINE: Duration = Duration::from_secs(1);
/// An answer that hasn't come by then is lost.
const LOST: Duration = Duration::from_secs(5);

/// A program that had the terminal meanwhile may have taken the answer.
const ASK_AGAIN: Duration = Duration::from_secs(2);
/// More are only open when the answers get lost.
const MOST_ASKED: usize = 16;

impl Window<'_> {
    fn run(&mut self, app: &mut App, send: &mut dyn FnMut(Command)) -> io::Result<Ended> {
        let started = Instant::now();
        if self.inline.is_some() {
            self.asked.push_back(Asked { what: What::Top, at: started });
            system::write_all(inline::QUESTION)?;
        }
        if self.kind.is_modern() {
            self.parser.expects_answers = true;
            system::write_all(if self.inline.is_some() {
                modes::QUESTIONS_INLINE
            } else {
                modes::QUESTIONS
            })?;
        }
        loop {
            self.wakes_at = app.wakes_at();
            let asks_in = self.asks_in(app);
            // The question goes out with a frame, even with one in which nothing is new.
            self.is_dirty |= asks_in == Some(Duration::ZERO);
            let asks_in = asks_in.filter(|wait| !wait.is_zero());
            // With a frame to come anyway, what arrives until then is drawn with it.
            let collects = self.is_dirty && !std::mem::take(&mut self.has_backlog);
            let wait = [self.wait(started), asks_in].into_iter().flatten().min();
            let batch = self.inbox.take(wait, collects);
            let now = self.clock.now();
            // A question takes an answer only from somebody who had the time to read it. When the
            // program stood still for a while, a key from before that may still be on its way.
            let is_time = app.arms_at().is_some_and(|at| at <= now);
            app.set_time_before_keys(now);
            if is_time && !self.answers && !self.has_keys(&batch) {
                app.settle(now);
                self.is_dirty = true;
            }
            if let Some(ended) = self.handle(app, batch)? {
                self.keep_line(app);
                return Ok(ended);
            }
            app.take_commands().into_iter().for_each(&mut *send);
            for effect in app.take_effects() {
                match effect {
                    Effect::Quit => return Ok(Ended::Left),
                    Effect::Switch(session) => {
                        let (draft, _) = app.left_behind();
                        let later = app.rest_of_line();
                        let (look, mode) = (app.look(), app.mode());
                        return Ok(Ended::Switched { session, draft, later, look, mode });
                    }
                    Effect::Session(wish) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::Session(host.session(&wish))));
                    }
                    Effect::FindSessions { asked, query, everywhere } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            let sessions = host.sessions(&query, everywhere);
                            inbox.system(Message::Sessions { asked, sessions });
                        });
                    }
                    Effect::FindReviews { asked, query } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            let sessions = host.reviews(&query);
                            inbox.system(Message::Sessions { asked, sessions });
                        });
                    }
                    Effect::Suspend => self.suspend(app)?,
                    Effect::Redraw => self.screen.forget(),
                    Effect::FindFiles { asked, query } => self.finder.ask(asked, query),
                    Effect::Drop { whose, text, paths } => self.read_dropped(whose, text, paths),
                    Effect::FindPaths { asked, folder, word } => {
                        let inbox = self.inbox.clone();
                        thread::spawn(move || {
                            let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
                            let folder = folder.unwrap_or_else(|| ".".into());
                            let paths = own::paths(&folder, home.as_deref().map(Path::new), &word);
                            inbox.system(Message::Paths { asked, paths });
                        });
                    }
                    Effect::Remember { words, is_own } => self.remember(app, words, is_own),
                    Effect::KeepDraft { name, draft } => self.keep_draft(app, name, draft),
                    Effect::DropDraft(name) => {
                        self.write_beside_history(move |path| drafts::drop_one(path, &name));
                    }
                    Effect::Copy { text, what } => clipboard::copy_beside(self.inbox, text, what),
                    Effect::Open(address) => self.open(address),
                    Effect::Save { key, value } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        let wish = app.wish();
                        self.saver.add(move || {
                            inbox.system(match host.save(key, &value) {
                                Ok(()) => Message::Saved { said: format!("{value}, from now on"), wish },
                                Err(why) => Message::Said(format!("{value}, for this session: {why}")),
                            });
                        });
                    }
                    Effect::KeepChoice { choices, said } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        let wish = app.wish();
                        self.saver.add(move || {
                            let said = match host.keep_choice(&choices) {
                                Ok(None) => format!("{said}, also for new sessions"),
                                Ok(Some(others)) => format!("{said}, for this session. {others}"),
                                // Whatever else was said since.
                                Err(why) => {
                                    return inbox
                                        .system(Message::Said(format!("{said}, for this session: {why}")));
                                }
                            };
                            inbox.system(Message::Saved { said, wish });
                        });
                    }
                    Effect::OwnLevel { stays } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        let wish = app.wish();
                        self.saver.add(move || {
                            let said = match host.keep_choice(&[("effort", None)]) {
                                Ok(None) => "New sessions think as long as their model does by itself".into(),
                                Ok(Some(others)) => others,
                                Err(why) => why,
                            };
                            let said = format!("{said}. This one stays at {}", effort_name(stays));
                            inbox.system(Message::Saved { said, wish });
                        });
                    }
                    Effect::ReadOutput { call, file } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            let read = host.output(&file);
                            inbox.system(Message::Output { call, read });
                        });
                    }
                    Effect::ReadEnds { files, most } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            let read = files.into_iter().map(|(id, file)| (id, host.end_of(&file, most)));
                            inbox.system(Message::Ends(read.collect()));
                        });
                    }
                    Effect::Changes(since) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            let found = host.changes(&since);
                            inbox.system(Message::Changes { since, found });
                        });
                    }
                    Effect::Others(ours) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::Others(host.others(&ours))));
                    }
                    Effect::SaveKey { key, action } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        self.saver.add(move || {
                            let old = host.shortcuts();
                            let new = shortcuts::with(&old, &key, action)
                                .and_then(|text| host.save_shortcuts(&text).map(|()| text));
                            inbox.system(match new {
                                Ok(text) => {
                                    let said = format!("From now on {key}: {}", key_name(action));
                                    Message::Shortcuts(text, Some(said))
                                }
                                Err(why) => {
                                    Message::Shortcuts(old, Some(format!("{key} was not kept: {why}")))
                                }
                            });
                        });
                    }
                    Effect::ResetKeys => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        self.saver.add(move || {
                            let old = host.shortcuts();
                            let (now, said) = match shortcuts::has_own(&old) {
                                Ok(false) => (old, "You have no keys of your own".to_owned()),
                                Err(why) => (old, format!("Nothing was reset: {why}")),
                                Ok(true) => match host.reset_shortcuts() {
                                    Ok(place) => (
                                        String::new(),
                                        format!(
                                            "Your keys are as they were at first. The old ones are in {place}"
                                        ),
                                    ),
                                    Err(why) => (old, format!("Nothing was reset: {why}")),
                                },
                            };
                            inbox.system(Message::Shortcuts(now, Some(said)));
                        });
                    }
                    Effect::SaveLine(parts) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        self.saver.add(move || {
                            if let Err(why) = host.save_line(&parts) {
                                inbox.system(Message::Said(format!("Not kept: {why}")));
                            }
                        });
                    }
                    Effect::WriteLine(wish) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            inbox.system(host.write_line(&wish).map_or_else(Message::Said, Message::Words));
                        });
                    }
                    Effect::FindThemes => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        let (tell, told) = std::sync::mpsc::channel();
                        thread::spawn(move || tell.send(host.themes()));
                        // A folder on a disk that is away never answers, and somebody may have pressed Enter.
                        thread::spawn(move || {
                            let found = told.recv_timeout(LONGEST_LOOK).unwrap_or_default();
                            inbox.system(Message::Themes(found));
                        });
                    }
                    Effect::ShowPicture(small) => {
                        self.has_pictures = true;
                        self.codes.extend(small.codes());
                        self.is_dirty = true;
                    }
                    Effect::TakeClipboard(whose) => {
                        let (inbox, draws) = (self.inbox.clone(), self.draws_pictures);
                        thread::spawn(move || {
                            inbox.system(match clipboard::take() {
                                clipboard::Taken::Picture(bytes) => {
                                    let files =
                                        Some(vec![attach::picture("from the clipboard", &bytes, draws)]);
                                    Message::Dropped { whose, text: String::new(), files }
                                }
                                clipboard::Taken::Text(text) => Message::Pasted { whose, text },
                                clipboard::Taken::Nothing(why) => Message::Said(why),
                            });
                        });
                    }
                    Effect::Server { name, order } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            inbox.system(Message::ServersSaid(host.server(&name, order)));
                        });
                    }
                    Effect::MoreServers => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::MoreServers(host.more_servers())));
                    }
                    Effect::AddServers(which) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            inbox.system(Message::ServersSaid(host.take_servers(&which)));
                        });
                    }
                    Effect::Usage { days } => {
                        // It is in memory, and stands in the first frame of the page.
                        if let Some(known) = self.host.known_usage().filter(|_| days) {
                            app.knew_usage(known);
                        }
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || host.usage(days, &|news| inbox.system(Message::Usage(news))));
                    }
                    Effect::Tip(crate::tips::News::Asks) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        self.saver.add(move || inbox.system(Message::MayAsk(host.may_ask_for_star())));
                    }
                    Effect::Tip(news) => {
                        let host = Arc::clone(&self.host);
                        self.saver.add(move || host.keep_tip(&news));
                    }
                    Effect::CountUnwanted(count) => {
                        let host = Arc::clone(&self.host);
                        self.saver.add(move || host.keep_unwanted(count));
                    }
                    Effect::Favorite { model, is_on } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        self.saver.add(move || {
                            if let Err(why) = host.favorite(&model, is_on) {
                                inbox.say(why);
                            }
                        });
                    }
                    Effect::Changelog => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            inbox.system(Message::Show("What is new".to_owned(), host.changelog()));
                        });
                    }
                    Effect::Status => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::Status(host.status())));
                    }
                    Effect::Held => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::HeldNow(host.held())));
                    }
                    Effect::Settings => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        // After whatever is being written.
                        self.saver.add(move || inbox.system(Message::Settings(host.settings())));
                    }
                    Effect::Configure(change) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        self.saver.add(move || inbox.system(Message::Configured(host.configure(&change))));
                    }
                    Effect::Kinds => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::Kinds(host.kinds())));
                    }
                    Effect::Hooks => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::Hooks(host.hooks())));
                    }
                    Effect::ChangeRules(order) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        // It writes a file, and that is finished before the program ends.
                        self.saver.add(move || {
                            let result = host.change_rules(&order);
                            inbox.system(Message::RulesChanged(order, host.rules(), result));
                        });
                    }
                    Effect::Rules => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::Rules(host.rules())));
                    }
                    Effect::Trust(which) => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        // It reads and writes files, and may start what was off.
                        self.saver.add(move || inbox.system(Message::Trusted(host.trust(&which))));
                    }
                    Effect::SignIn => {
                        let result = self.with_the_terminal(app, |host| host.sign_in())?;
                        if matches!(result, Ok(Some(SignedIn::Anew))) {
                            return Ok(elsewhere(app));
                        }
                        app.signed_in(result);
                    }
                    Effect::Import => self.with_the_terminal(app, |host| host.import())?,
                    Effect::OtherModel { is_local } => {
                        match self.with_the_terminal(app, |host| host.other_model(is_local))? {
                            Ok(true) => return Ok(elsewhere(app)),
                            Ok(false) => app.say("Nothing was changed. /login asks again"),
                            Err(why) => app.say(&why),
                        }
                    }
                    Effect::LookAgain => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::LookedAgain(host.look_again())));
                    }
                    Effect::AcceptPayer => self.host.accept_payer(),
                    Effect::Debug => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.say(host.debug().unwrap_or_else(|why| why)));
                    }
                    Effect::SignOut => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            inbox.system(Message::Said(host.sign_out().unwrap_or_else(|why| why)));
                        });
                    }
                    Effect::FindHelp { kind, url } => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || inbox.system(Message::Help(host.help(kind, url))));
                    }
                    Effect::AwaitMoney => {
                        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
                        thread::spawn(move || {
                            if let Some(result) = host.await_money() {
                                inbox.system(Message::Money(result));
                            }
                        });
                    }
                    Effect::StopWaiting => self.host.stop_waiting(),
                    Effect::Edit(text) => self.edit(app, &text)?,
                    Effect::Notify(text) => {
                        let variable = |name: &str| std::env::var(name).unwrap_or_default();
                        self.codes.extend(notify::notice(&text, app.attention(), &variable));
                        self.is_dirty = true;
                    }
                }
            }
            if self.is_dirty && self.may_draw(started) {
                self.show_title(app);
                self.draw(app);
            }
        }
    }

    /// Something was pressed and isn't handled yet, wherever it is.
    fn has_keys(&self, batch: &Batch) -> bool {
        !batch.bytes.is_empty() || self.parser.is_waiting() || self.system.has_input(self.inbox)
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

    fn handle(&mut self, app: &mut App, batch: Batch) -> io::Result<Option<Ended>> {
        let Batch { bytes, system, mut events, closed, .. } = batch;
        // Time alone changes clocks and lets questions take answers.
        self.is_dirty |= !events.is_empty() || self.wakes_at.is_some_and(|at| at <= self.clock.now());
        for mut bytes in bytes {
            if std::mem::take(&mut self.is_first_read) {
                drop_early_enter(&mut bytes);
            }
            let reports = self.parser.feed(&bytes, self.clock.now());
            self.reports(app, reports);
        }
        let late = self.parser.tick(self.clock.now());
        self.reports(app, late);
        for message in system {
            match message {
                // When the terminal answers, that says more than that we wrote it.
                Message::Written if self.drawn_at.is_some_and(|at| at.elapsed() > SLOW) => {
                    // Over such a line movement would only get in the way of what is typed.
                    app.let_name_move(false);
                    if !self.answers {
                        app.shown();
                    }
                }
                Message::Written if !self.answers => app.shown(),
                Message::Written | Message::Page(..) => {}
                Message::Resized => self.is_dirty = true,
                Message::Continued => {
                    self.screen.forget();
                    self.take_back(app);
                }
                Message::Suspend => self.suspend(app)?,
                Message::Signal(signal) => return Ok(Some(Ended::Signal(signal))),
                Message::Gone => return Ok(Some(Ended::Gone)),
                Message::Found { asked, files, is_first } => {
                    app.found(asked, files, is_first);
                    self.is_dirty = true;
                }
                Message::Sessions { asked, sessions } => {
                    app.found_sessions(asked, sessions);
                    self.is_dirty = true;
                }
                Message::Themes(files) => {
                    app.set_themes(&files);
                    self.is_dirty = true;
                }
                Message::Words(words) => {
                    app.send_words(words);
                    self.is_dirty = true;
                }
                Message::Paths { asked, paths } => {
                    app.found_paths(asked, paths);
                    self.is_dirty = true;
                }
                Message::History(earlier) => {
                    app.set_history(earlier);
                    self.is_dirty = true;
                }
                Message::Models(models, more_come) => {
                    app.set_models(models, more_come);
                    self.is_dirty = true;
                }
                Message::Named(name) => {
                    app.set_name(&name);
                    self.is_dirty = true;
                }
                Message::Payer(payer) => {
                    app.set_payer(payer);
                    self.is_dirty = true;
                }
                Message::PaysIn(credits) => {
                    app.set_pays_in(credits);
                    self.is_dirty = true;
                }
                Message::Idea(idea) => {
                    app.suggest(&idea);
                    self.is_dirty = true;
                }
                Message::Tips(tips) => app.set_tips(tips),
                Message::MayAsk(may) => {
                    app.may_ask_for_star(may);
                    self.is_dirty = true;
                }
                Message::News(news) => {
                    app.set_news(&news);
                    self.is_dirty = true;
                }
                Message::Show(title, words) => {
                    app.open_words(&title, &words);
                    self.is_dirty = true;
                }
                Message::Look(look) => {
                    app.set_look(look);
                    self.is_dirty = true;
                }
                Message::PullRequest(pull) => {
                    app.set_pull_request(pull);
                    self.is_dirty = true;
                }
                Message::Branch(branch) => {
                    self.is_dirty |= app.set_branch(branch);
                }
                Message::WorkMayBeNew => app.work_may_be_new(),
                Message::Work(files, more) => {
                    self.is_dirty |= app.set_work(files, more);
                }
                Message::Others(others) => {
                    app.show_others(others);
                    self.is_dirty = true;
                }
                Message::Sandbox(sandbox) => {
                    app.set_sandbox(sandbox);
                    self.is_dirty = true;
                }
                Message::SetUp(notes) => {
                    app.set_up(notes);
                    self.is_dirty = true;
                }
                Message::ServerDown(words) => {
                    app.server_down(words);
                    self.is_dirty = true;
                }
                Message::Elsewhere(what, place) => {
                    app.others_have(what, place);
                    self.is_dirty = true;
                }
                Message::Preview { request_id, path, change, is_new } => {
                    app.preview(request_id, &path, &change, is_new);
                    self.is_dirty = true;
                }
                Message::Changes { since, found } => {
                    app.show_changes(&since, found);
                    self.is_dirty = true;
                }
                Message::KeysElsewhere(text) => {
                    if app.set_keys_elsewhere(text) {
                        app.set_shortcuts(&self.shortcuts);
                    }
                }
                Message::Shortcuts(text, said) => {
                    // Read again whenever the window comes to the front, and seldom different.
                    if text != self.shortcuts {
                        app.set_shortcuts(&text);
                        self.shortcuts = text;
                        self.is_dirty = true;
                    }
                    if let Some(said) = said {
                        app.say(&said);
                        self.is_dirty = true;
                    }
                }
                Message::Pasted { whose, text } => {
                    app.pasted(whose.as_deref(), text);
                    self.is_dirty = true;
                }
                Message::NoSession(needs_sign_in) => app.has_no_session(needs_sign_in),
                Message::Unread(unread) => app.set_unread(unread),
                Message::Commands(commands) => app.set_commands(commands),
                Message::Agents(kinds) => app.set_kinds(kinds),
                Message::Servers(servers) => {
                    app.set_servers(servers);
                    self.is_dirty = true;
                }
                Message::MoreServers(more) => {
                    app.set_more_servers(more);
                    self.is_dirty = true;
                }
                Message::ServersSaid(said) => {
                    app.servers_said(said);
                    self.is_dirty = true;
                }
                Message::StatusLine(text) => {
                    app.set_status_line(&text);
                    self.is_dirty = true;
                }
                Message::Status(more) => {
                    app.show_status(more);
                    self.is_dirty = true;
                }
                Message::Output { call, read } => {
                    app.output_is_read(&call, read);
                    self.is_dirty = true;
                }
                Message::Ends(ends) => {
                    app.ends_are_read(ends);
                    self.is_dirty = true;
                }
                Message::Usage(news) => {
                    app.learn_usage(news);
                    self.is_dirty = true;
                }
                Message::Settings(kept) => {
                    app.show_settings(kept);
                    self.is_dirty = true;
                }
                Message::Configured(result) => {
                    app.configured(result);
                    self.is_dirty = true;
                }
                Message::Kinds([own, ours]) => {
                    app.show_kinds(&own, &ours);
                    self.is_dirty = true;
                }
                Message::Hooks(hooks) => {
                    app.show_hooks(&hooks);
                    self.is_dirty = true;
                }
                Message::RulesChanged(order, rules, result) => {
                    app.rules_changed(order, rules, result);
                    self.is_dirty = true;
                }
                Message::Rules(rules) => {
                    app.show_rules(rules);
                    self.is_dirty = true;
                }
                Message::Held(held) => {
                    app.hold(held);
                    self.is_dirty = true;
                }
                Message::HeldNow(held) => {
                    app.ask_for_trust(held);
                    self.is_dirty = true;
                }
                Message::Session(reply) => {
                    app.session_replied(reply);
                    self.is_dirty = true;
                }
                Message::Trusted(result) => {
                    app.trusted(result);
                    self.is_dirty = true;
                }
                Message::Help(help) => {
                    app.help(help);
                    self.is_dirty = true;
                }
                Message::Trouble(help) => {
                    app.trouble(help);
                    self.is_dirty = true;
                }
                Message::LookedAgain(help) => {
                    app.looked_again(help);
                    self.is_dirty = true;
                }
                Message::Money(result) => {
                    app.money(result);
                    self.is_dirty = true;
                }
                Message::Codes(codes) => {
                    self.codes.extend(codes);
                    self.is_dirty = true;
                }
                Message::Saved { said, wish } => {
                    app.say_unless_newer(&said, wish);
                    self.is_dirty = true;
                }
                Message::Said(text) => {
                    app.say(&text);
                    self.is_dirty = true;
                }
                Message::SaidOnce(text) => {
                    app.say_once(&text);
                    self.is_dirty = true;
                }
                Message::Dropped { whose, text, files } => {
                    app.dropped(whose.as_deref(), &text, files);
                    self.is_dirty = true;
                }
                Message::Copied { what, how } => {
                    app.copied(&what, &how);
                    self.is_dirty = true;
                }
            }
        }
        let begun = Instant::now();
        while let Some(event) = events.pop_front() {
            app.event(event);
            if begun.elapsed() > SLICE {
                self.inbox.give_back(events);
                self.has_backlog = true;
                return Ok(None);
            }
        }
        Ok((closed && self.writer.is_free() && !self.is_dirty).then_some(Ended::Left))
    }

    fn reports(&mut self, app: &mut App, reports: Vec<Report>) {
        for report in reports {
            self.is_dirty = true;
            match report {
                Report::Input(input) => {
                    if let Input::Focus(is_front) = input {
                        self.host.in_front(is_front);
                    }
                    if input == Input::Focus(true) && app.is_away() {
                        // While we were in the back the theme may have changed, or another
                        // terminal been attached.
                        self.refresh();
                        self.read_shortcuts();
                    }
                    app.input(input);
                }
                Report::Answer(Answer::Cursor(row, col)) => self.cursor(app, (row, col)),
                Report::Answer(Answer::Name(name)) => app.set_wheel(events_for_a_notch(&name)),
                Report::Answer(answer) => {
                    if answer == Answer::Keyboard {
                        app.tells_ctrl_enter();
                    }
                    self.answer(answer);
                }
            }
        }
    }

    /// What has to be proved before a question can take an answer.
    fn unproved(&self, app: &App) -> Option<Proof> {
        let is_time = |at: &u64| *at <= self.clock.now();
        app.unseen().map(Proof::Seen).or_else(|| app.arms_at().filter(is_time).map(Proof::NoKeys))
    }

    /// When to look again whether a question can take an answer, apart from its time.
    fn asks_in(&self, app: &App) -> Option<Duration> {
        if !self.writer.is_free() {
            return None;
        }
        match self.unproved(app)? {
            // A window without a second row shows no question either.
            _ if self.answers && self.screen.rows() < 2 => None,
            proof if self.answers => {
                let asked = self.asked.iter().find(|asked| asked.is_for(proof));
                Some(asked.map_or(Duration::ZERO, |asked| ASK_AGAIN.saturating_sub(asked.at.elapsed())))
            }
            // A key is on its way, and it is here in a moment.
            Proof::NoKeys(_) => Some(Duration::from_millis(1)),
            Proof::Seen(_) => None,
        }
    }

    /// To go out behind the frame, or it would prove nothing about it.
    fn ask(&mut self, app: &App, out: &mut Vec<u8>) {
        let Some(proof) = self.unproved(app) else { return };
        let known = self.asked.iter_mut().find(|asked| asked.is_for(proof));
        let place = if let Some(Asked { what: What::Proof(_, place), at }) = known {
            *at = Instant::now();
            *place
        } else {
            // Never the first row: a key says the same about that one.
            let (rows, cols) = ((self.screen.rows() - 1).min(9), self.screen.cols().clamp(1, 40));
            let place = (1 + self.questions % rows, self.questions / rows % cols);
            self.questions += 1;
            if self.asked.len() == MOST_ASKED {
                self.asked.pop_front();
            }
            self.asked.push_back(Asked { what: What::Proof(proof, place), at: Instant::now() });
            place
        };
        self.parser.expects_answers = true;
        // And back to where it was, which nobody may know.
        out.extend_from_slice(format!("\x1b7\x1b[{};{}H", place.0 + 1, place.1 + 1).as_bytes());
        out.extend_from_slice(inline::QUESTION);
        out.extend_from_slice(b"\x1b8");
    }

    /// The terminal has said where the cursor is.
    fn cursor(&mut self, app: &mut App, place: (usize, usize)) {
        if let Some(at) = self.asked.iter().position(|asked| asked.is_at(place)) {
            let asked = self.asked.drain(..=at).next_back();
            match asked.map(|asked| asked.what) {
                Some(What::Proof(Proof::Seen(sight), _)) => app.seen(sight),
                Some(What::Proof(Proof::NoKeys(at), _)) => app.settle(at),
                _ => {}
            }
        } else if let Some(inline) = &mut self.inline {
            self.answers = true;
            // Answers come in the order of the questions. A smaller window can have moved the place of one.
            if let Some(Asked { what: What::Top, .. }) = self.asked.pop_front() {
                inline.cursor(place.0, &mut self.screen);
            }
        } else {
            // Some answer the same whatever the place is.
            self.answers |= place == modes::PLACE_ASKED;
        }
        self.parser.expects_answers = !self.asked.is_empty();
    }

    /// The terminal's own scrollback: nobody has said yet where the part that changes stands, and the answer may
    /// come any moment. Without it a frame has to write all of that part.
    fn is_place_unknown(&mut self, size: (usize, usize)) -> bool {
        let Some(inline) = &mut self.inline else { return false };
        let is_new = inline.has_new_size(size, &self.screen);
        let is_waiting = inline.is_waiting(if self.answers { PATIENCE_INLINE } else { PATIENCE });
        if is_new || !is_waiting {
            let tops = self.asked.iter_mut().filter(|asked| matches!(asked.what, What::Top));
            tops.for_each(|asked| asked.what = What::Late);
        }
        if is_new {
            self.asked.retain(|asked| asked.at.elapsed() < LOST);
            self.ask_where_it_stands();
        }
        is_waiting
    }

    fn ask_where_it_stands(&mut self) {
        self.asked.push_back(Asked { what: What::Top, at: Instant::now() });
        self.parser.expects_answers = true;
        self.codes.extend_from_slice(inline::QUESTION);
    }

    /// Before another program gets the terminal. In the terminal's own scrollback the part that changes goes
    /// away, and the other program writes in its place.
    fn give_away(&mut self) -> io::Result<()> {
        self.writer.wait_until_free(Duration::from_millis(200));
        self.inline.as_ref().map_or(Ok(()), |inline| system::write_all(&inline.clear(&self.screen)))
    }

    /// Another program had the terminal, and nothing is known any more about what stands in it. It may
    /// have switched the focus reports off as well.
    fn take_back(&mut self, app: &mut App) {
        app.forget_focus();
        if self.kind.is_modern() {
            self.codes.extend_from_slice(modes::FOCUS_REPORTS);
        }
        // It was taken back when the terminal was given away.
        self.cursor_color = None;
        self.color_cursor();
        self.parser.forget();
        self.asked.clear();
        self.screen.forget();
        self.is_dirty = true;
        self.refresh();
        if let Some(inline) = &mut self.inline {
            *inline = Inline::begin();
            self.ask_where_it_stands();
        }
    }

    fn answer(&mut self, answer: Answer) {
        match answer {
            Answer::Text(color) => self.ground.0 = Some(color),
            Answer::Paper(color) => self.ground.1 = Some(color),
            Answer::Keyboard => self.parser.has_keyboard_protocol = true,
            Answer::WholeFrames => self.abilities.whole_frames = true,
            Answer::SchemeChanged => self.codes.extend_from_slice(modes::COLOR_QUESTIONS),
            Answer::Attributes => self.parser.expects_answers = !self.asked.is_empty(),
            Answer::Name(_) | Answer::Cursor(..) => {}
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
        self.color_cursor();
    }

    /// Ask for the colors again, and set the modes again that others may have reset.
    fn refresh(&mut self) {
        if self.kind.is_modern() {
            self.codes.extend_from_slice(&self.kind.refresh());
            self.codes.extend_from_slice(modes::COLOR_QUESTIONS);
            self.is_dirty = true;
        }
    }

    fn read_shortcuts(&self) {
        let (host, inbox) = (Arc::clone(&self.host), self.inbox.clone());
        thread::spawn(move || {
            inbox.system(Message::KeysElsewhere(host.keys_elsewhere()));
            inbox.system(Message::Shortcuts(host.shortcuts(), None));
        });
    }

    /// The first frame doesn't wait for a file.
    fn read_history(&self, app: &App) {
        let Some(path) = self.history.clone() else { return };
        let (folder, inbox) = (app.folder().to_owned(), self.inbox.clone());
        thread::spawn(move || inbox.system(Message::History(history::read(&path, &folder))));
    }

    fn remember(&self, app: &App, words: Words, is_own: bool) {
        let folder = app.folder().to_owned();
        self.write_beside_history(move |path| history::add(path, &folder, &words, is_own));
    }

    /// The window is gone, and with it what waited on it.
    fn keep_line(&self, app: &mut App) {
        app.keep_line();
        for effect in app.take_effects() {
            if let Effect::KeepDraft { name, draft } = effect {
                self.keep_draft(app, name, draft);
            }
        }
    }

    fn keep_draft(&self, app: &App, name: String, draft: Kept) {
        let folder = app.folder().to_owned();
        self.write_beside_history(move |path| drafts::keep(path, &folder, &name, draft));
    }

    /// A full disk costs the history, not the work.
    fn write_beside_history(&self, write: impl FnOnce(&Path) -> io::Result<()> + Send + 'static) {
        if let Some(path) = self.history.clone() {
            self.saver.add(move || drop(write(&path)));
        }
    }

    fn read_dropped(&self, whose: Option<String>, text: String, paths: Vec<String>) {
        let (inbox, draws) = (self.inbox.clone(), self.draws_pictures);
        thread::spawn(move || {
            let files = attach::read(&paths, draws);
            inbox.system(Message::Dropped { whose, text, files });
        });
    }

    /// As with the editor: the terminal belongs to somebody else meanwhile, and the draft stays.
    fn with_the_terminal<T>(&mut self, app: &mut App, step: impl FnOnce(&dyn Host) -> T) -> io::Result<T> {
        self.give_away()?;
        self.system.lend(self.inbox);
        let result = step(&*self.host);
        self.system.resume()?;
        self.take_back(app);
        Ok(result)
    }

    /// The editor gets the whole terminal. Meanwhile everything else goes on, and what
    /// arrives is shown afterwards.
    fn edit(&mut self, app: &mut App, text: &str) -> io::Result<()> {
        self.give_away()?;
        self.system.lend(self.inbox);
        let result = editor::edit(text);
        self.system.resume()?;
        self.take_back(app);
        app.edited(result);
        Ok(())
    }

    /// The window's title, when it changed.
    fn show_title(&mut self, app: &App) {
        let Some(title) = app.title() else { return };
        if title != self.title && self.kind.is_modern() {
            self.codes.extend(notify::title(&title));
            self.title = title;
        }
    }

    /// The terminal's own cursor was chosen for the terminal's ground, and nobody sees it on another one.
    fn color_cursor(&mut self) {
        let color = self.theme.ground().filter(|_| self.theme.paints()).map(|ground| ground.text);
        if color != self.cursor_color && self.kind.is_modern() {
            self.codes.extend(modes::cursor_color(color));
            self.cursor_color = color;
        }
    }

    fn open(&self, address: String) {
        let inbox = self.inbox.clone();
        thread::spawn(move || {
            let said = open::open(&address);
            inbox.system(Message::Said(said));
        });
    }

    fn suspend(&mut self, app: &mut App) -> io::Result<()> {
        self.give_away()?;
        if !self.system.suspend(self.inbox)? {
            app.say("Nothing could wake it up again from here, so it goes on");
        }
        self.take_back(app);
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
        if self.is_place_unknown((cols, rows)) {
            // Asked, and drawn as soon as the answer is here.
            return self.write_codes();
        }
        if (cols, rows) != (self.screen.cols(), self.screen.rows()) {
            // The places may lie outside now. Where answers are counted, theirs still come.
            match self.inline {
                Some(_) => self.asked.iter_mut().for_each(|asked| asked.what = What::Late),
                None => self.asked.clear(),
            }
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
        // One question at a time. What was drawn since has made the answer to an older one worthless.
        let is_open = self.asked.iter().any(|asked| !matches!(asked.what, What::Proof(..)));
        if !is_open && self.inline.as_mut().is_some_and(Inline::asks_again) {
            self.ask_where_it_stands();
            frame.append(&mut self.codes);
        }
        self.is_dirty = false;
        self.drawn_at = Some(Instant::now());
        if self.answers && self.asks_in(app) == Some(Duration::ZERO) {
            self.ask(app, &mut frame);
        }
        if !frame.is_empty() {
            self.writer.write(frame);
        } else if !self.answers {
            app.shown();
        }
    }
}

/// Typed before the keyboard was ours: Enter came as a line feed. The text is kept, but no Enter behind
/// it or alone, because nobody saw a prompt when it was pressed. Answers of the terminal may follow
/// in the same read.
fn drop_early_enter(bytes: &mut Vec<u8>) {
    let typed = bytes.iter().position(|byte| *byte == 0x1b).unwrap_or(bytes.len());
    let text = bytes[..typed].iter().rposition(|byte| *byte != b'\n').map_or(0, |last| last + 1);
    bytes.drain(text..typed);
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
            ("fix the bug\n\n", "fix the bug"),
            // Behind the question whose key it is, one more Enter stood in the prompt as an empty line.
            ("\n", ""),
            ("\n\n\x1b[?62c", "\x1b[?62c"),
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
