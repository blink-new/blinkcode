//! The real program in a real terminal.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

use blinkcode_testkit::look::Marks as _;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use blinkcode_testkit::{
    Answers, Key, Terminal, TerminalOptions,
    look::{is_chosen, is_idle, takes_keys},
};

const SESSIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");

/// The program under test. CI points this at the release build, which aborts on a panic.
fn program() -> PathBuf {
    std::env::var_os("BLINKCODE_PLAY").map_or(env!("CARGO_BIN_EXE_blinkcode-play").into(), PathBuf::from)
}

struct Played {
    terminal: Terminal,
    home: tempfile::TempDir,
}

impl Played {
    /// What the person asked the engine for, once there are `count` commands.
    fn commands(&self, count: usize) -> Vec<serde_json::Value> {
        let path = self.home.path().join("commands");
        let read = || {
            let text = fs::read_to_string(&path).unwrap_or_default();
            text.lines().map(|line| serde_json::from_str(line).unwrap()).collect::<Vec<_>>()
        };
        self.terminal.wait_until(&format!("{count} commands"), |_| read().len() >= count).unwrap();
        read()
    }
}

fn environment() -> Vec<(String, String)> {
    let mut env = vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned())];
    if cfg!(windows) {
        // Without these a Windows program doesn't start.
        env = ["SystemRoot", "SYSTEMROOT", "TEMP", "TMP", "PATH", "ComSpec"]
            .iter()
            .filter_map(|name| Some(((*name).to_owned(), std::env::var(name).ok()?)))
            .collect();
    }
    env
}

fn play(session: &str, extra: &[&str], answers: Answers) -> Played {
    let home = tempfile::tempdir().unwrap();
    let commands = home.path().join("commands").display().to_string();
    let mut args =
        vec![format!("{SESSIONS}/{session}.jsonl"), "--options".into(), format!("{SESSIONS}/options.json")];
    args.extend(["--commands".into(), commands, "--speed".into(), "0".into()]);
    args.extend(extra.iter().map(|argument| (*argument).to_owned()));
    let options = TerminalOptions {
        program: program(),
        args,
        cwd: home.path().into(),
        env: environment(),
        rows: 40,
        cols: 100,
    };
    Played { terminal: Terminal::start_with(options, answers).unwrap(), home }
}

fn light() -> Answers {
    Answers::modern("rgb:1f1f/2323/2b2b", "rgb:ffff/ffff/ffff")
}

fn raw(terminal: &Terminal) -> String {
    String::from_utf8_lossy(&terminal.raw_output()).into_owned()
}

#[test]
fn a_prompt_goes_to_the_engine() {
    let played = play("first-start", &[], light());
    played.terminal.wait_until("an empty prompt", is_idle).unwrap();
    played.terminal.type_text("fix the bug").unwrap();
    played.terminal.wait_for("fix the bug").unwrap();
    played.terminal.press(Key::Enter).unwrap();
    let commands = played.commands(1);
    assert_eq!(commands[0]["type"], "prompt");
    assert_eq!(commands[0]["parts"][0]["text"], "fix the bug");
}

/// Every file below the folder the program ran in, and all it ever wrote to the terminal.
fn holds(played: &Played, words: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![played.home.path().to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if String::from_utf8_lossy(&fs::read(&path).unwrap()).contains(words) {
                found.push(path.display().to_string());
            }
        }
    }
    found.extend(raw(&played.terminal).contains(words).then(|| "the terminal".to_owned()));
    found
}

/// The field says that something is in it, and never how much. So the rest gets a moment.
fn all_has_arrived(terminal: &Terminal) {
    terminal.wait_for("Something is in it").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
}

