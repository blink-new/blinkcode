//! What goes wrong in other terminals' programs, tried in the real one: codes that leak, rows that come
//! twice, a cursor in the wrong place, and a window that is gone.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{process::Command, time::Duration};

use blinkcode_testkit::{
    Answers, Key, Reply, Terminal,
    look::{Marks as _, has_begun, is_chosen, is_idle},
};
use serde_json::{Value, json};
use support::{person::*, *};

fn raw(terminal: &Terminal) -> String {
    String::from_utf8_lossy(&terminal.raw_output()).into_owned()
}

fn wait_for_the_end(terminal: &Terminal) {
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
}

fn run(id: &str, command: &str) -> Reply {
    Reply::tool_calls(&[(id, "Bash", json!({"command": command}))])
}

const BASH: &[&str] = &["--permission-mode", "default", "--allowed-tools", "Bash"];

/// Whether something but the ground of the terminal is behind these words.
fn is_painted(terminal: &Terminal, words: &str) -> bool {
    let shown = terminal.screen_with_colors();
    let at = shown.find(words).unwrap_or_else(|| panic!("{words:?} is not in {shown:?}"));
    let mut painted = false;
    for code in shown[..at].split("\x1b[").skip(1) {
        let Some((numbers, _)) =
            code.split_once('m').filter(|(numbers, _)| !numbers.contains(['H', 'J', 'K']))
        else {
            continue;
        };
        for number in numbers.split(';') {
            match number {
                "" | "0" | "49" => painted = false,
                "40" | "41" | "42" | "43" | "44" | "45" | "46" | "47" | "48" => painted = true,
                _ => {}
            }
        }
    }
    painted
}

/// TUI-041, TUI-042: a tool leaves its color on, and another one prints so many colors that the cut goes
/// through a code.
#[tokio::test(flavor = "multi_thread")]
async fn colors_of_a_tool_stay_in_its_output() {
    let stage = Stage::new([run("a", "sh one"), run("b", "sh many"), Reply::text("Both have failed.")]).await;
    // In files, so that the commands themselves have no codes in them.
    stage.write("one", "printf '\\033[41mred and never reset'; exit 1");
    stage.write("many", "for n in $(seq 4000); do printf '\\033[38;2;105;120;200mword%s ' $n; done; exit 1");
    let terminal = open(&stage, BASH, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "go");
    terminal.wait_for("Both have failed.").unwrap();
    wait_for_the_end(&terminal);
    let screen = terminal.screen();
    assert!(screen.contains("red and never reset") && screen.contains("word1 word2"), "{screen}");
    for piece in ["38;2", "105;120", "[41m", "200m"] {
        assert!(!screen.contains(piece), "{piece} is visible in\n{screen}");
    }
    // One word each: between two the terminal moves its cursor.
    for words in ["Both", "failed", "Ask first"] {
        assert!(!is_painted(&terminal, words), "{words} has a color of the tool behind it");
    }
}

/// TUI-081: an answer of 500 rows. The screen is never wiped, and what is written stays in proportion to
/// what is new.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_answer_never_wipes_the_screen() {
    let answer: String = (1..=500).map(|line| format!("- line {line} of a long answer\n")).collect();
    for inline in [false, true] {
        let stage = Stage::new([Reply::text(&answer)]).await;
        let args: &[&str] = if inline { &["--inline"] } else { &[] };
        let terminal = open(&stage, args, &[]);
        terminal.wait_until("the session to begin", has_begun).unwrap();
        say(&terminal, "go");
        let before = terminal.raw_output().len();
        terminal.wait_for("line 500 of a long answer").unwrap();
        wait_for_the_end(&terminal);
        let written = String::from_utf8_lossy(&terminal.raw_output()[before..]).into_owned();
        assert!(!written.contains("\x1b[2J") && !written.contains("\x1b[3J"), "wiped, inline: {inline}");
        println!("inline {inline}: {} bytes for {}", written.len(), answer.len());
        assert!(written.len() < 40 * answer.len(), "{} bytes for {}", written.len(), answer.len());
    }
}

