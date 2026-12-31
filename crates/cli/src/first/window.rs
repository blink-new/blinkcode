//! Shows a page in the terminal and brings back what the person did. How it looks is decided here
//! and nowhere else.

use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crossterm::{
    event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, terminal,
};
use tokio::sync::mpsc;

use super::page::{Answer, Page};

#[derive(Debug, Clone, PartialEq)]
enum Press {
    Number(usize),
    Up,
    Down,
    Enter,
    Paste(String),
    /// So many letters wait for Enter: a key that is typed, or pasted where no marks stand around it.
    Letters(usize),
    Back,
    Resized,
}

pub enum Did {
    Chose(Answer),
    Pasted(String),
    WentBack,
}

/// As long as it is there the terminal shows nothing of what is typed or pasted.
pub struct Window {
    presses: mpsc::UnboundedReceiver<Press>,
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
    /// Rows of the page that is shown.
    rows: usize,
    /// Letters that wait for Enter.
    letters: usize,
}

impl Window {
    pub fn open() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        // Older Windows consoles have no such marks; there a paste arrives as keys.
        let _ = execute!(io::stderr(), EnableBracketedPaste);
        let (send, presses) = mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let reader = std::thread::spawn(move || {
            // The terminal is gone when reading fails, and with it the person.
            if read(&send, &stopped).is_err() {
                let _ = send.send(Press::Back);
            }
        });
        Ok(Self { presses, stop, reader: Some(reader), rows: 0, letters: 0 })
    }

    /// Puts the page in the place of the one before, and waits for the person.
    pub async fn ask(&mut self, page: &Page) -> Did {
        let mut marked = (!page.starts_unmarked).then_some(0);
        self.draw(page, marked);
        loop {
            match self.presses.recv().await.unwrap_or(Press::Back) {
                Press::Number(number) => {
                    if let Some(way) = page.ways.get(number.wrapping_sub(1)) {
                        return Did::Chose(way.answer.clone());
                    }
                }
                Press::Enter => {
                    if let Some(way) = marked.and_then(|at: usize| page.ways.get(at)) {
                        return Did::Chose(way.answer.clone());
                    }
                }
                Press::Up => marked = Some(marked.map_or(0, |at| at.saturating_sub(1))),
                Press::Down => {
                    let last = page.ways.len().saturating_sub(1);
                    marked = Some(marked.map_or(0, |at| (at + 1).min(last)));
                }
                Press::Paste(text) => {
                    self.letters = 0;
                    if page.takes_a_key {
                        return Did::Pasted(text);
                    }
                }
                Press::Letters(count) => self.letters = count,
                Press::Back => return Did::WentBack,
                Press::Resized => {}
            }
            self.draw(page, marked);
        }
    }

    /// A page without anything to choose. [`Self::ask`] works for it, too.
    pub fn show(&mut self, page: &Page) {
        self.draw(page, Some(0));
    }

    fn draw(&mut self, page: &Page, marked: Option<usize>) {
        let (cols, height) = terminal::size().map_or((80, 24), |(cols, rows)| (usize::from(cols), rows));
        let colors = std::env::var_os("NO_COLOR").is_none();
        let mut lines = rows(page, (marked, self.letters), cols.saturating_sub(1).max(20), colors);
        // What doesn't fit would push the top away, and then the next page can't take its place.
        lines.truncate(usize::from(height).saturating_sub(1).max(4));
        let mut text = self.erased();
        // Raw mode moves down without going back to the left.
        lines.iter().for_each(|line| text.push_str(&format!("{line}\r\n")));
        self.rows = lines.len();
        let _ = write!(io::stderr(), "{text}").and_then(|()| io::stderr().flush());
    }

    fn erased(&self) -> String {
        if self.rows == 0 { "\r".into() } else { format!("\x1b[{}A\r\x1b[J", self.rows) }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let _ = write!(io::stderr(), "{}", self.erased());
        let _ = execute!(io::stderr(), DisableBracketedPaste);
        let _ = terminal::disable_raw_mode();
    }
}

