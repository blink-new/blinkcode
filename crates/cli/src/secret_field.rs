//! A line to paste a secret into. It shows how much arrived and never what, and nothing of it gets
//! into the scrollback, the clipboard or a history.

use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use crossterm::{
    event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, terminal,
};
use tokio::sync::mpsc;

/// More than any key or address, and less than a file somebody pasted by mistake.
const LONGEST: usize = 16 * 1024;

pub enum Input {
    Text(String),
    Cancel,
}

pub struct SecretField {
    inputs: mpsc::UnboundedReceiver<Input>,
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

impl SecretField {
    /// `words` ask for the secret. They come from here and not from the caller, because until the
    /// terminal has stopped to echo, whatever somebody pastes stands readable on the screen.
    pub fn open(words: &str) -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        // Older Windows consoles have no such marks; there a paste arrives as keys.
        let _ = execute!(io::stderr(), EnableBracketedPaste);
        above(words);
        let (send, inputs) = mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let reader = std::thread::spawn(move || {
            // The terminal is gone when reading fails, and with it the person.
            if read(&send, &stopped).is_err() {
                let _ = send.send(Input::Cancel);
            }
        });
        Ok(Self { inputs, stop, reader: Some(reader) })
    }

    pub async fn next(&mut self) -> Input {
        self.inputs.recv().await.unwrap_or(Input::Cancel)
    }

    /// Says something above a fresh, empty line.
    pub fn say(&self, text: &str) {
        above(text);
        show(0);
    }
}

fn above(text: &str) {
    // Raw mode moves down without going back to the left.
    let _ = write!(io::stderr(), "\r\x1b[K{}\r\n", blinkcode_tui::prose(text).replace('\n', "\r\n"));
}

impl Drop for SecretField {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let _ = write!(io::stderr(), "\r\x1b[K");
        let _ = execute!(io::stderr(), DisableBracketedPaste);
        let _ = terminal::disable_raw_mode();
    }
}

fn read(send: &mpsc::UnboundedSender<Input>, stop: &AtomicBool) -> io::Result<()> {
    let mut text = String::new();
    show(0);
    while !stop.load(Ordering::Relaxed) {
        if !event::poll(Duration::from_millis(50))? {
            continue;
        }
        match event::read()? {
            Event::Paste(pasted) => text.push_str(&pasted),
            // Windows tells about the release of a key too.
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                let control = key.modifiers.contains(KeyModifiers::CONTROL);
                match key.code {
                    KeyCode::Esc => drop(send.send(Input::Cancel)),
                    KeyCode::Char('c' | 'd') if control => drop(send.send(Input::Cancel)),
                    KeyCode::Char('u') if control => text.clear(),
                    KeyCode::Enter if !text.trim().is_empty() => {
                        drop(send.send(Input::Text(std::mem::take(&mut text))));
                    }
                    KeyCode::Backspace => drop(text.pop()),
                    KeyCode::Char(letter) if !control => text.push(letter),
                    _ => {}
                }
            }
            Event::Resize(..) => {}
            _ => continue,
        }
        if text.len() > LONGEST {
            text.clear();
        }
        show(text.chars().count());
    }
    Ok(())
}

fn show(count: usize) {
    let hint = match count {
        0 => "Paste here, or press Esc to cancel: ".to_owned(),
        count => format!("Pasted, {count} characters. Enter sends it, Esc cancels. "),
    };
    let _ = write!(io::stderr(), "\r\x1b[K{hint}").and_then(|()| io::stderr().flush());
}
