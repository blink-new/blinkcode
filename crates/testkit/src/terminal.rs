use std::{
    io::{Read, Write},
    num::NonZero,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

/// A frame that takes longer than this has lost its end, and is shown as it is.
const FRAME: Duration = Duration::from_secs(1);
/// More than the largest frame of any test.
const LONGEST_FRAME: usize = 256 * 1024;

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
    delay: Duration,
    pause: Option<Duration>,
}

impl Answers {
    /// Says nothing, like a serial line.
    pub fn none() -> Self {
        Self::default()
    }

    /// Says only where the cursor is.
    pub fn cursor() -> Self {
        Self { cursor: true, ..Self::default() }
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

    /// Answer `question` with `answer`, every time it is asked.
    #[must_use]
    pub fn also(mut self, question: impl Into<Vec<u8>>, answer: impl Into<Vec<u8>>) -> Self {
        self.pairs.push((question.into(), answer.into()));
        self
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

    /// The answers to what stands in `written` from `from` on, and where to look next time.
    fn find(&self, written: &[u8], from: usize, cursor: (u16, u16)) -> (Vec<Vec<u8>>, usize) {
        let mut found: Vec<(usize, usize, Vec<u8>)> = Vec::new();
        let where_is_it = b"\x1b[6n".to_vec();
        let place = format!("\x1b[{};{}R", cursor.0 + 1, cursor.1 + 1).into_bytes();
        let pairs = self.pairs.iter().map(|(question, answer)| (question, answer));
        for (question, answer) in pairs.chain(self.cursor.then_some((&where_is_it, &place))) {
            let new = written[from..].windows(question.len()).enumerate();
            for (at, _) in new.filter(|(_, window)| window == question) {
                found.push((from + at, question.len(), answer.clone()));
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

/// The real program in a real pseudo-terminal.
pub struct Terminal {
    screen: Arc<Mutex<vt100::Parser>>,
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
        let pair = native_pty_system().openpty(size)?;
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
        // Held open here, the slave would keep the reader below from ever ending.
        drop(pair.slave);

        let screen =
            Arc::new(Mutex::new(vt100::Parser::new(cells(options.rows)?, cells(options.cols)?, 10_000)));
        let raw = Arc::new(Mutex::new(Vec::new()));
        let writer = Arc::new(Mutex::new(pair.master.take_writer()?));
        let mut reader = pair.master.try_clone_reader()?;
        let reading = Arc::new(Mutex::new(()));
        let (screen_in, raw_in, may_read) = (Arc::clone(&screen), Arc::clone(&raw), Arc::clone(&reading));
        let (say, to_say) = mpsc::channel::<(Instant, Vec<u8>)>();
        let (pause, voice) = (answers.pause, Arc::clone(&writer));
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
            let mut looked_at = 0;
            while let Ok(count @ 1..) = reader.read(&mut buffer) {
                let bytes = &buffer[..count];
                let found = {
                    // Both together, so that nobody sees the one without the other.
                    let mut raw = lock(&raw_in);
                    let cursor = {
                        let mut screen = lock(&screen_in);
                        screen.process(bytes);
                        screen.screen().cursor_position()
                    };
                    raw.extend_from_slice(bytes);
                    let (found, next) = answers.find(&raw, looked_at, cursor);
                    looked_at = next;
                    found
                };
                for answer in found {
                    say.send((Instant::now() + answers.delay, answer)).ok();
                }
                drop(lock(&may_read));
            }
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
        lock(&self.screen).screen_mut().set_size(cells(rows)?, cells(cols)?);
        Ok(())
    }

    /// What is on the screen now, one line per row, without trailing spaces. A program that says
    /// where its frames begin and end is only seen between them, as in a real terminal.
    pub fn screen(&self) -> String {
        let last = |raw: &[u8], code: &[u8]| raw.windows(code.len()).rposition(|part| part == code);
        let deadline = Instant::now() + FRAME;
        loop {
            {
                let raw = lock(&self.raw);
                // Only the end is looked at: the frames before it are complete.
                let end = &raw[raw.len().saturating_sub(LONGEST_FRAME)..];
                let is_whole = last(end, b"\x1b[?2026h") <= last(end, b"\x1b[?2026l");
                if is_whole || Instant::now() > deadline {
                    return lock(&self.screen).screen().contents();
                }
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// The screen with its colors, as escape codes, for turning into a picture.
    pub fn screen_with_colors(&self) -> String {
        lock(&self.screen).screen().contents_formatted()
    }

    /// Every byte the program wrote, for tests about flicker and escape codes.
    pub fn raw_output(&self) -> Vec<u8> {
        lock(&self.raw).clone()
    }

    /// What a person finds when they scroll up: the lines that left the window at its top, and
    /// then the window.
    pub fn scrollback(&self) -> String {
        let mut parser = lock(&self.screen);
        let screen = parser.screen_mut();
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

    /// Wait until the screen shows `text`; the error shows the screen instead.
    pub fn wait_for(&self, text: &str) -> Result<Duration> {
        self.wait_until(&format!("the screen to show {text:?}"), |screen| screen.contains(text))
    }

    pub fn wait_until(&self, what: &str, check: impl Fn(&str) -> bool) -> Result<Duration> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let screen = self.screen();
            if check(&screen) {
                return Ok(self.started.elapsed());
            }
            if Instant::now() > deadline {
                bail!("waited 15 s for {what}. The screen was:\n{screen}");
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn wait_for_exit(&mut self) -> Result<u32> {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait()? {
                return Ok(status.exit_code());
            }
            thread::sleep(Duration::from_millis(5));
        }
        bail!("the program did not exit within 15 s. The screen was:\n{}", self.screen());
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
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
        assert!(terminal.wait_for("end").unwrap() >= Duration::from_millis(150));
        let screen = terminal.screen();
        assert!(screen.contains("]11;rgb:f/f/f033\\033[?62;22c"), "{screen}");
    }

    #[test]
    fn inherits_nothing_from_the_person_running_the_tests() {
        let terminal = shell("echo \"home=[$HOME]\"");
        terminal.wait_for("home=[]").unwrap();
    }
}