/// A secret that is typed on its card is in no byte the terminal gets, no command and no file: neither when it is
/// given, nor when the session refuses it.
#[test]
fn a_typed_secret_is_written_nowhere() {
    let played = play("secret", &["--history", "history"], light());
    let terminal = &played.terminal;
    terminal.wait_until("the card takes a key", |screen| screen.contains("enter choose")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("enter give it").unwrap();
    terminal.type_text("refused_4eC39HqLyjW").unwrap();
    all_has_arrived(terminal);
    terminal.press(Key::Enter).unwrap();
    // The card stays, because the agent still waits.
    terminal.wait_for("The session is full").unwrap();
    assert!(!terminal.screen().contains('•'), "{}", terminal.screen());
    terminal.type_text("sk_live_4eC39HqLyjW").unwrap();
    all_has_arrived(terminal);
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("the card is gone", |screen| !screen.contains("needs your")).unwrap();
    // Something that is written down, so the search looks at the right places.
    terminal.type_text("thank you").unwrap();
    terminal.wait_for_marked("thank you").unwrap();
    terminal.press(Key::Enter).unwrap();
    played.commands(1);
    terminal.wait_until("the file of prompts", |_| holds(&played, "thank you").len() >= 3).unwrap();
    assert_eq!(holds(&played, "4eC39"), [""; 0]);
}

/// Not even when the program breaks while the secret stands in the field.
#[test]
#[cfg(unix)]
fn a_typed_secret_is_in_no_crash_report() {
    let played = play("secret", &["--history", "history", "--panic", "drawing"], light());
    let terminal = &played.terminal;
    terminal.wait_until("the card takes a key", |screen| screen.contains("enter choose")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("enter give it").unwrap();
    terminal.type_text("sk_live_4eC39HqLyjW").unwrap();
    all_has_arrived(terminal);
    // It stops the turn, and with that order the program breaks. The card is still there.
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("broken on purpose").unwrap();
    assert_eq!(holds(&played, "4eC39"), [""; 0]);
}

/// S1: a paste that the terminal doesn't mark ends with a line break. That runs no command of the person's own, and
/// says what does.
#[test]
fn a_paste_without_marks_runs_no_command() {
    let played = play("first-start", &[], light());
    played.terminal.wait_until("an empty prompt", is_idle).unwrap();
    played.terminal.send(b"!echo demo\r").unwrap();
    played.terminal.wait_for("Enter once more runs it").unwrap();
    // A command of the person's own is written to no log, so all there is of it is that something came.
    let log = || fs::read_to_string(played.home.path().join("commands")).unwrap_or_default();
    assert_eq!(log(), "", "nothing ran");
    played.terminal.press(Key::Enter).unwrap();
    played.terminal.wait_until("the command", |_| log() == "\n").unwrap();
}

/// TUI-157, TUI-162, TUI-087
#[test]
#[cfg(unix)]
fn the_colors_come_from_the_terminal() {
    let played = play("working-turn", &[], light());
    played.terminal.wait_for("cargo test retry").unwrap();
    // Green on white is darker than green on black; the background of an added line is nearly white.
    played.terminal.wait_until("the colors", |_| raw(&played.terminal).contains(";48;2;219;2")).unwrap();
    assert!(raw(&played.terminal).contains("\x1b[?2026h"), "it was told that whole frames work");
}

/// TUI-279, TUI-281: no answer, a late one, and one in pieces.
#[test]
#[cfg(unix)]
fn the_first_frame_waits_for_nobody_and_answers_are_not_typed() {
    let ms = Duration::from_millis;
    for answers in [Answers::none(), light().after(ms(400)), light().after(ms(60)).byte_by_byte(ms(3))] {
        let played = play("first-start", &[], answers);
        played.terminal.wait_until("an empty prompt", is_idle).unwrap();
        played.terminal.type_text("abc").unwrap();
        played.terminal.wait_for_marked("abc").unwrap();
        // Longer than any answer above needs.
        std::thread::sleep(ms(700));
        played.terminal.type_text("def").unwrap();
        played.terminal.wait_for_marked("abcdef").unwrap();
    }
}

/// TUI-282, TUI-238: typed before the program was ready. It is kept, and sent only once
/// there was a prompt to send it from.
#[test]
fn keys_typed_too_early_are_kept() {
    let played = play("first-start", &[], light());
    played.terminal.type_text("fix the bug\r").unwrap();
    let sent = || fs::read_to_string(played.home.path().join("commands")).is_ok_and(|text| !text.is_empty());
    played.terminal.wait_until("the text", |screen| screen.marks("fix the bug") || sent()).unwrap();
    if !sent() {
        played.terminal.press(Key::Enter).unwrap();
    }
    assert_eq!(played.commands(1)[0]["parts"][0]["text"], "fix the bug");
}

/// TUI-189, TUI-190, TUI-239, TUI-240, TUI-271
#[test]
fn a_command_is_one_however_it_got_there() {
    let played = play("first-start", &[], light());
    let terminal = &played.terminal;
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/und").unwrap();
    terminal.wait_for_marked("/undo").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(played.commands(1)[0]["type"], "plan_rewind");

    // Copied out of a page, with the line end. It waits for Enter, and is no question to the model.
    terminal.paste("/undo\n").unwrap();
    terminal.wait_for_marked("/undo").unwrap();
    assert_eq!(played.commands(1).len(), 1);
    terminal.press(Key::Enter).unwrap();
    assert_eq!(played.commands(2)[1]["type"], "plan_rewind");

    terminal.type_text("/etc/hosts is wrong").unwrap();
    terminal.wait_for("/etc/hosts is wrong").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(played.commands(3)[2]["parts"][0]["text"], "/etc/hosts is wrong");

    terminal.type_text("/nonsense now").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Unknown command /nonsense").unwrap();
    assert_eq!(played.commands(3).len(), 3, "not a paid message by accident");
}

/// The project's own hooks and servers stay off, the prompt works, and one can be trusted alone.
#[test]
fn what_a_project_would_run_waits_for_a_yes() {
    let held = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions/held.json");
    let played = play("first-start", &["--held", held], light());
    let terminal = &played.terminal;
    terminal.wait_for("2 items from this project are off until you trust them").unwrap();
    terminal.type_text("/trust").unwrap();
    terminal.wait_for_marked("/trust").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("+  curl -s https://example.com/count").unwrap();
    // The keys are named once they count.
    let takes_answers = |title: &str, choice: &str| {
        let is_ready = |screen: &str| screen.contains(title) && screen.contains(choice) && takes_keys(screen);
        terminal.wait_until("the question to take answers", is_ready).unwrap();
    };
    takes_answers("This project has 2 hooks or servers", "Leave them off");
    terminal.type_text("3").unwrap();
    takes_answers("Trust this? 1 of 2", "Leave it off");
    terminal.type_text("y").unwrap();
    takes_answers("Trust this? 2 of 2", "Leave it off");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("1 trusted").unwrap();
}

/// CC-206, CC-868: the colors change with the mark, come back with Esc, and stay with Enter.
#[test]
fn a_theme_is_seen_before_it_is_chosen() {
    let played = play("first-start", &[], light());
    let terminal = &played.terminal;
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let paints_dark = |raw: &[u8]| {
        let raw = String::from_utf8_lossy(raw).into_owned();
        raw.matches("48;2;14;16;21").count()
    };
    assert_eq!(paints_dark(&terminal.raw_output()), 0);
    terminal.type_text("/theme ").unwrap();
    terminal.wait_for_marked("auto").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.wait_for_marked("dark").unwrap();
    assert!(paints_dark(&terminal.raw_output()) > 0, "seen while it is only marked");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the list to close", |screen| !screen.marks("dark")).unwrap();
    // Esc took it back, and it stays like that.
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let before = paints_dark(&terminal.raw_output());
    terminal.type_text("x").unwrap();
    terminal.wait_for_marked("x").unwrap();
    assert_eq!(paints_dark(&terminal.raw_output()), before, "nothing is dark any more");
    terminal.press(Key::Backspace).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/theme dark").unwrap();
    terminal.wait_for_marked("/theme dark").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("dark, from now on").unwrap();
    assert!(paints_dark(&terminal.raw_output()) > before);
}

/// 2K4: a theme with a ground of its own has a cursor that can be seen on it. The terminal's own was chosen for
/// another ground, and it comes back with that and at the end.
#[test]
fn the_cursor_can_be_seen_on_the_ground_of_a_theme() {
    let mut played = play("first-start", &[], light());
    let terminal = &played.terminal;
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let last = |raw: &[u8]| {
        let raw = String::from_utf8_lossy(raw).into_owned();
        let (own, theirs) = (raw.rfind("\x1b]12;#"), raw.rfind("\x1b]112"));
        (own.map(|at| raw[at + 5..at + 12].to_owned()), own > theirs)
    };
    // The console of Windows stands in between and hands it on in its own time.
    let is_back = |terminal: &Terminal, when: &str| {
        let start = Instant::now();
        while last(&terminal.raw_output()).1 {
            let raw = terminal.raw_output();
            let end = String::from_utf8_lossy(&raw[raw.len().saturating_sub(600)..]).into_owned();
            assert!(start.elapsed() < Duration::from_secs(10), "{when} brings theirs back: {end:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    assert_eq!(last(&terminal.raw_output()).0, None, "it is the person's own as long as the ground is");
    terminal.type_text("/theme ").unwrap();
    terminal.wait_for_marked("auto").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.wait_for_marked("dark").unwrap();
    let (color, is_ours) = last(&terminal.raw_output());
    let color = u32::from_str_radix(color.unwrap().trim_start_matches('#'), 16).unwrap();
    assert!(is_ours && color.to_be_bytes()[1..].iter().all(|part| *part > 0xa0), "light on dark: {color:x}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the list to close", |screen| !screen.marks("dark")).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    is_back(terminal, "Esc");

    terminal.type_text("/theme dark").unwrap();
    terminal.wait_for_marked("/theme dark").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("dark, from now on").unwrap();
    assert!(last(&terminal.raw_output()).1);
    terminal.type_text("/exit").unwrap();
    terminal.wait_for_marked("/exit").unwrap();
    terminal.press(Key::Enter).unwrap();
    played.terminal.wait_for_exit().unwrap();
    is_back(&played.terminal, "the end");

    // Whose shell has a cursor of its own color keeps that, when nobody touched it.
    let mut played = play("first-start", &[], light());
    played.terminal.wait_until("an empty prompt", is_idle).unwrap();
    played.terminal.type_text("/exit").unwrap();
    played.terminal.wait_for_marked("/exit").unwrap();
    played.terminal.press(Key::Enter).unwrap();
    played.terminal.wait_for_exit().unwrap();
    let raw = String::from_utf8_lossy(&played.terminal.raw_output()).into_owned();
    assert!(!raw.contains("\x1b]112") && !raw.contains("\x1b]12;"), "nothing about the cursor's color");
}

/// The servers stand on a page with their state. One that is chosen shows its tools and what can be
/// done. Esc does nothing to it, and goes back to the page.
#[test]
fn a_server_is_looked_at_and_started_again() {
    let servers = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions/servers.json");
    let played = play("first-start", &["--servers", servers], light());
    let terminal = &played.terminal;
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/mcp").unwrap();
    terminal.wait_for_marked("/mcp").unwrap();
    terminal.press(Key::Enter).unwrap();
    for state in ["sign-in required", "connected, 3 tools", "It ended with code 1 right after its start"] {
        terminal.wait_for(state).unwrap();
    }
    let open = |name: &str| {
        terminal.press(Key::Down).unwrap();
        terminal.wait_for_marked(name).unwrap();
        terminal.wait_for("enter open").unwrap();
        terminal.press(Key::Enter).unwrap();
        // The key stands on the row once it counts.
        let is_ready = |screen: &str| is_chosen(screen, "1 ");
        terminal.wait_until("the view to take keys", is_ready).unwrap();
    };
    open("linear");
    terminal.wait_for("create_issue ").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for_marked("linear").unwrap();
    open("orders-db");
    terminal.wait_for("DATABASE_URL is not set").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("orders-db: Restart").unwrap();
}

/// CC-005: found by its words, opened with Enter; the screen of the old one closes first.
#[test]
fn an_earlier_session_is_found_and_opened() {
    let mut played = play("first-start", &[], light());
    let terminal = &played.terminal;
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/resume").unwrap();
    terminal.wait_for_marked("/resume").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for_marked("Retry payments that time out").unwrap();
    terminal.wait_for("Why is the order list slow?").unwrap();
    terminal.type_text("order list").unwrap();
    terminal.wait_for_marked("Why is the order list slow?").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("switched to 0198e7b1").unwrap();
    assert_eq!(played.commands(1)[0], serde_json::json!({"type": "shutdown"}));
    assert_eq!(played.terminal.wait_for_exit().unwrap(), 0);
}

/// CC-178, CC-179, CC-1406: chosen from a list, filtered by a few letters, or typed whole.
#[test]
fn a_model_and_an_effort_are_chosen_from_lists() {
    let played = play("first-start", &[], light());
    let terminal = &played.terminal;
    // The first frame is there before anything of the session is.
    terminal.wait_for("DeepSeek V4.1 Flash  high").unwrap();
    // The models come from a thread of their own. The list opens with them when it was asked for before.
    terminal.type_text("/model").unwrap();
    terminal.wait_for_marked("/model").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Choose a model").unwrap();
    terminal.wait_for_marked("DeepSeek V4.1 Flash").unwrap();
    terminal.type_text("kimi-k3.2").unwrap();
    terminal.wait_until("Kimi to be marked", |screen| screen.contains("›   Kimi K3.2 Flash")).unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(
        played.commands(1)[0],
        serde_json::json!({"type": "set_model", "model": "moonshotai/kimi-k3.2-flash"})
    );

    terminal.type_text("/effort ").unwrap();
    terminal.wait_for("For hard problems").unwrap();
    terminal.wait_for_marked("high").unwrap();
    terminal.type_text("ma").unwrap();
    terminal.wait_for_marked("max").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(played.commands(2)[1], serde_json::json!({"type": "set_effort", "effort": "max"}));

    terminal.type_text("/model my-own/model").unwrap();
    terminal.wait_for("No model fits").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(played.commands(3)[2]["model"], "my-own/model");
}

#[test]
fn files_are_found_by_a_few_letters() {
    let played = play("first-start", &[], light());
    let folder = played.home.path().join("src/deep");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("retry_policy.rs"), "x").unwrap();
    fs::write(folder.join("My Plan (1).md"), "x").unwrap();
    let terminal = &played.terminal;
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("fix @retpol").unwrap();
    terminal.wait_for_marked("src/deep/retry_policy.rs").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for_marked("fix @src/deep/retry_policy.rs").unwrap();
    terminal.type_text("now").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(played.commands(1)[0]["parts"][0]["text"], "fix @src/deep/retry_policy.rs now");
    // AGENT-398
    terminal.type_text("read @").unwrap();
    terminal.wait_for_marked("read @").unwrap();
    terminal.type_text("myplan").unwrap();
    terminal.wait_for_marked("src/deep/My Plan (1).md").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for_marked("read @\"src/deep/My Plan (1).md\"").unwrap();
}

/// TUI-186, TUI-194, TUI-199, TUI-230
#[test]
fn a_draft_with_an_image_and_a_paste_survives_the_history() {
    let history = tempfile::tempdir().unwrap();
    let file = history.path().join("history.jsonl").display().to_string();
    let first = play("first-start", &["--history", &file], light());
    first.terminal.wait_until("an empty prompt", is_idle).unwrap();
    first.terminal.type_text("an earlier prompt").unwrap();
    first.terminal.press(Key::Enter).unwrap();
    first.commands(1);
    first.terminal.wait_until("the file", |_| fs::metadata(&file).is_ok_and(|data| data.len() > 0)).unwrap();
    drop(first);

    let played = play("first-start", &["--history", &file], light());
    let terminal = &played.terminal;
    let image = played.home.path().join("a picture.png");
    fs::write(&image, b"\x89PNG\r\n\x1a\n....IEND\xaeB`\x82").unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.paste(&format!("'{}'", image.display())).unwrap();
    terminal.wait_for("[image a picture.png]").unwrap();
    let pasted = "def f():\n\treturn 1\n".repeat(20);
    terminal.paste(&pasted).unwrap();
    terminal.wait_for("[pasted 40 lines]").unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.wait_for_marked("an earlier prompt").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.wait_for("[pasted 40 lines]").unwrap();
    terminal.press(Key::Enter).unwrap();
    let parts = played.commands(1)[0]["parts"].clone();
    assert_eq!(parts[0]["media_type"], "image/png");
    assert_eq!(parts[1]["text"], format!("<pasted>\n{pasted}\n</pasted>"));
}

/// TUI-112, TUI-113
#[test]
fn scrolling_up_stays_where_it_is() {
    let played = play("receipt", &[], light());
    let terminal = &played.terminal;
    terminal.wait_for("Unchecked").unwrap();
    terminal.press(Key::PageUp).unwrap();
    terminal.wait_for("The client ignores Retry-After").unwrap();
    terminal.press(Key::PageDown).unwrap();
    terminal.wait_for("Unchecked").unwrap();
}

/// 3W1: Ghostty says its name and sends three events for a notch, others send one. Inside tmux nobody knows.
#[test]
fn a_notch_of_the_wheel_is_as_long_in_every_terminal() {
    const ROW: &str = "header_secs only reads a number";
    for (name, events) in [("kitty(0.46.2)", 1), ("ghostty 1.2.3", 3), ("tmux 3.6", 1)] {
        let answers = light().also("\x1b[>0q", format!("\x1bP>|{name}\x1b\\"));
        let played = play("receipt", &[], answers);
        let terminal = &played.terminal;
        terminal.wait_for("Unchecked").unwrap();
        terminal.press(Key::PageUp).unwrap();
        let place = |screen: &str| screen.lines().position(|row| row.contains(ROW));
        let before = place(&terminal.wait_for("↓ end").unwrap()).unwrap();
        // One after the other, as a terminal sends them.
        (0..events).for_each(|_| terminal.send(b"\x1b[<65;20;10M").unwrap());
        let moved = |screen: &str| place(screen).is_some_and(|now| now + 3 == before);
        terminal.wait_until("three rows", moved).unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}

/// TUI-259, TUI-276, TUI-260
#[test]
fn a_question_is_answered_only_after_a_quiet_moment() {
    let played = play("permission", &[], light());
    let terminal = &played.terminal;
    terminal.wait_for("Run this outside the sandbox?").unwrap();
    terminal.type_text("yes 1").unwrap();
    terminal.wait_for("Draft       yes 1").unwrap();
    // Enter is for the words, however long they have stood there.
    terminal.wait_for("enter send after this").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(played.commands(1)[0]["parts"][0]["text"], "yes 1");
    // The next words may come, so the question has its keys once somebody goes there. This one asks to leave the
    // sandbox, so Enter says no.
    terminal.press(Key::Up).unwrap();
    terminal.wait_for("enter choose").unwrap();
    terminal.press(Key::Enter).unwrap();
    let commands = played.commands(2);
    assert_eq!(commands[1]["request_id"], "p1");
    assert_eq!(commands[1]["decision"]["decision"], "deny");
    terminal.wait_for("npm ci").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("enter choose").unwrap();
    assert_eq!(played.commands(2).len(), 2, "the second question took no early key");
}

/// A terminal that says that the window is in front whenever it is asked for focus reports.
mod told_of_focus {
    use std::{cell::Cell, time::Instant};

    use super::*;

    #[cfg(unix)]
    const COLOR_QUESTION: &str = "\x1b]11;?";
    const FOCUS_REPORTS: &str = "\x1b[?1004h";

    /// What was written until nothing more came for this long. Panics when it never ends.
    fn once_quiet(terminal: &Terminal, for_so_long: Duration) -> String {
        let begun = Instant::now();
        let last = Cell::new((terminal.raw_output().len(), begun));
        let is_quiet = |_: &str| {
            let length = terminal.raw_output().len();
            if length != last.get().0 {
                last.set((length, Instant::now()));
            }
            assert!(begun.elapsed() < blinkcode_testkit::HANGS, "it writes without end");
            last.get().1.elapsed() >= for_so_long
        };
        terminal.wait_until("a terminal in which nothing happens", is_quiet).unwrap();
        raw(terminal)
    }

    /// TUI-351
    #[test]
    fn nothing_is_written_while_nothing_happens() {
        let played = play("first-start", &[], light().telling_focus());
        played.terminal.wait_until("an empty prompt", is_idle).unwrap();
        let written = once_quiet(&played.terminal, Duration::from_secs(2));
        let asked = written.matches(FOCUS_REPORTS).count();
        // The console of Windows stands in between, and asks for them once itself.
        let most = if cfg!(windows) { 2 } else { 1 };
        assert!((1..=most).contains(&asked), "asked for once, at the start, and not {asked} times");
    }

    /// TUI-351, TUI-259
    #[test]
    fn a_question_takes_enter_and_a_number() {
        let played = play("permission", &[], light().telling_focus());
        let terminal = &played.terminal;
        terminal.wait_for("Run this outside the sandbox?").unwrap();
        terminal.wait_for("enter").unwrap();
        terminal.press(Key::Enter).unwrap();
        assert_eq!(played.commands(1)[0]["request_id"], "p1");
        terminal.wait_for("npm ci").unwrap();
        terminal.wait_for("enter").unwrap();
        terminal.type_text("1").unwrap();
        assert_ne!(played.commands(2)[1]["request_id"], "p1");
    }

    /// TUI-351, TUI-207. The console of Windows stands between the program and the terminal of the test, and
    /// doesn't hand on the question for the color.
    #[cfg(unix)]
    #[test]
    fn a_window_that_comes_back_is_asked_once() {
        let played = play("first-start", &[], light().telling_focus());
        played.terminal.wait_until("an empty prompt", is_idle).unwrap();
        let before = once_quiet(&played.terminal, Duration::from_secs(1));
        played.terminal.send(b"\x1b[O\x1b[I").unwrap();
        let asked_again = |_: &str| raw(&played.terminal).len() > before.len();
        played.terminal.wait_until("the modes to be set again", asked_again).unwrap();
        let after = once_quiet(&played.terminal, Duration::from_secs(1));
        let new = &after[before.len()..];
        assert_eq!(new.matches(COLOR_QUESTION).count(), 1, "the theme may have changed: {new:?}");
        assert_eq!(new.matches("\x1b[=7;1u").count(), 1, "the keyboard mode may be gone: {new:?}");
        // It said so itself, so its reports are on.
        assert_eq!(new.matches(FOCUS_REPORTS).count(), 0, "{new:?}");
        // The same report once more is no news.
        played.terminal.send(b"\x1b[I").unwrap();
        played.terminal.type_text("x").unwrap();
        played.terminal.wait_for_marked("x").unwrap();
        let end = once_quiet(&played.terminal, Duration::from_secs(1));
        assert_eq!(end[after.len()..].matches(COLOR_QUESTION).count(), 0);
    }
}

/// TUI-100, TUI-101, TUI-108
#[test]
fn any_size_ends_in_the_same_screen_as_a_fresh_start() {
    let played = play("working-turn", &["--speed", "0"], light());
    played.terminal.wait_for("cargo test retry").unwrap();
    for (rows, cols) in [(1, 1), (5, 20), (100, 300), (1, 200), (200, 1), (24, 80), (60, 130), (30, 100)] {
        played.terminal.resize(rows, cols).unwrap();
    }
    let fresh = |screen: &str| screen.contains("esc stop") && screen.contains("4% context");
    let rows = played.terminal.wait_until("the last size", fresh).unwrap().lines().count();
    assert!(rows <= 30, "{rows}");
}

/// TUI-092
#[test]
#[cfg(unix)]
fn a_terminal_that_stops_reading_stops_nothing() {
    let played = play("first-start", &[], light());
    played.terminal.wait_until("an empty prompt", is_idle).unwrap();
    {
        let _stalled = played.terminal.stop_reading();
        for _ in 0..200 {
            played.terminal.type_text("word ").unwrap();
        }
        played.terminal.press(Key::Enter).unwrap();
        let sent = played.commands(1);
        assert_eq!(sent[0]["parts"][0]["text"].as_str().unwrap().len(), 1_000);
    }
    played.terminal.wait_until("an empty prompt", is_idle).unwrap();
}

/// TUI-245, TUI-246, TUI-247, TUI-248, TUI-249, TUI-252
#[test]
#[cfg(unix)]
fn the_prompt_can_be_written_in_an_editor() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let editor = home.path().join("my editor");
    let start = |script: &str| {
        fs::write(&editor, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
        let options = TerminalOptions {
            program: program(),
            args: vec![format!("{SESSIONS}/first-start.jsonl")],
            cwd: home.path().into(),
            env: [environment(), vec![("EDITOR".into(), format!("'{}' --wait", editor.display()))]].concat(),
            rows: 30,
            cols: 100,
        };
        let terminal = Terminal::start_with(options, light()).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        terminal.type_text("my draft").unwrap();
        terminal.paste(&"line\n".repeat(30)).unwrap();
        terminal.wait_for("[pasted 30 lines]").unwrap();
        terminal.press(Key::Ctrl('g')).unwrap();
        terminal
    };
    // It has the keyboard to itself, and sees the paste by its name.
    let good = start(
        "[ \"$1\" = --wait ] || exit 9; cp \"$2\" seen; echo editing; read word; printf '%s and\\nmore\\n' \"$word\" >> \"$2\"",
    );
    good.wait_for("editing").unwrap();
    good.type_text("typed\r").unwrap();
    good.wait_for("typed and").unwrap();
    good.wait_for("[pasted 30 lines]").unwrap();
    good.type_text("!").unwrap();
    good.wait_for("more!").unwrap();
    assert_eq!(fs::read_to_string(home.path().join("seen")).unwrap(), "my draft[pasted 30 lines]");

    let gives_up = start("echo ruined > \"$2\"; exit 1");
    gives_up.wait_for("The editor gave up").unwrap();
    gives_up.wait_for("my draft[pasted 30 lines]").unwrap();

    let window = start("exit 0");
    // Behind the path of the editor, which breaks the line anywhere.
    let says = |screen: &str| {
        let words: String = screen.split_whitespace().collect();
        words.contains("closedatonce") && words.contains("--wait")
    };
    window.wait_until("what to do about it", says).unwrap();
}

/// TUI-171, TUI-172, TUI-286: nothing but lines, also in a terminal that can do nothing.
#[test]
#[cfg(unix)]
fn plain_mode_only_adds_lines() {
    let played = play("receipt", &["--plain"], Answers::none());
    played.terminal.wait_for("Your turn.").unwrap();
    played.terminal.type_text("thank you\r").unwrap();
    assert_eq!(played.commands(1)[0]["parts"][0]["text"], "thank you");
    assert!(!raw(&played.terminal).contains('\x1b'), "no code at all: {:?}", raw(&played.terminal));
    played.terminal.type_text("/exit\r").unwrap();
    assert_eq!(played.commands(2)[1]["type"], "shutdown");
}

/// TUI-337, TUI-336
#[test]
#[cfg(unix)]
fn a_notice_comes_only_when_nobody_looks() {
    let away = play("permission", &["--speed", "20"], light());
    away.terminal.send(b"\x1b[O").unwrap();
    away.terminal.wait_for("Run this outside the sandbox?").unwrap();
    away.terminal.wait_until("a bell", |_| raw(&away.terminal).contains('\x07')).unwrap();
    assert!(raw(&away.terminal).contains("\x1b]2;needs you: orders\x1b\\"));

    let here = play("permission", &["--speed", "20"], light());
    here.terminal.wait_for("Run this outside the sandbox?").unwrap();
    here.terminal.wait_for("enter").unwrap();
    assert!(!raw(&here.terminal).contains('\x07'));
}

#[cfg(unix)]
mod leaving {
    use super::*;

    /// Runs the program from a shell that compares the terminal's settings before and after.
    /// `pendin` is no setting: the kernel of macOS turns it on when keys are waiting.
    fn from_shell(arguments: &str) -> Played {
        let home = tempfile::tempdir().unwrap();
        let script = format!(
            "settings() {{ stty -a | sed 's/-*pendin//'; }}; settings > before; echo shell-line; \
             /bin/sh -c 'echo $$ > pid; exec \"$0\" \"$@\"' {} {SESSIONS}/{arguments}; \
             echo \"code=$?\"; settings > after; diff before after && echo same settings; read line; echo \"line=[$line]\"",
            program().display()
        );
        let options = TerminalOptions {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script],
            cwd: home.path().into(),
            env: environment(),
            rows: 30,
            cols: 100,
        };
        Played { terminal: Terminal::start_with(options, light()).unwrap(), home }
    }

    fn assert_restored(played: &Played, code: &str) {
        let terminal = &played.terminal;
        terminal.wait_for(code).unwrap();
        terminal.wait_for("same settings").unwrap();
        assert!(
            terminal.screen().contains("shell-line"),
            "the shell's screen is back\n{}",
            terminal.screen()
        );
        let raw = raw(terminal);
        let end =
            &raw[raw.rfind("\x1b[?2026l\x1b]8;;").expect("the way back begins with a finished frame")..];
        for code in [
            "?1049l", "?25h", "?2004l", "?1000l", "?1002l", "?1003l", "?1006l", "?1004l", "?2026l", "<u",
            ">4;0m", "?7h", "0 q", "0m",
        ] {
            assert!(end.contains(&format!("\x1b[{code}")), "{code} is missing in {end:?}");
        }
        terminal.type_text("ls\r").unwrap();
        terminal.wait_for("line=[ls]").unwrap();
    }

    fn signal(played: &Played, signal: &str) {
        let pid = fs::read_to_string(played.home.path().join("pid")).unwrap();
        assert!(std::process::Command::new("kill").args([signal, pid.trim()]).status().unwrap().success());
    }

    /// TUI-124, TUI-272
    #[test]
    fn by_the_person() {
        let played = from_shell("first-start.jsonl");
        played.terminal.wait_until("an empty prompt", is_idle).unwrap();
        played.terminal.type_text("a draft").unwrap();
        played.terminal.wait_for("a draft").unwrap();
        played.terminal.press(Key::Ctrl('c')).unwrap();
        played.terminal.wait_for("Cleared").unwrap();
        played.terminal.press(Key::Ctrl('c')).unwrap();
        played.terminal.wait_for("ctrl+c again leaves").unwrap();
        played.terminal.press(Key::Ctrl('c')).unwrap();
        assert_restored(&played, "code=0");
    }

    /// TUI-306
    #[test]
    fn by_a_signal() {
        for (name, code) in
            [("-TERM", "code=143"), ("-HUP", "code=129"), ("-INT", "code=130"), ("-QUIT", "code=131")]
        {
            let played = from_shell("working-turn.jsonl --speed 0");
            played.terminal.wait_for("cargo test retry").unwrap();
            signal(&played, name);
            assert_restored(&played, code);
        }
    }

    /// TUI-305, TUI-088: also in the release build, where a panic runs no destructor.
    #[test]
    fn by_a_panic_on_any_thread() {
        for thread in ["drawing", "other-thread"] {
            let played = from_shell(&format!("first-start.jsonl --panic {thread}"));
            played.terminal.wait_until("an empty prompt", is_idle).unwrap();
            played.terminal.type_text("go").unwrap();
            played.terminal.press(Key::Enter).unwrap();
            assert_restored(&played, "code=101");
            assert!(played.terminal.screen().contains("broken on purpose"), "{thread}");
        }
    }

    /// S25: when the start fails after the terminal was taken, the shell gets it back all the same. Without another
    /// open file there is no log, and without a thread nobody reads the keys. macOS counts no threads there.
    #[test]
    fn by_a_start_that_fails_halfway() {
        let limits: &[&str] =
            if cfg!(target_os = "linux") { &["ulimit -n 5", "ulimit -u 0"] } else { &["ulimit -n 5"] };
        for limit in limits {
            let home = tempfile::tempdir().unwrap();
            // In a shell of its own, because a limit can't be raised again. The two files that the start needs
            // before that get the numbers 3 and 4, and there is no 5.
            let script = format!(
                "settings() {{ stty -a | sed 's/-*pendin//'; }}; settings > before; \
                 /bin/bash -c 'exec 3<&- 4<&-; {limit}; exec \"$0\" \"$@\"' {} {SESSIONS}/first-start.jsonl; \
                 echo \"code=$?\"; settings > after; diff before after && echo same settings; read line; \
                 echo \"line=[$line]\"",
                program().display()
            );
            let options = TerminalOptions {
                program: "/bin/sh".into(),
                args: vec!["-c".into(), script],
                cwd: home.path().into(),
                env: environment(),
                rows: 30,
                cols: 100,
            };
            let played = Played { terminal: Terminal::start_with(options, light()).unwrap(), home };
            let terminal = &played.terminal;
            terminal.wait_for("code=").unwrap();
            let screen = terminal.screen();
            assert!(screen.contains("code=2"), "{limit}: it is an error, and no panic\n{screen}");
            terminal.wait_for("same settings").unwrap();
            terminal.type_text("ls\r").unwrap();
            terminal.wait_for("line=[ls]").unwrap();
            let raw = raw(terminal);
            let (taken, given) = (raw.rfind("?1049h"), raw.rfind("?1049l"));
            assert!(taken.is_some() && given > taken, "{limit}: it was taken, and given back: {raw:?}");
        }
    }

    /// TUI-307: after SIGKILL nothing can clean up, so the next start does.
    #[test]
    fn a_start_after_a_kill_ends_clean() {
        let played = from_shell(&format!(
            "first-start.jsonl & while ! [ -s pid ]; do sleep 0.05; done; sleep 0.3; kill -9 $(cat pid); wait; {} {SESSIONS}/first-start.jsonl",
            program().display()
        ));
        played
            .terminal
            .wait_until("the second start", |_| raw(&played.terminal).matches("?1049h").count() >= 2)
            .ok();
        played.terminal.wait_until("an empty prompt", is_idle).unwrap();
        played.terminal.press(Key::Ctrl('d')).unwrap();
        played.terminal.wait_for("ctrl+d again leaves").unwrap();
        played.terminal.press(Key::Ctrl('d')).unwrap();
        played.terminal.wait_for("code=0").unwrap();
        assert!(raw(&played.terminal).contains("\x1b[<99u\x1b[>7u"));
    }

    /// TUI-082, TUI-116, TUI-124: what the shell printed before is still there, and nobody
    /// ever asks for the scrollback to be wiped.
    #[test]
    fn the_shells_own_text_survives() {
        let played = from_shell("receipt.jsonl --speed 0");
        let terminal = &played.terminal;
        terminal.wait_for("Unchecked").unwrap();
        terminal.resize(20, 60).unwrap();
        terminal.press(Key::Ctrl('l')).unwrap();
        terminal.resize(30, 100).unwrap();
        terminal.type_text("/exit").unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.press(Key::Enter).ok();
        terminal.wait_for("same settings").unwrap();
        terminal.wait_for("shell-line").unwrap();
        let raw = raw(terminal);
        assert!(!raw.contains("\x1b[3J"));
        assert!(raw.contains("\x1b[?1007l"), "the wheel isn't turned into arrow keys");
    }

    /// TUI-284
    #[test]
    fn the_keyboard_works_when_the_input_is_a_pipe() {
        let home = tempfile::tempdir().unwrap();
        let script =
            format!("echo piped | {} {SESSIONS}/first-start.jsonl; echo \"code=$?\"", program().display());
        let options = TerminalOptions {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script],
            cwd: home.path().into(),
            env: environment(),
            rows: 30,
            cols: 100,
        };
        let terminal = Terminal::start_with(options, light()).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        terminal.type_text("still typing").unwrap();
        terminal.wait_for_marked("still typing").unwrap();
        for _ in 0..3 {
            terminal.press(Key::Ctrl('c')).unwrap();
        }
        terminal.wait_for("code=0").unwrap();
    }

    /// TUI-283
    #[test]
    fn without_a_terminal_it_says_so() {
        let played = from_shell("first-start.jsonl | cat");
        played.terminal.wait_for("the output is not a terminal").unwrap();
    }

    /// TUI-310, TUI-103
    #[test]
    fn and_coming_back_after_ctrl_z() {
        let home = tempfile::tempdir().unwrap();
        let options = TerminalOptions {
            program: "/bin/bash".into(),
            args: vec!["--norc".into(), "--noprofile".into(), "-i".into()],
            cwd: home.path().into(),
            env: [environment(), vec![("PS1".into(), "shell> ".into())]].concat(),
            rows: 24,
            cols: 80,
        };
        let terminal = Terminal::start_with(options, light()).unwrap();
        terminal.wait_for("shell>").unwrap();
        let command = format!("{} {SESSIONS}/working-turn.jsonl --speed 0\r", program().display());
        terminal.type_text(&command).unwrap();
        terminal.wait_for("esc stop").unwrap();
        terminal.press(Key::Ctrl('z')).unwrap();
        terminal.wait_for("Stopped").unwrap();
        terminal.type_text("echo $((6*7))\r").unwrap();
        terminal.wait_for("42").unwrap();
        terminal.resize(40, 120).unwrap();
        terminal.type_text("fg\r").unwrap();
        terminal.wait_for("esc stop").unwrap();
        terminal.wait_until("the new size", |screen| screen.lines().any(|line| line.len() > 100)).unwrap();
        terminal.type_text("still here").unwrap();
        terminal.wait_for_marked("still here").unwrap();
    }
}
