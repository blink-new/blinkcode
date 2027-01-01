use std::{
    collections::BTreeSet,
    io::{Read, Write},
    num::NonZero,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use portable_pty::{Child, CommandBuilder, MasterPty, PtyPair, PtySize, native_pty_system};

use crate::{HANGS, look::Marks as _};

pub struct TerminalOptions {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// The whole environment. Nothing is inherited, so a test never finds a real login.
    pub env: Vec<(String, String)>,
    pub rows: u16,
    pub cols: u16,
}

#[derive(Debug, Clone, Copy)]
pub enum Key {
    Enter,
    Escape,
    Tab,
    ShiftTab,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Ctrl(char),
    Alt(char),
}

impl Key {
    fn bytes(self) -> Vec<u8> {
        match self {
            Self::Enter => b"\r".to_vec(),
            Self::Escape => b"\x1b".to_vec(),
            Self::Tab => b"\t".to_vec(),
            Self::ShiftTab => b"\x1b[Z".to_vec(),
            Self::Backspace => b"\x7f".to_vec(),
            Self::Up => b"\x1b[A".to_vec(),
            Self::Down => b"\x1b[B".to_vec(),
            Self::Right => b"\x1b[C".to_vec(),
            Self::Left => b"\x1b[D".to_vec(),
            Self::PageUp => b"\x1b[5~".to_vec(),
            Self::PageDown => b"\x1b[6~".to_vec(),
            Self::Ctrl(letter) => vec![(letter.to_ascii_lowercase() as u8) & 0x1f],
            Self::Alt(letter) => format!("\x1b{letter}").into_bytes(),
        }
    }
}

/// What this terminal says when a program asks it something, and how badly it says it.
///
/// Real terminals differ: some answer at once, some after seconds over a slow link, some cut
/// an answer into pieces, and some say nothing at all.
#[derive(Debug, Clone, Default)]
pub struct Answers {
    pairs: Vec<(Vec<u8>, Vec<u8>)>,
    cursor: bool,
    loses_places: bool,
    delay: Duration,
    pause: Option<Duration>,
}

impl Answers {
    /// Says nothing, like a serial line.
    pub fn none() -> Self {
        Self::default()
    }

    /// Says only where the cursor is, and that it is well.
    pub fn cursor() -> Self {
        Self { cursor: true, ..Self::default() }.also("\x1b[5n", "\x1b[0n")
    }

    /// A modern terminal with these colors, written as `rgb:ffff/ffff/ffff`. It speaks the
    /// kitty keyboard protocol and shows whole frames (mode 2026).
    pub fn modern(text: &str, paper: &str) -> Self {
        Self::cursor()
            .also("\x1b]10;?", format!("\x1b]10;{text}\x1b\\"))
            .also("\x1b]11;?", format!("\x1b]11;{paper}\x1b\\"))
            .also("\x1b[?u", "\x1b[?0u")
            .also("\x1b[?2026$p", "\x1b[?2026;2$y")
            .also("\x1b[>0q", "\x1bP>|testkit 1.0\x1b\\")
            .also("\x1b[c", "\x1b[?62;22c")
    }

    /// Answer `question` with `answer`, every time it is asked, and no longer with what was said before.
    #[must_use]
    pub fn also(mut self, question: impl Into<Vec<u8>>, answer: impl Into<Vec<u8>>) -> Self {
        let question = question.into();
        self.pairs.retain(|(known, _)| *known != question);
        self.pairs.push((question, answer.into()));
        self
    }

    /// Says that the window is in front as often as a program asks for focus reports, as Ghostty does,
    /// and tmux.
    #[must_use]
    pub fn telling_focus(self) -> Self {
        self.also("\x1b[?1004h", "\x1b[I")
    }

    /// Every answer comes this much later.
    #[must_use]
    pub fn after(self, delay: Duration) -> Self {
        Self { delay, ..self }
    }

    /// Every answer comes one byte at a time, with this pause between them.
    #[must_use]
    pub fn byte_by_byte(self, pause: Duration) -> Self {
        Self { pause: Some(pause), ..self }
    }

    /// It says only every second time where the cursor is, beginning with the first: the other answers
    /// get lost, as when a session is left and taken up again somewhere else.
    #[must_use]
    pub fn losing_places(self) -> Self {
        Self { loses_places: true, ..self }
    }

    /// The answers to what stands in `written` from `from` on, and where to look next time.
    fn find(&self, written: &[u8], from: usize, cursor: (u16, u16)) -> (Vec<Vec<u8>>, usize) {
        let mut found: Vec<(usize, usize, Vec<u8>)> = Vec::new();
        let where_is_it = b"\x1b[6n".to_vec();
        let pairs = self.pairs.iter().map(|(question, answer)| (question, Some(answer)));
        for (question, answer) in pairs.chain(self.cursor.then_some((&where_is_it, None))) {
            let new = written[from..].windows(question.len()).enumerate();
            for (at, _) in new.filter(|(_, window)| window == question) {
                let answer = answer.cloned().unwrap_or_else(|| {
                    // It may have moved on since, within the same read.
                    let (row, col) = put_to(&written[..from + at]).unwrap_or((cursor.0 + 1, cursor.1 + 1));
                    format!("\x1b[{row};{col}R").into_bytes()
                });
                found.push((from + at, question.len(), answer));
            }
        }
        found.sort();
        // A question may be cut in two by the read, so its longest beginning is looked at again.
        let answered = found.last().map_or(from, |(at, length, _)| at + length);
        let longest = self.pairs.iter().map(|(question, _)| question.len()).max().unwrap_or(4).max(4);
        let next = answered.max(written.len().saturating_sub(longest - 1));
        (found.into_iter().map(|(_, _, answer)| answer).collect(), next)
    }
}

/// Where the code at the very end of this puts the cursor, counted from 1.
fn put_to(written: &[u8]) -> Option<(u16, u16)> {
    let start = written.iter().rposition(|byte| *byte == 0x1b)?;
    let code = std::str::from_utf8(&written[start..]).ok()?;
    let (row, col) = code.strip_prefix("\x1b[")?.strip_suffix('H')?.split_once(';')?;
    Some((row.parse().ok()?, col.parse().ok()?))
}

/// A frame of ours begins with this where the terminal can show frames in one piece (mode 2026).
const BEGIN: &[u8] = b"\x1b[?2026h";
const END: &[u8] = b"\x1b[?2026l";
/// Elsewhere it begins with hiding the cursor, and ends with showing it. When there is no cursor,
/// the next frame ends it.
const HIDE: &[u8] = b"\x1b[?25l";
const SHOW: &[u8] = b"\x1b[?25h";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// What comes now belongs to none, as from any other program.
    None,
    /// Its end always comes.
    Marked,
    Unmarked,
}

