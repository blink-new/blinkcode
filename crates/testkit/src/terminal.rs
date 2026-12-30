use std::{
    io::{Read, Write},
    num::NonZero,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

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

/// The real program in a real pseudo-terminal.
pub struct Terminal {
    screen: Arc<Mutex<vt100::Parser>>,
    raw: Arc<Mutex<Vec<u8>>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    started: Instant,
}

impl Terminal {
    pub fn start(options: TerminalOptions) -> Result<Self> {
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
        let (screen_in, raw_in, answers) = (Arc::clone(&screen), Arc::clone(&raw), Arc::clone(&writer));
        thread::spawn(move || {
            let mut buffer = [0; 8192];
            while let Ok(count @ 1..) = reader.read(&mut buffer) {
                let bytes = &buffer[..count];
                let cursor = {
                    let mut screen = lock(&screen_in);
                    screen.process(bytes);
                    screen.screen().cursor_position()
                };
                lock(&raw_in).extend_from_slice(bytes);
                // A program that asks where the cursor is waits for the terminal's answer.
                if bytes.windows(4).any(|window| window == b"\x1b[6n") {
                    let answer = format!("\x1b[{};{}R", cursor.0 + 1, cursor.1 + 1);
                    lock(&answers).write_all(answer.as_bytes()).ok();
                }
            }
        });
        Ok(Self { screen, raw, writer, master: pair.master, child, started })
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

    pub fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;
        lock(&self.screen).screen_mut().set_size(cells(rows)?, cells(cols)?);
        Ok(())
    }

    /// What is on the screen now, one line per row, without trailing spaces.
    pub fn screen(&self) -> String {
        lock(&self.screen).screen().contents()
    }

    /// The screen with its colors, as escape codes, for turning into a picture.
    pub fn screen_with_colors(&self) -> String {
        lock(&self.screen).screen().contents_formatted()
    }

    /// Every byte the program wrote, for tests about flicker and escape codes.
    pub fn raw_output(&self) -> Vec<u8> {
        lock(&self.raw).clone()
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

    #[test]
    fn inherits_nothing_from_the_person_running_the_tests() {
        let terminal = shell("echo \"home=[$HOME]\"");
        terminal.wait_for("home=[]").unwrap();
    }
}