/// TUI-083, TUI-085, TUI-099: three commands at once that end in another order, a window that changes its
/// width twice, and a list that opens and closes twenty times. In the scrollback every row is there once,
/// and no empty rows have piled up.
#[tokio::test(flavor = "multi_thread")]
async fn the_scrollback_has_every_row_once() {
    for (delay, pause) in [(0, 200), (150, 200), (150, 40)] {
        every_row_once(slow(delay), pause).await;
    }
}

/// The same where the answer about the cursor comes long after the first frame, or never: a busy computer, a
/// slow line, a terminal that says nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_answer_costs_no_empty_rows() {
    for answers in [slow(700), Answers::none()] {
        every_row_once(answers, 40).await;
    }
}

/// A terminal that shows what comes at once, and not only whole frames: the part that is drawn again and again never
/// goes away for a moment, also where the terminal never says where it stands.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_blinks_while_an_answer_grows() {
    let without_frames = slow(0).also("\x1b[?2026$p", "");
    for (what, answers) in [("says nothing", Answers::none()), ("has no whole frames", without_frames)] {
        let long: String = (1..=80).map(|line| format!("- row {line} of it\n")).collect();
        let stage = Stage::new([Reply::text(&long).with_pause(Duration::from_millis(4))]).await;
        let terminal = open_in(answers, &stage, &["--inline"], &[]);
        terminal.wait_until("the session to begin", has_begun).unwrap();
        say(&terminal, "go");
        terminal.wait_for("row 80 of it").unwrap();
        wait_for_the_end(&terminal);
        let blinks = terminal.blinks(40, 100).unwrap();
        // One is written over from its left, and for a moment the indent covers a short one.
        assert!(blinks <= 1, "{what}: {blinks} rows were blank for a moment");
    }
}

/// Answers after so many milliseconds.
fn slow(delay: u64) -> Answers {
    Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15").after(Duration::from_millis(delay))
}

/// In a terminal that gives these answers, and gets another size after each `pause` in milliseconds.
async fn every_row_once(answers: Answers, pause: u64) {
    let part = |name: &str, wait: &str| json!({"command": format!("sleep {wait}; for n in $(seq 3); do echo {name} $n; done; false")});
    let calls = [
        ("a", "Bash", part("slow", "0.6")),
        ("b", "Bash", part("quick", "0")),
        ("c", "Bash", part("middle", "0.3")),
    ];
    let long: String = (1..=60).map(|line| format!("- row {line} of it\n")).collect();
    // Slow enough that the answer grows beyond the window frame by frame.
    let long = Reply::text(&long).with_pause(Duration::from_millis(2));
    let stage = Stage::new([Reply::tool_calls(&calls), long, Reply::text("The end.")]).await;
    let terminal = open_in(answers, &stage, &[BASH, &["--inline"]].concat(), &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "go");
    terminal.wait_for("row 60 of it").unwrap();
    wait_for_the_end(&terminal);
    for cols in [99, 100] {
        terminal.resize(40, cols).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        std::thread::sleep(Duration::from_millis(pause));
    }
    for _ in 0..20 {
        terminal.type_text("/").unwrap();
        terminal.wait_for_marked("/help").unwrap();
        terminal.press(Key::Backspace).unwrap();
        terminal.wait_until("the list to close", |screen| !screen.contains("/help")).unwrap();
    }
    say(&terminal, "and now?");
    terminal.wait_for("The end.").unwrap();
    wait_for_the_end(&terminal);
    let all = terminal.scrollback();
    for line in 1..=60 {
        let row = format!("row {line} of it\n");
        assert_eq!(all.matches(&row).count(), 1, "{row:?} in\n{all}");
    }
    for name in ["slow", "quick", "middle"] {
        for n in 1..=3 {
            assert_eq!(all.matches(&format!("{name} {n}\n")).count(), 1, "{name} {n} in\n{all}");
        }
    }
    let longest =
        all.split(|letter: char| !letter.is_whitespace()).map(|gap| gap.matches('\n').count()).max();
    assert!(longest.unwrap() < 12, "{longest:?} empty rows in\n{all}");
}