impl Frame {
    /// How long nothing may come before the frame is shown without its end. Some programs hide the
    /// cursor and never show it again.
    fn patience(self) -> Duration {
        Duration::from_secs(if self == Self::Marked { 5 } else { 1 })
    }
}

/// What a person sees: whole frames, and never the part of one that has arrived so far.
struct Sight {
    parser: vt100::Parser,
    /// Arrived and not shown yet: a frame without its end, or a sign that was cut in two.
    held: Vec<u8>,
    /// Before this place in `held` nothing has to be looked for again.
    searched: usize,
    frame: Frame,
    began: Instant,
    arrived: Instant,
    /// Nothing comes any more.
    is_over: bool,
}

impl Sight {
    fn new(rows: u16, cols: u16) -> Result<Self> {
        Ok(Self {
            parser: vt100::Parser::new(cells(rows)?, cells(cols)?, 10_000),
            held: Vec::new(),
            searched: 0,
            frame: Frame::None,
            began: Instant::now(),
            arrived: Instant::now(),
            is_over: false,
        })
    }

    fn take(&mut self, bytes: &[u8]) {
        self.arrived = Instant::now();
        self.held.extend_from_slice(bytes);
        while let Some((at, sign)) = self.next_sign() {
            let ends = matches!((self.frame, sign), (Frame::Marked, _) | (Frame::Unmarked, SHOW));
            self.show(if ends { at + sign.len() } else { at });
            self.frame = match sign {
                _ if ends => Frame::None,
                BEGIN => Frame::Marked,
                _ => Frame::Unmarked,
            };
            self.searched = if ends { 0 } else { sign.len() };
            self.began = self.arrived;
        }
        if self.frame == Frame::None {
            // The rest of a sign may be on its way. Half a code shows nothing anyway.
            let is_cut = |end: &[u8]| [BEGIN, HIDE].iter().any(|sign| sign.starts_with(end));
            let last = self.held.iter().rposition(|byte| *byte == 0x1b);
            let cut = last.map(|at| &self.held[at..]).filter(|end| is_cut(end)).map(<[u8]>::len);
            self.show(self.held.len() - cut.unwrap_or(0));
        } else {
            self.searched = self.searched.max((self.held.len() + 1).saturating_sub(BEGIN.len()));
        }
    }

