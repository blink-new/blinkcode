//! A person at the real program, in a terminal of the test.

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use blinkcode_testkit::{Answers, Key, Terminal, TerminalOptions};

use super::Stage;

/// The mode a session starts in depends on whether commands can be confined on this system. A
/// test that sees the mode or waits for a question says which one it means.
pub const ASKS: &[&str] = &["--permission-mode", "default"];

/// The program in a terminal, with the home and the project of the stage.
pub fn open(stage: &Stage, args: &[&str], more: &[(&str, &str)]) -> Terminal {
    open_in(Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15"), stage, args, more)
}

/// The same in a terminal that gives these answers.
pub fn open_in(answers: Answers, stage: &Stage, args: &[&str], more: &[(&str, &str)]) -> Terminal {
    start(env!("CARGO_BIN_EXE_blinkcode"), answers, stage, args, more)
}

/// Any shell, in which `BLINKCODE` is the program.
pub fn start_shell(shell: &str, stage: &Stage, args: &[&str], more: &[(&str, &str)]) -> Terminal {
    let more = [more, &[("BLINKCODE", env!("CARGO_BIN_EXE_blinkcode"))]].concat();
    start(shell, Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15"), stage, args, &more)
}

/// A shell of the person's, in which `$BLINKCODE` is the program.
#[cfg(unix)]
pub fn open_shell(stage: &Stage, script: &str, more: &[(&str, &str)]) -> Terminal {
    open_shell_in(Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15"), stage, script, more)
}

/// The same in a terminal that gives these answers.
#[cfg(unix)]
pub fn open_shell_in(answers: Answers, stage: &Stage, script: &str, more: &[(&str, &str)]) -> Terminal {
    let more = [more, &[("BLINKCODE", env!("CARGO_BIN_EXE_blinkcode"))]].concat();
    start("/bin/sh", answers, stage, &["-c", script], &more)
}

fn start(program: &str, answers: Answers, stage: &Stage, args: &[&str], more: &[(&str, &str)]) -> Terminal {
    let given = stage.command(&[]);
    let mut env: Vec<(String, String)> = given
        .as_std()
        .get_envs()
        .filter_map(|(name, value)| Some((name.to_str()?.to_owned(), value?.to_str()?.to_owned())))
        .collect();
    env.retain(|(name, _)| !more.iter().any(|(other, _)| other == name));
    env.extend(more.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())));
    env.retain(|(_, value)| !value.is_empty());
    let options = TerminalOptions {
        program: program.into(),
        args: args.iter().map(|argument| (*argument).to_owned()).collect(),
        cwd: stage.project.path().into(),
        env,
        rows: 40,
        cols: 100,
    };
    Terminal::start_with(options, answers).unwrap()
}

pub fn say(terminal: &Terminal, text: &str) {
    terminal.type_text(text).unwrap();
    // The page to choose a model on shows what follows the command.
    terminal.wait_for_marked(text.strip_prefix("/model ").unwrap_or(text)).unwrap();
    terminal.press(Key::Enter).unwrap();
}

/// The program asks for the account beside its first frames. Whoever changes the answers has to wait
/// until all of its questions are there, or some of them get the new answers.
pub fn until_looked(stage: &Stage, terminal: &Terminal) {
    let is_asked = |path: &str| stage.model.requests().iter().any(|one| one.path.starts_with(path));
    let paths = ["/api/v1/ai/key", "/api/v1/ai/credits", "/api/v1/plan"];
    terminal.wait_until("the account to be asked", |_| paths.iter().all(|path| is_asked(path))).unwrap();
}

/// Nothing that is typed on a page reaches the prompt.
pub fn close_the_page(terminal: &Terminal) {
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the prompt again", |screen| !screen.contains("esc back")).unwrap();
}

/// The last message of a request holds these words of the person and nothing else, apart from
/// what the program puts in front of the first ones: the state of the computer and what is at hand.
#[track_caller]
pub fn assert_said(request: &serde_json::Value, words: &str) {
    let text = super::last_text(request);
    let before = text.strip_suffix(words).unwrap_or_else(|| panic!("{words:?} doesn't end {text:?}"));
    let is_ours = before.starts_with("<environment>\n") && before.ends_with("\n\n");
    assert!(before.is_empty() || is_ours, "{before:?} stands before {words:?}");
}

/// As the model reads a paste, or anything else that the person did not write.
pub fn pasted(text: &str) -> String {
    format!("<pasted>\n{text}\n</pasted>")
}

pub fn leave(mut terminal: Terminal) -> u32 {
    // While it works, Ctrl+C stops the work and doesn't leave.
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    // A window that is drawn in pieces shows that too early now and then. The key has only stopped
    // the turn then, and has to come again.
    let pressed = Cell::new(None::<Instant>);
    let asks_again = |screen: &str| {
        // It may say first what it stops.
        let asks = screen.contains("ctrl+c again");
        if !asks && pressed.get().is_none_or(|at| at.elapsed() > Duration::from_secs(4)) {
            terminal.press(Key::Ctrl('c')).unwrap();
            pressed.set(Some(Instant::now()));
        }
        asks
    };
    terminal.wait_until("the question whether to leave", asks_again).unwrap();
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for_exit().unwrap()
}

/// The row at the beginning of the conversation that says where the session works, without the version at its end. What
/// it has changed and how it is called stand there as well.
pub fn row_of_the_folder(screen: &str) -> Option<&str> {
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    screen.lines().find_map(|row| Some(row.trim().strip_suffix(version)?.trim_end()))
}

/// Waits until this is the model of the moment: in the last line, or below the folder on the first screen.
pub fn wait_for_model(terminal: &Terminal, words: &str) {
    let is_there = |screen: &str| {
        let mut rows = screen.lines().filter(|line| !line.trim().is_empty());
        let first = rows.nth(1).is_some_and(|line| line.trim_start().starts_with(words));
        first || rows.next_back().is_some_and(|line| line.contains(words))
    };
    terminal.wait_until(&format!("the model {words:?}"), is_there).unwrap();
}

/// Waits for a sentence that may go over several rows.
pub fn wait_for_words(terminal: &Terminal, words: &str) {
    let close = |text: &str| text.split_whitespace().collect::<String>();
    terminal
        .wait_until(&format!("the words {words:?}"), |screen| close(screen).contains(&close(words)))
        .unwrap();
}

/// Column and row of the first letter of these words, or of the last one, where they stand first.
fn place(screen: &str, words: &str, is_end: bool) -> Option<(usize, usize)> {
    let (row, at, line) =
        screen.lines().enumerate().find_map(|(row, line)| Some((row, line.find(words)?, line)))?;
    let behind = if is_end { words.chars().count() - 1 } else { 0 };
    Some((line[..at].chars().count() + behind + 1, row + 1))
}

/// Where something is, once it has stood there for a moment. A person, too, clicks only what stands still: what
/// arrives between the look and the click moves the rows. Whoever ends a turn before the click has to wait for
/// its end as well, for a busy machine can take longer than this from one row to the next.
#[track_caller]
fn standing<T: Copy + PartialEq>(terminal: &Terminal, what: &str, find: impl Fn(&str) -> Option<T>) -> T {
    const STILL: Duration = Duration::from_millis(200);
    let last = Cell::new((None, Instant::now()));
    let is_still = |screen: &str| {
        let found = find(screen);
        if found != last.get().0 {
            last.set((found, Instant::now()));
        }
        found.is_some() && last.get().1.elapsed() >= STILL
    };
    terminal.wait_until(&format!("{what} to stand still"), is_still).unwrap();
    last.get().0.unwrap()
}

/// Press the button of the mouse on these words, where they stand first, and let it go.
///
/// It never clicks a second time by itself: what the first click opened moves the rows, too, and another one would
/// close it again.
#[track_caller]
pub fn click(terminal: &Terminal, words: &str) {
    let (col, row) = standing(terminal, &format!("{words:?}"), |screen| place(screen, words, false));
    terminal.send(format!("\x1b[<0;{col};{row}M\x1b[<0;{col};{row}m").as_bytes()).unwrap();
}

/// Until nothing of the turn arrives any more.
#[track_caller]
pub fn turn_ends(terminal: &Terminal) {
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
}

/// What the program put into the clipboard last, through the terminal, as it does over SSH.
pub fn copied(terminal: &Terminal) -> String {
    let raw = || String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    let last = |raw: &str| {
        let (_, code) = raw.rsplit_once("\x1b]52;c;")?;
        Some(code[..code.find(['\x07', '\x1b'])?].to_owned())
    };
    terminal.wait_until("the clipboard", |_| last(&raw()).is_some()).unwrap();
    decoded(&last(&raw()).unwrap())
}

/// Text from Base64.
pub fn decoded(base64: &str) -> String {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let values = base64.chars().filter_map(|letter| LETTERS.find(letter));
    let bits: String = values.map(|value| format!("{value:06b}")).collect();
    let bytes = (0..bits.len() / 8).map(|at| u8::from_str_radix(&bits[at * 8..at * 8 + 8], 2).unwrap());
    String::from_utf8(bytes.collect()).unwrap()
}

/// Mark with the mouse, from the first letter of `from` to the last one of `to`.
#[track_caller]
pub fn mark(terminal: &Terminal, from: &str, to: &str) {
    let both = |screen: &str| Some((place(screen, from, false)?, place(screen, to, true)?));
    let ((left, top), (right, bottom)) = standing(terminal, &format!("{from:?} and {to:?}"), both);
    let events = format!("\x1b[<0;{left};{top}M\x1b[<32;{right};{bottom}M\x1b[<0;{right};{bottom}m");
    terminal.send(events.as_bytes()).unwrap();
}

/// While somebody reads: up, one block for each key, until the mark stands on this one.
#[track_caller]
pub fn go_up_to(terminal: &Terminal, block: &str) {
    let marked = |screen: &str| screen.lines().find(|row| row.contains('▸')).map(str::to_owned);
    let mut screen = terminal.wait_for("▸").unwrap();
    let is_there =
        |row: &str| row.split_once('▸').is_some_and(|(_, rest)| rest.trim_start().starts_with(block));
    while !screen.lines().any(is_there) {
        let before = marked(&screen);
        terminal.press(Key::Up).unwrap();
        screen = terminal.wait_until("the mark to move", |screen| marked(screen) != before).unwrap();
    }
}