/// TUI-086: a prompt of 15 lines in a window of 10 rows. The line one writes in is always there.
#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_that_is_higher_than_the_window() {
    for args in [&[][..], &["--inline"]] {
        let stage = Stage::new([]).await;
        let terminal = open(&stage, args, &[]);
        terminal.wait_until("the session to begin", has_begun).unwrap();
        terminal.resize(10, 60).unwrap();
        for line in 1..=15 {
            terminal.type_text(&format!("line {line}")).unwrap();
            let is_there =
                |_: &str| terminal.before_cursor().is_some_and(|row| row.ends_with(&format!("line {line}")));
            terminal.wait_until(&format!("the cursor behind line {line}, {args:?}"), is_there).unwrap();
            if line < 15 {
                terminal.press(Key::Ctrl('j')).unwrap();
            }
        }
    }
}

/// TUI-095: the last words have no line end, and the line to the model stays open behind them.
#[tokio::test(flavor = "multi_thread")]
async fn the_last_words_are_there_while_the_line_is_open() {
    let stage = Stage::new([Reply::text("These are the very last words of it").hangs_after(8)]).await;
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "go");
    let screen = terminal.wait_for("the very last words of it").unwrap();
    assert!(screen.contains("esc stop"), "it still waits\n{screen}");
}

/// TUI-174, TUI-210: the terminal's own cursor stands where one writes, in every field. Magnifiers and
/// input methods follow it.
#[tokio::test(flavor = "multi_thread")]
async fn the_cursor_is_where_somebody_writes() {
    let question = json!({"questions": [{"question": "Which one?", "header": "One", "multiSelect": false,
        "options": [{"label": "A", "description": "a"}, {"label": "B", "description": "b"}]}]});
    let stage = Stage::new([
        Reply::text("First."),
        Reply::tool_calls(&[("q", "AskUserQuestion", question)]),
        Reply::text("Thank you."),
    ])
    .await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    let writes = |place: &str, words: &str| {
        terminal.type_text(words).unwrap();
        let end: String = words.chars().skip(words.chars().count().saturating_sub(4)).collect();
        let is_there =
            |_: &str| terminal.before_cursor().is_some_and(|row| row.trim_end().ends_with(end.trim()));
        terminal.wait_until(&format!("the cursor behind {end:?} in {place}"), is_there).unwrap();
    };
    writes("a prompt over three rows", &format!("{} 한국어 end", "many words in one long line ".repeat(8)));
    terminal.press(Key::Ctrl('u')).unwrap();
    writes("a command", "!echo hi");
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.press(Key::Backspace).unwrap();
    writes("a list over the prompt", "/theme li");
    terminal.press(Key::Escape).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    say(&terminal, "go");
    terminal.wait_for("First.").unwrap();
    wait_for_the_end(&terminal);
    terminal.press(Key::Ctrl('o')).unwrap();
    terminal.wait_for("/ search").unwrap();
    writes("the search", "/First");
    terminal.press(Key::Escape).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "ask me");
    terminal.wait_until("the mark", |screen| is_chosen(screen, "1 ")).unwrap();
    writes("an answer in own words", "neither");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Thank you.").unwrap();
}

/// TUI-166: without any color each changed line has its sign.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_can_be_read_without_colors() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\ntwo\n");
    let edit = json!({"file_path": path, "old_string": "two", "new_string": "three"});
    stage.model.push(Reply::tool_calls(&[("e", "Edit", edit)]));
    let terminal = open(&stage, ASKS, &[("NO_COLOR", "1")]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "go");
    let screen = terminal.wait_for("Yes, this once").unwrap();
    let row = |words: &str| {
        screen.lines().find(|row| row.trim_end().ends_with(words)).unwrap_or_default().to_owned()
    };
    assert!(row(" two").contains('−') && row(" three").contains('+'), "{screen}");
}