    /// The next place where a frame begins or ends.
    fn next_sign(&self) -> Option<(usize, &'static [u8])> {
        let signs: &[&[u8]] = match self.frame {
            Frame::None => &[BEGIN, HIDE],
            Frame::Marked => &[END],
            Frame::Unmarked => &[SHOW, HIDE, BEGIN],
        };
        (self.searched..self.held.len()).find_map(|at| {
            let sign = signs.iter().find(|sign| self.held[at..].starts_with(sign))?;
            Some((at, *sign))
        })
    }

    fn show(&mut self, count: usize) {
        self.parser.process(&self.held[..count]);
        self.held.drain(..count);
        self.searched = 0;
    }

    /// The screen now. A frame that never ends is shown too, once it is clear that nothing more comes.
    fn look(&mut self) -> &vt100::Screen {
        let patience = self.frame.patience();
        let is_stuck = self.arrived.elapsed() > patience || self.began.elapsed() > 3 * patience;
        if self.is_over || self.frame != Frame::None && is_stuck {
            self.show(self.held.len());
            self.frame = Frame::None;
        }
        self.parser.screen()
    }
}

/// macOS now and then has none to give when many are opened at once, and has one a moment later.
fn open_pair(size: PtySize) -> Result<PtyPair> {
    let mut tries = 0;
    loop {
        tries += 1;
        match native_pty_system().openpty(size) {
            Err(_) if tries < 20 => thread::sleep(Duration::from_millis(50)),
            other => return other,
        }
    }
}

/// The real program in a real pseudo-terminal.
pub struct Terminal {
    screen: Arc<Mutex<Sight>>,
    raw: Arc<Mutex<Vec<u8>>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    started: Instant,
    /// Held while the terminal doesn't read, so that the program's writes block.
    reading: Arc<Mutex<()>>,
}

impl Terminal {
    /// A terminal that says where the cursor is, and nothing else.
    pub fn start(options: TerminalOptions) -> Result<Self> {
        Self::start_with(options, Answers::cursor())
    }

