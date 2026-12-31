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

/// A shell of the person's, in which `$BLINKCODE` is the program.
#[cfg(unix)]
pub fn open_shell(stage: &Stage, script: &str, more: &[(&str, &str)]) -> Terminal {
    let more = [more, &[("BLINKCODE", env!("CARGO_BIN_EXE_blinkcode"))]].concat();
    let answers = Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15");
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
    terminal.wait_for(&format!("› {text}")).unwrap();
    terminal.press(Key::Enter).unwrap();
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
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    // A window that is drawn in pieces shows that too early now and then. The key has only stopped
    // the turn then, and has to come again.
    let pressed = Cell::new(None::<Instant>);
    let asks_again = |screen: &str| {
        let asks = screen.contains("ctrl+c again leaves");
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

/// Waits until the line at the very bottom has these words, such as the model of the moment.
pub fn wait_for_bottom(terminal: &Terminal, words: &str) {
    let is_there = |screen: &str| {
        screen.lines().rev().find(|line| !line.trim().is_empty()).is_some_and(|line| line.contains(words))
    };
    terminal.wait_until(&format!("{words:?} at the bottom"), is_there).unwrap();
}

/// Press the button of the mouse on these words, where they stand first, and let it go.
#[track_caller]
pub fn click(terminal: &Terminal, words: &str) {
    let screen = terminal.screen();
    let place = screen.lines().enumerate().find_map(|(row, line)| Some((row, line.find(words)?, line)));
    let (row, at, line) = place.unwrap_or_else(|| panic!("{words:?} is not on the screen:\n{screen}"));
    let col = line[..at].chars().count();
    for end in ["M", "m"] {
        terminal.send(format!("\x1b[<0;{};{}{end}", col + 1, row + 1).as_bytes()).unwrap();
    }
}