/// TUI-303, TUI-317: the window is closed while a command runs. The program ends, nothing it started goes
/// on, and the next one has the last word.
#[tokio::test(flavor = "multi_thread")]
async fn a_window_that_is_closed_loses_nothing() {
    let wait = "echo begun; while :; do date +%s%N > beat; sleep 0.05; done";
    let stage =
        Stage::new([Reply::text("The first answer."), run("a", wait), Reply::text("On again.")]).await;
    let mut terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "one");
    terminal.wait_for("The first answer.").unwrap();
    wait_for_the_end(&terminal);
    say(&terminal, "two");
    let beat = || std::fs::read_to_string(stage.project.path().join("beat")).unwrap_or_default();
    terminal.wait_until("the command to run", |_| !beat().is_empty()).unwrap();
    let id = terminal.process_id().unwrap().to_string();
    assert!(Command::new("kill").args(["-HUP", &id]).status().unwrap().success());
    terminal.wait_for_exit().unwrap();
    let last = beat();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(beat(), last, "the command went on");

    let terminal = open(&stage, &["--permission-mode", "bypass", "--continue"], &[]);
    // The conversation comes back piece by piece.
    let is_back = |screen: &str| {
        screen.marks("two") && ["The first answer.", "echo begun"].iter().all(|words| screen.contains(words))
    };
    terminal.wait_until("the whole conversation", is_back).unwrap();
    say(&terminal, "go on");
    terminal.wait_for("On again.").unwrap();
    let asked: Value = stage.asked().last().unwrap().clone();
    assert!(asked.to_string().contains("The first answer."), "{asked}");
}

/// TUI-316: at the bottom of the terminal, with ten lines that were never sent. What the shell prints next
/// stands under everything, and one line says how to come back.
#[tokio::test(flavor = "multi_thread")]
async fn the_shell_goes_on_below_the_last_row() {
    let stage = Stage::new([Reply::text("It is done.")]).await;
    let script = "for n in $(seq 50); do echo before $n; done; \"$BLINKCODE\" --inline; echo after";
    let terminal = open_shell(&stage, script, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "go");
    terminal.wait_for("It is done.").unwrap();
    wait_for_the_end(&terminal);
    for line in 1..=10 {
        // Several lines at once would be a paste.
        terminal.type_text(&format!("draft {line}")).unwrap();
        terminal.wait_for(&format!("draft {line}")).unwrap();
        terminal.press(Key::Ctrl('j')).unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }
    terminal.wait_for("draft 10").unwrap();
    let id = terminal.process_id().unwrap().to_string();
    // The program itself is the child of the shell.
    let child = Command::new("pgrep").args(["-P", &id]).output().unwrap().stdout;
    let child = String::from_utf8(child).unwrap().trim().to_owned();
    assert!(Command::new("kill").args(["-TERM", &child]).status().unwrap().success());
    terminal.wait_for("after").unwrap();
    let all = terminal.scrollback();
    let rows: Vec<&str> = all.lines().map(str::trim_end).filter(|row| !row.is_empty()).collect();
    assert_eq!(rows.last(), Some(&"after"), "{all}");
    assert!(all.contains("--resume"), "how to come back\n{all}");
    assert!(!all.contains("draft 3") && !is_idle(&all), "{all}");
    for n in [1, 25, 50] {
        assert_eq!(all.matches(&format!("before {n}\n")).count(), 1, "{all}");
    }
    assert!(!raw(&terminal).contains("\x1b[?1049h"));
}