    pub fn start_with(options: TerminalOptions, answers: Answers) -> Result<Self> {
        let size = PtySize { rows: options.rows, cols: options.cols, pixel_width: 0, pixel_height: 0 };
        let pair = open_pair(size)?;
        // `portable-pty` asks `getpwuid` for the person's shell at every start, and all threads share
        // its memory. Two at once damage the heap, and the test crashes somewhere else.
        static IN_TURN: Mutex<()> = Mutex::new(());
        let turn = lock(&IN_TURN);
        let mut command = CommandBuilder::new(&options.program);
        command.args(&options.args);
        command.cwd(&options.cwd);
        command.env_clear();
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        for (name, value) in &options.env {
            command.env(name, value);
        }
        let started = Instant::now();
        let child = pair.slave.spawn_command(command)?;
        drop(turn);
        // Held open here, the slave would keep the reader below from ever ending.
        drop(pair.slave);

        let screen = Arc::new(Mutex::new(Sight::new(options.rows, options.cols)?));
        let raw = Arc::new(Mutex::new(Vec::new()));
        let writer = Arc::new(Mutex::new(pair.master.take_writer()?));
        let mut reader = pair.master.try_clone_reader()?;
        let reading = Arc::new(Mutex::new(()));
        let (screen_in, raw_in, may_read) = (Arc::clone(&screen), Arc::clone(&raw), Arc::clone(&reading));
        let (say, to_say) = mpsc::channel::<(Instant, Vec<u8>)>();
        let (pause, voice, writer_in) = (answers.pause, Arc::clone(&writer), Arc::clone(&writer));
        thread::spawn(move || {
            for (due, answer) in to_say {
                thread::sleep(due.saturating_duration_since(Instant::now()));
                // Held for the whole answer: bytes of one key never land inside it, however
                // slow the link is.
                let mut writer = lock(&voice);
                for part in answer.chunks(if pause.is_some() { 1 } else { answer.len().max(1) }) {
                    // The program may be gone by now.
                    writer.write_all(part).and_then(|()| writer.flush()).ok();
                    thread::sleep(pause.unwrap_or_default());
                }
            }
        });
        thread::spawn(move || {
            let mut buffer = [0; 8192];
            let (mut looked_at, mut places) = (0, 0_u32);
            while let Ok(count @ 1..) = reader.read(&mut buffer) {
                let bytes = &buffer[..count];
                drop(lock(&may_read));
                // Both together, so that nobody sees the one without the other.
                let mut raw = lock(&raw_in);
                let mut screen = lock(&screen_in);
                screen.take(bytes);
                let cursor = screen.parser.screen().cursor_position();
                raw.extend_from_slice(bytes);
                let (found, next) = answers.find(&raw, looked_at, cursor);
                looked_at = next;
                for answer in found {
                    places += u32::from(answer.ends_with(b"R"));
                    if answers.loses_places && answer.ends_with(b"R") && places % 2 == 0 {
                        continue;
                    }
                    if answers.delay.is_zero() && answers.pause.is_none() {
                        // Nobody has seen yet what was asked about, so no key comes before the answer.
                        let mut writer = lock(&writer_in);
                        writer.write_all(&answer).and_then(|()| writer.flush()).ok();
                    } else {
                        say.send((Instant::now() + answers.delay, answer)).ok();
                    }
                }
            }
            lock(&screen_in).is_over = true;
        });
        Ok(Self { screen, raw, writer, master: pair.master, child, started, reading })
    }

    pub fn process_id(&self) -> Option<u32> {
        self.child.process_id()
    }

    pub fn type_text(&self, text: &str) -> Result<()> {
        self.send(text.as_bytes())
    }

    /// Paste, as a terminal with bracketed paste sends it.
    pub fn paste(&self, text: &str) -> Result<()> {
        self.send(format!("\x1b[200~{text}\x1b[201~").as_bytes())
    }

    pub fn press(&self, key: Key) -> Result<()> {
        self.send(&key.bytes())
    }

    pub fn send(&self, bytes: &[u8]) -> Result<()> {
        let mut writer = lock(&self.writer);
        writer.write_all(bytes)?;
        writer.flush()?;
        Ok(())
    }