fn rows(page: &Page, (marked, letters): (Option<usize>, usize), width: usize, colors: bool) -> Vec<String> {
    let style = |code: &str, text: &str| {
        if colors && !text.is_empty() { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_owned() }
    };
    let cut = |text: &str, room: usize| -> String {
        if text.chars().count() <= room {
            return text.to_owned();
        }
        text.chars().take(room.saturating_sub(1)).chain(['…']).collect()
    };
    let version = concat!("   ", env!("CARGO_PKG_VERSION"));
    let mut out = vec![
        String::new(),
        format!("{} {}{}", style("34", "▍"), style("1", "Blink Code"), style("2", version)),
    ];
    let trouble = page.trouble.iter().flat_map(|words| wrap(words, width.saturating_sub(2)));
    out.extend(trouble.map(|line| format!("  {}", style("31", &line))));
    out.extend(wrap(&page.question, width.saturating_sub(2)).map(|line| format!("  {line}")));
    out.push(String::new());
    let names = page.ways.iter().map(|way| way.name.chars().count()).max().unwrap_or_default();
    for (at, way) in page.ways.iter().enumerate() {
        let is_marked = Some(at) == marked;
        let mark = if is_marked { style("34", "›") } else { " ".into() };
        let name = cut(&way.name, width.saturating_sub(5));
        let gap = " ".repeat(names.saturating_sub(name.chars().count()) + 2);
        let about = cut(&way.about, width.saturating_sub(5 + names + 2));
        let name = if is_marked { style("1", &name) } else { name };
        let about = if is_marked { about } else { style("2", &about) };
        out.push(format!("{mark} {}  {name}{gap}{about}", style("2", &(at + 1).to_string())));
    }
    if !page.ways.is_empty() {
        out.push(String::new());
    }
    if letters > 0 && page.takes_a_key {
        let words = format!("{letters} characters, not shown. Enter takes them as your key, esc drops them.");
        out.extend(wrap(&words, width.saturating_sub(2)).map(|line| format!("  {}", style("1", &line))));
        return out;
    }
    let leaves = if page.has_a_page_before { "esc goes back" } else { "esc leaves" };
    let keys = if page.ways.is_empty() {
        leaves.to_owned()
    } else if marked.is_none() {
        format!("↑↓ choose, or press its number, {leaves}")
    } else {
        format!("enter takes the marked one, {leaves}")
    };
    for hint in page.hints.iter().map(String::as_str).chain([keys.as_str()]) {
        out.extend(wrap(hint, width.saturating_sub(2)).map(|line| format!("  {}", style("2", &line))));
    }
    out
}

fn wrap(text: &str, width: usize) -> impl Iterator<Item = String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let last = lines.last().map_or(0, |line| line.chars().count());
        if last > 0 && last + 1 + word.chars().count() > width {
            lines.push(String::new());
        }
        if let Some(line) = lines.last_mut() {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines.into_iter()
}

fn read(send: &mpsc::UnboundedSender<Press>, stop: &AtomicBool) -> io::Result<()> {
    // Letters without marks around them: somebody types a key, or an old console pastes one.
    let mut letters = String::new();
    let mut follows = None;
    while !stop.load(Ordering::Relaxed) {
        let Some(event) =
            follows.take().map_or_else(|| next(Duration::from_millis(50)), |event| Ok(Some(event)))?
        else {
            continue;
        };
        let press = match event {
            Event::Paste(text) => {
                letters.clear();
                Press::Paste(text)
            }
            Event::Resize(..) => Press::Resized,
            Event::Key(key) => {
                let control = key.modifiers.contains(KeyModifiers::CONTROL);
                match key.code {
                    KeyCode::Char('c' | 'd') if control => Press::Back,
                    KeyCode::Esc if letters.is_empty() => Press::Back,
                    KeyCode::Esc => {
                        letters.clear();
                        Press::Letters(0)
                    }
                    KeyCode::Enter if !letters.is_empty() => Press::Paste(std::mem::take(&mut letters)),
                    KeyCode::Enter => Press::Enter,
                    KeyCode::Up => Press::Up,
                    KeyCode::Down => Press::Down,
                    KeyCode::Backspace => {
                        letters.pop();
                        Press::Letters(letters.chars().count())
                    }
                    KeyCode::Char(letter) if !control => {
                        // A number alone is a choice; with a letter right behind it, it begins a key.
                        let may_choose = letters.is_empty() && matches!(letter, '1'..='9');
                        if may_choose {
                            follows = next(Duration::from_millis(20))?;
                        }
                        if may_choose && !is_letter(&follows) {
                            Press::Number(letter as usize - '0' as usize)
                        } else {
                            letters.push(letter);
                            Press::Letters(letters.chars().count())
                        }
                    }
                    _ => continue,
                }
            }
            _ => continue,
        };
        // Whoever listened is gone when this fails, and the window closes.
        let _ = send.send(press);
    }
    Ok(())
}

fn is_letter(event: &Option<Event>) -> bool {
    matches!(event, Some(Event::Key(key)) if matches!(key.code, KeyCode::Char(_)))
}

/// What comes within this time. Windows tells about the release of a key too, right behind it, and
/// that is nothing anybody did.
fn next(patience: Duration) -> io::Result<Option<Event>> {
    let until = Instant::now() + patience;
    while event::poll(until.saturating_duration_since(Instant::now()))? {
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Release => {}
            event => return Ok(Some(event)),
        }
    }
    Ok(None)
}