/// Ctrl+Z in the terminal's own scrollback: the shell writes below what is done, and after `fg` the prompt
/// stands below what the shell has written.
#[tokio::test(flavor = "multi_thread")]
async fn the_shell_has_the_terminal_in_between() {
    let stage = Stage::new([Reply::text("It is done."), Reply::text("On again.")]).await;
    let script = "set -m; \"$BLINKCODE\" --inline; echo said by the shell; sleep 0.3; fg; echo after";
    // The `sh` of a Mac doesn't go on with a script after a program in it was stopped.
    let shell = if cfg!(target_os = "macos") { "/bin/dash" } else { "/bin/sh" };
    let terminal = open_shell(&stage, &format!("exec {shell} -c '{script}'"), &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "go");
    terminal.wait_for("It is done.").unwrap();
    wait_for_the_end(&terminal);
    terminal.type_text("half a prompt").unwrap();
    terminal.wait_for("half a prompt").unwrap();
    terminal.press(Key::Ctrl('z')).unwrap();
    let is_back = |screen: &str| {
        screen.split_once("said by the shell").is_some_and(|(_, below)| below.contains("half a prompt"))
    };
    terminal.wait_until("the prompt below the shell's words", is_back).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("On again.").unwrap();
    wait_for_the_end(&terminal);
    let all = terminal.scrollback();
    for words in ["It is done.", "said by the shell", "half a prompt", "On again.", "Ask a follow-up"] {
        assert_eq!(all.matches(words).count(), 1, "{words:?} in\n{all}");
    }
}

/// A modern terminal also says when a key goes up. After Ctrl+Z that comes while the shell begins to read, and it
/// would stand in front of the next command.
#[tokio::test(flavor = "multi_thread")]
async fn the_shell_never_reads_what_the_terminal_says_to_us() {
    let stage = Stage::new([]).await;
    let script = "set -m; \"$BLINKCODE\"; echo said by the shell; IFS= read -r line; echo \"it read <$line>\"; sleep 0.5; fg";
    let shell = if cfg!(target_os = "macos") { "/bin/dash" } else { "/bin/sh" };
    // The key goes up just before the reports are switched off, and all it says is on its way for a while.
    let answers = Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")
        .also("\x1b[<u", "\x1b[122;1:3u")
        .after(Duration::from_millis(80));
    let terminal = open_shell_in(answers, &stage, &format!("exec {shell} -c '{script}'"), &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.press(Key::Ctrl('z')).unwrap();
    terminal.wait_for("said by the shell").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    terminal.type_text("ls\r").unwrap();
    terminal.wait_for("it read <").unwrap();
    assert!(raw(&terminal).contains("it read <ls>"), "{}", terminal.screen());
    // Back again, the keys can be told apart as before.
    terminal.wait_until("the program to come back", is_idle).unwrap();
    terminal.type_text("on with it").unwrap();
    terminal.wait_for_marked("on with it").unwrap();
    assert_eq!(raw(&terminal).matches("\x1b[>7u").count(), 2, "switched on again");
}

/// Every way out leaves the shell a clean line, and one that says how to go on. Also over a slow link, where the last
/// key goes up when we have left.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_leaves_reads_how_to_go_on() {
    let ways: [&dyn Fn(&Terminal); 3] =
        [&|terminal| say(terminal, "/exit"), &|terminal| say(terminal, "/quit"), &|terminal| {
            terminal.press(Key::Ctrl('c')).unwrap();
            terminal.wait_for("ctrl+c again leaves").unwrap();
            terminal.press(Key::Ctrl('c')).unwrap();
        }];
    for leave in ways {
        let stage = Stage::new([Reply::text("Hello.")]).await;
        let answers = Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")
            .also("\x1b[<u", "\x1b[99;5:3u")
            .after(Duration::from_millis(200));
        let script = "\"$BLINKCODE\"; printf \"$ \"; IFS= read -r line; echo \"it read <$line>\"";
        let terminal = open_shell_in(answers, &stage, script, &[]);
        terminal.wait_until("the session to begin", has_begun).unwrap();
        say(&terminal, "hi");
        terminal.wait_for("Hello.").unwrap();
        wait_for_the_end(&terminal);
        leave(&terminal);
        terminal.wait_for("$ ").unwrap();
        std::thread::sleep(Duration::from_millis(400));
        let screen = terminal.screen();
        let rows: Vec<&str> = screen.lines().map(str::trim_end).filter(|row| !row.is_empty()).collect();
        assert!(rows.len() == 2 && rows[0].starts_with("To go on: blinkcode --resume "), "{screen}");
        assert_eq!(rows[1], "$", "{screen}");
        terminal.type_text("ls\r").unwrap();
        terminal.wait_for("it read <ls>").unwrap();
    }
}