    /// Stop taking what the program writes until the guard is dropped, as Ctrl+S or a stalled
    /// link does.
    pub fn stop_reading(&self) -> MutexGuard<'_, ()> {
        lock(&self.reading)
    }

    pub fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;
        lock(&self.screen).parser.screen_mut().set_size(cells(rows)?, cells(cols)?);
        Ok(())
    }

    /// What is on the screen now, one line per row, without trailing spaces. Never half a frame.
    pub fn screen(&self) -> String {
        lock(&self.screen).look().contents()
    }

    /// The text of the row that the cursor stands in, up to the cursor. `None` when it is hidden.
    pub fn before_cursor(&self) -> Option<String> {
        let mut sight = lock(&self.screen);
        let screen = sight.look();
        let (row, col) = screen.cursor_position();
        (!screen.hide_cursor()).then(|| screen.rows(0, col).nth(usize::from(row)).unwrap_or_default())
    }

    /// The screen with its colors, as escape codes, for turning into a picture.
    pub fn screen_with_colors(&self) -> String {
        lock(&self.screen).look().contents_formatted()
    }

    /// Every byte the program wrote, for tests about flicker and escape codes.
    pub fn raw_output(&self) -> Vec<u8> {
        lock(&self.raw).clone()
    }

    /// The most rows that were blank for a moment within one frame, in a terminal of this size that shows every byte
    /// as it comes.
    pub fn blinks(&self, rows: u16, cols: u16) -> Result<usize> {
        blinks(&self.raw_output(), rows, cols)
    }

    /// What a person finds when they scroll up: the lines that left the window at its top, and
    /// then the window.
    pub fn scrollback(&self) -> String {
        let mut sight = lock(&self.screen);
        sight.look();
        let screen = sight.parser.screen_mut();
        let cols = screen.size().1.get();
        screen.set_scrollback(usize::MAX);
        let above = screen.scrollback();
        let mut lines: Vec<String> = Vec::new();
        for offset in (1..=above).rev() {
            screen.set_scrollback(offset);
            lines.extend(screen.rows(0, cols).next());
        }
        screen.set_scrollback(0);
        lines.extend(screen.rows(0, cols));
        lines.iter().map(|line| format!("{}\n", line.trim_end())).collect()
    }

    /// Since the start of the program.
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Wait until the screen shows `text`, and give back that screen. The next look can find another
    /// one. The error shows the screen instead.
    pub fn wait_for(&self, text: &str) -> Result<String> {
        self.wait_until(&format!("the screen to show {text:?}"), |screen| screen.contains(text))
    }

    /// The same for a row with the sign `›`: the prompt, the row that Enter takes, or what was said.
    pub fn wait_for_marked(&self, words: &str) -> Result<String> {
        self.wait_until(&format!("the screen to mark {words:?}"), |screen| screen.marks(words))
    }

    /// The screen that passed the check.
    pub fn wait_until(&self, what: &str, check: impl Fn(&str) -> bool) -> Result<String> {
        let deadline = Instant::now() + HANGS;
        loop {
            let screen = self.screen();
            if check(&screen) {
                return Ok(screen);
            }
            if Instant::now() > deadline {
                bail!(
                    "waited {} s for {what}. The screen was:\n{screen}{}",
                    HANGS.as_secs(),
                    self.when_blank()
                );
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Of a screen without a word: the last codes that came, which say how far the program got.
    fn when_blank(&self) -> String {
        if !self.screen().trim().is_empty() {
            return String::new();
        }
        let raw = self.raw_output();
        let end = String::from_utf8_lossy(&raw[raw.len().saturating_sub(1_500)..]).escape_debug().to_string();
        format!("It is blank after {} bytes, and these came last:\n{end}\n", raw.len())
    }

    pub fn wait_for_exit(&mut self) -> Result<u32> {
        let deadline = Instant::now() + HANGS;
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait()? {
                self.wait_for_last_words();
                return Ok(status.exit_code());
            }
            thread::sleep(Duration::from_millis(5));
        }
        bail!("the program did not exit within {} s. The screen was:\n{}", HANGS.as_secs(), self.screen());
    }
}

impl Terminal {
    /// They can arrive after the end of the program. Windows never says that nothing comes any more,
    /// and elsewhere a program that runs on can hold the terminal open.
    fn wait_for_last_words(&self) {
        let deadline = Instant::now() + Duration::from_millis(if cfg!(windows) { 200 } else { 1_000 });
        while !lock(&self.screen).is_over && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// The most rows that lost what was in them, and had something again at the end of the same frame. Each is known by its
/// line and not by its place in the window, so one that only scrolls on has lost nothing.
fn blinks(raw: &[u8], rows: u16, cols: u16) -> Result<usize> {
    let mut parser = vt100::Parser::new(cells(rows)?, cells(cols)?, raw.len());
    let mut written = |piece: &[u8]| -> Result<BTreeSet<usize>> {
        parser.process(piece);
        let screen = parser.screen_mut();
        screen.set_scrollback(usize::MAX);
        let above = screen.scrollback();
        screen.set_scrollback(0);
        let lines = screen.rows(0, cells(cols)?.get()).enumerate();
        Ok(lines.filter(|(_, row)| !row.trim().is_empty()).map(|(at, _)| above + at).collect())
    };
    // Before each order to the terminal, and right after one that clears.
    let pieces: Vec<&[u8]> = raw.split_inclusive(|byte| matches!(byte, 0x1b | b'\n' | b'J' | b'K')).collect();
    let (mut most, mut end) = (0, BTreeSet::new());
    for frame in pieces.chunk_by(|_, next| !next.starts_with(&HIDE[1..])) {
        let mut seen = end;
        let mut gone = Vec::new();
        for piece in frame {
            let now = written(piece)?;
            gone.push(seen.difference(&now).copied().collect::<Vec<usize>>());
            seen.extend(now);
        }
        end = written(b"")?;
        let back = gone.iter().map(|lines| lines.iter().filter(|line| end.contains(line)).count());
        most = most.max(back.max().unwrap_or(0));
    }
    Ok(most)
}

fn cells(count: u16) -> Result<NonZero<u16>> {
    NonZero::new(count).context("a terminal has at least one row and one column")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Terminal {
        Terminal::start(TerminalOptions {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
            rows: 10,
            cols: 40,
        })
        .unwrap()
    }

    #[test]
    fn a_row_blinks_when_it_goes_away_and_comes_back() {
        let blinks = |frame: &str| {
            let first = "\x1b[?25l\x1b[1;1Ha\r\n\r\nb\r\nc\x1b[?25h";
            blinks(format!("{first}\x1b[?25l{frame}\x1b[?25h").as_bytes(), 4, 10).unwrap()
        };
        assert_eq!(blinks("\x1b[1;1H\x1b[Jx\r\n\r\ny\r\nz"), 3, "all of it was cleared");
        assert_eq!(blinks("\x1b[1;1Hx\x1b[3;1Hy\x1b[4;1H\x1b[Jz"), 1, "the last one was");
        assert_eq!(blinks("\x1b[4;1H\x1b[J"), 0, "gone for good");
        // Rows leave the window one by one, and some of the new ones are empty: none of that is a hole.
        assert_eq!(blinks("\x1b[4;1H\r\n\x1b[m\r\n\x1b[m\r\nd\x1b[m\r\ne"), 0);
    }

    #[test]
    fn types_into_a_program_and_reads_its_screen() {
        let mut terminal = shell("printf 'name? '; read name; echo \"hi $name\"");
        terminal.wait_for("name?").unwrap();
        terminal.type_text("ada").unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for("hi ada").unwrap();
        assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    }

    /// TUI-279: late, in pieces, and to a question that was itself cut in two.
    #[test]
    fn answers_as_slowly_as_it_is_told() {
        let answers = Answers::modern("rgb:0/0/0", "rgb:f/f/f")
            .after(Duration::from_millis(100))
            .byte_by_byte(Duration::from_millis(2));
        let script = "stty raw -echo; printf '\\033]11'; sleep 0.05; printf ';?\\033\\\\\\033[c'; \
                      head -c 25 | od -An -c | tr -d ' \\n'; printf 'end'";
        let options = TerminalOptions {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
            rows: 10,
            cols: 80,
        };
        let terminal = Terminal::start_with(options, answers).unwrap();
        let screen = terminal.wait_for("end").unwrap();
        assert!(terminal.elapsed() >= Duration::from_millis(150));
        assert!(screen.contains("]11;rgb:f/f/f033\\033[?62;22c"), "{screen}");
    }

    /// Everything that somebody sees who looks all the time, until `last` is there.
    fn seen(terminal: &Terminal, last: &str) -> Vec<String> {
        let all = Mutex::new(Vec::new());
        let look = |screen: &str| {
            let mut all = lock(&all);
            if all.last().is_none_or(|last| last != screen) {
                all.push(screen.to_owned());
            }
            screen.contains(last)
        };
        terminal.wait_until(last, look).unwrap();
        all.into_inner().unwrap()
    }

    /// A frame that arrives in two halves, 200 ms apart, also when a sign itself is cut in two.
    #[test]
    fn nobody_sees_half_a_frame() {
        let clear = r"\033[2J\033[H";
        for (begin, cut, end) in [
            (r"\033[?2026h\033[?25l", "", r"\033[?25h\033[?2026l"),
            (r"\033[?25l", "", r"\033[?25h"),
            // The next frame ends this one.
            (r"\033[?25l", "", r"\033[?25l"),
            // Between the halves stands the first part of the sign that ends it.
            (r"\033[?2026h", r"\033[?20", r"26l"),
        ] {
            let frame = |a: &str, b: &str| {
                let (rest, cut) = if cut.is_empty() { (b, "") } else { ("", cut) };
                let first = if cut.is_empty() { a.to_owned() } else { format!("{a}{b}") };
                format!("printf '{begin}{clear}{first}{cut}'; sleep 0.2; printf '{rest}{end}'; ")
            };
            let script =
                format!("printf 'old'; sleep 0.1; {}{}read end", frame("one ", "1"), frame("two ", "2"));
            let terminal = shell(&script);
            let seen = seen(&terminal, "two 2");
            let known = ["", "old", "one 1", "two 2"];
            assert!(seen.iter().all(|screen| known.contains(&screen.trim_end())), "{begin}: {seen:?}");
            assert!(seen.iter().any(|screen| screen == "one 1"), "{begin}: {seen:?}");
        }
    }

    /// The program is gone before all it wrote was read.
    #[test]
    fn the_last_words_are_there_after_the_exit() {
        for _ in 0..20 {
            let mut terminal =
                shell("i=0; while [ $i -lt 3000 ]; do echo line $i; i=$((i+1)); done; echo last");
            terminal.wait_for_exit().unwrap();
            assert!(terminal.screen().ends_with("last"), "{}", terminal.screen());
        }
    }

    /// Some programs hide the cursor for good, and some die in the middle of a frame.
    #[test]
    fn a_frame_without_an_end_is_shown_all_the_same() {
        let hides = shell(r"printf '\033[?25lcounting'; read end");
        hides.wait_for("counting").unwrap();
        let writes_on = shell(r"printf '\033[?25l'; while :; do printf 'x'; sleep 0.05; done");
        writes_on.wait_for("xxx").unwrap();
        let mut dies = shell(r"printf '\033[?2026hlast words'");
        dies.wait_for_exit().unwrap();
        assert_eq!(dies.screen(), "last words");
    }

    #[test]
    fn inherits_nothing_from_the_person_running_the_tests() {
        let terminal = shell("echo \"home=[$HOME]\"");
        terminal.wait_for("home=[]").unwrap();
    }
}
