//! The command line of the person's own, as somebody at the screen meets it.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::Command;
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect, Input, Key};
use serde_json::json;
use support::Person;

fn ctrl(letter: char) -> Key {
    Key { ctrl: true, ..Key::new(Code::Char(letter)) }
}

fn typed(person: &mut Person, text: &str) -> String {
    text.chars().for_each(|letter| drop(person.press(Code::Char(letter))));
    person.screen()
}

/// The commands of the person's own that were started, as id and line.
fn started(person: &mut Person) -> Vec<(String, String)> {
    let commands = person.app.take_commands().into_iter();
    commands
        .filter_map(|command| match command {
            Command::RunOwn(own) => Some((own.id().to_owned(), own.line().to_owned())),
            _ => None,
        })
        .collect()
}

fn runs(person: &mut Person, id: &str, command: &str) {
    person.sees(None, json!({"type": "own_started", "id": id, "command": command}));
}

fn ends(person: &mut Person, id: &str, how: &str, code: Option<i32>, output: &str) {
    person.sees(
        None,
        json!({"type": "own_finished", "id": id, "how": how, "exit_code": code, "output": output,
            "duration_ms": 1_200}),
    );
}

#[test]
fn only_a_sign_in_an_empty_prompt_makes_it_one() {
    let mut person = Person::new();
    assert!(typed(&mut person, "wow!").marks("wow!"));
    person.press(ctrl('u'));
    assert!(typed(&mut person, "!ls").contains("!   ls"));
    person.press(Code::Enter);
    assert_eq!(started(&mut person), [("own1".into(), "ls".into())]);
    // The next one is a prompt again.
    typed(&mut person, "ls");
    person.press(Code::Enter);
    assert!(matches!(&person.app.take_commands()[..], [Command::Prompt { .. }]));
}

/// Nothing that is put aside, brought back or undone turns from a prompt into a command.
#[test]
fn a_command_stays_one_wherever_the_draft_goes() {
    let mut person = Person::new();
    typed(&mut person, "!make");
    person.press(ctrl('s'));
    assert!(typed(&mut person, "a prompt").marks("a prompt"));
    person.press(ctrl('s'));
    person.press(ctrl('s'));
    assert!(person.screen().marks("a prompt"));
    person.press(ctrl('u'));
    person.press(Code::Backspace);
    person.press(ctrl('s'));
    let screen = person.screen();
    assert!(screen.contains("!   make"), "{screen}");
    person.press(ctrl('c'));
    person.press(ctrl('y'));
    assert!(person.screen().contains("!   make"), "cleared and brought back");
    // A command of the program in between.
    person.press(ctrl('p'));
    person.press(Code::Escape);
    assert!(person.screen().contains("!   make"));
    person.press(Code::Enter);
    assert_eq!(started(&mut person).len(), 1);
}

#[test]
fn a_paste_is_text_and_never_hides_what_will_run() {
    let mut person = Person::new();
    // Into the command line, visibly, and nothing more: only Enter runs it.
    person.app.input(Input::Paste("!rm -rf x\nrm -rf y\n".into()));
    let screen = person.screen();
    assert!(screen.contains("!   rm -rf x") && screen.contains("rm -rf y"), "{screen}");
    assert!(started(&mut person).is_empty());
    person.press(Code::Enter);
    assert_eq!(started(&mut person)[0].1, "rm -rf x\nrm -rf y");
    // In the middle of a prompt it is a letter like any other.
    typed(&mut person, "look at ");
    person.app.input(Input::Paste("!important".into()));
    assert!(person.screen().marks("look at !important"));
    person.press(ctrl('u'));
    typed(&mut person, "!");
    let long: Vec<String> = (0..12).map(|n| format!("echo {n}")).collect();
    person.size = (90, 60);
    person.app.input(Input::Paste(long.join("\n")));
    let screen = person.screen();
    assert!(screen.contains("echo 0") && screen.contains("echo 11"), "{screen}");
    person.app.input(Input::Paste("x".repeat(20_000)));
    assert!(person.screen().contains("too long for a command"));
}

/// What runs is what was on the screen: nothing invisible, and nothing beyond its edge unsaid.
#[test]
fn nothing_in_a_command_is_hidden() {
    let mut person = Person::new();
    person.app.input(Input::Paste("!echo safe\u{200b}\u{202e}; rm x".into()));
    person.press(Code::Enter);
    assert!(person.screen().contains("Removed hidden characters"), "{}", person.screen());
    assert!(started(&mut person).is_empty());
    person.press(Code::Enter);
    assert_eq!(started(&mut person)[0].1, "echo safe; rm x");
    let long: Vec<String> = (0..40).map(|n| format!("echo {n}")).collect();
    person.app.input(Input::Paste(format!("!{}", long.join("\n"))));
    let screen = person.screen();
    assert!(screen.contains("32 more rows of it are above or below"), "{screen}");
}

/// Somebody writes a command while a prompt waits, and the turn fails. The prompt comes back, and not into
/// the command.
#[test]
fn a_prompt_that_comes_back_is_no_part_of_a_command() {
    let mut person = Person::new();
    typed(&mut person, "!git status");
    let part = json!({"type": "text", "text": "delete the old tests"});
    person.sees(None, json!({"type": "prompts_returned", "prompts": [[part]]}));
    let screen = person.screen();
    assert!(screen.contains("!   git status") && screen.contains("Saved the unsent message"), "{screen}");
    person.press(Code::Enter);
    assert_eq!(started(&mut person)[0].1, "git status");
    person.press(ctrl('s'));
    assert!(person.screen().marks("delete the old tests"), "{}", person.screen());
}

/// A command runs where the last one of the agent went, so that is said before Enter.
#[test]
fn the_folder_it_runs_in_is_shown_when_it_is_another_one() {
    let mut person = Person::new();
    let start = json!({"type": "session_started", "session_id": "s", "cwd": "/work/shop", "model": "a/big",
        "permission_mode": "default", "version": "0.1.0"});
    person.sees(None, start);
    assert!(!typed(&mut person, "!rm -rf build").contains("Runs in"));
    person.sees(None, json!({"type": "folder_changed", "folder": "/work/other"}));
    assert!(person.screen().contains("Runs in /work/other"), "{}", person.screen());
    person.sees(None, json!({"type": "folder_changed", "folder": "/work/shop"}));
    assert!(!person.screen().contains("Runs in"));
}

/// Keys the terminal sends at once are how some terminals paste. Enter among them runs nothing.
#[test]
fn enter_inside_a_burst_runs_nothing() {
    let mut person = Person::new();
    for code in [Code::Char('!'), Code::Char('l'), Code::Char('s'), Code::Enter] {
        person.app.input(Input::Key(Key { burst: true, ..Key::new(code) }));
    }
    assert!(started(&mut person).is_empty() && person.screen().contains("!   ls"), "{}", person.screen());
    person.press(Code::Enter);
    assert_eq!(started(&mut person).len(), 1);
}

#[test]
fn its_output_stands_open_and_says_how_it_ended() {
    let mut person = Person::new();
    runs(&mut person, "own1", "make test");
    person.sees(None, json!({"type": "tool_output_delta", "call_id": "own1", "text": "one\ntwo\n"}));
    let screen = person.screen();
    assert!(screen.contains("Running     make test") && screen.contains("two"), "{screen}");
    assert!(screen.contains("ctrl+b background") && screen.contains("esc stop"), "{screen}");
    ends(&mut person, "own1", "ended", Some(2), "one\ntwo\n[exit code 2]");
    let screen = person.screen();
    assert!(screen.contains("exit 2  1.2s") && screen.contains("two"), "{screen}");
    assert!(!screen.contains("[exit code") && !screen.contains("Running"), "{screen}");
    runs(&mut person, "own2", "true");
    ends(&mut person, "own2", "ended", Some(0), "(no output)");
    assert!(!person.screen().contains("(no output)"));
    runs(&mut person, "own3", "nothing");
    ends(&mut person, "own3", "ended", None, "the folder is gone");
    let screen = person.screen();
    assert!(screen.contains("could not start") && screen.contains("the folder is gone"), "{screen}");
}

/// What the line above the prompt shows is what Esc stops: the command first, then the turn.
#[test]
fn esc_stops_what_the_screen_says() {
    let mut person = Person::with_agents(0);
    runs(&mut person, "own1", "sleep 9");
    runs(&mut person, "own2", "sleep 10");
    assert!(person.screen().contains("Running     sleep 10"));
    person.app.take_commands();
    person.press(Code::Escape);
    assert!(matches!(&person.app.take_commands()[..], [Command::Stop { id }] if id == "own2"));
    assert!(person.screen().contains("Stopping    sleep 10"));
    ends(&mut person, "own2", "stopped", None, "");
    assert!(person.screen().contains("Running     sleep 9"));
    person.press(ctrl('c'));
    assert!(matches!(&person.app.take_commands()[..], [Command::Stop { id }] if id == "own1"));
    ends(&mut person, "own1", "stopped", None, "");
    person.press(Code::Escape);
    assert!(matches!(&person.app.take_commands()[..], [Command::Interrupt]));
}

/// An answer that is being written stays one answer, whatever is run meanwhile.
#[test]
fn a_command_does_not_cut_an_answer_in_two() {
    let mut person = Person::with_agents(0);
    person.sees(None, json!({"type": "text_delta", "text": "The first half "}));
    runs(&mut person, "own1", "ls");
    person.sees(None, json!({"type": "tool_output_delta", "call_id": "own1", "text": "a.txt\n"}));
    person.sees(None, json!({"type": "text_delta", "text": "and the second."}));
    let screen = person.screen();
    assert!(screen.contains("The first half and the second."), "{screen}");
    assert!(screen.contains("a.txt"), "{screen}");
}

#[test]
fn ctrl_b_leaves_the_newest_thing_to_itself_and_is_a_cursor_key_otherwise() {
    let mut person = Person::with_agents(0);
    typed(&mut person, "ab");
    person.press(ctrl('b'));
    typed(&mut person, "X");
    assert!(person.screen().marks("aXb"));
    person.sees(
        None,
        json!({"type": "tool_started", "title": "sleep 5", "access": {"kind": "execute", "command": "sleep 5", "cwd": "/"},
            "call": {"id": "c1", "name": "Bash", "arguments": "{\"command\":\"sleep 5\"}"}}),
    );
    person.app.take_commands();
    person.press(ctrl('b'));
    assert!(matches!(&person.app.take_commands()[..], [Command::ToBackground { id }] if id == "c1"));
    runs(&mut person, "own1", "sleep 9");
    person.press(ctrl('b'));
    assert!(matches!(&person.app.take_commands()[..], [Command::ToBackground { id }] if id == "own1"));
    ends(&mut person, "own1", "in_background", None, "It goes on.");
    assert!(person.screen().contains("in the background"));
}

/// The row of a command is there as soon as the model has written it, and it may start a while later.
#[test]
fn ctrl_b_before_a_command_has_started_is_not_lost() {
    let mut person = Person::with_agents(0);
    let call = json!({"id": "c1", "name": "Bash", "arguments": "{\"command\":\"sleep 5\"}"});
    let part = json!({"type": "tool_call", "id": "c1", "name": "Bash", "arguments": call["arguments"]});
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": [part]}}));
    assert!(person.screen().contains("sleep 5"));
    person.press(ctrl('b'));
    assert!(person.app.take_commands().is_empty());
    assert!(person.screen().contains("as soon as it has started"), "{}", person.screen());
    let access = json!({"kind": "execute", "command": "sleep 5", "cwd": "/"});
    person.sees(None, json!({"type": "tool_started", "title": "sleep 5", "access": access, "call": call}));
    assert!(matches!(&person.app.take_commands()[..], [Command::ToBackground { id }] if id == "c1"));
}

/// Tab asks for files, shows what was run before first, and never runs anything.
#[test]
fn tab_shows_what_fits_and_enter_only_takes_it() {
    let mut person = Person::new();
    for command in ["git status", "git stash list", "ls"] {
        typed(&mut person, &format!("!{command}"));
        person.press(Code::Enter);
    }
    started(&mut person);
    person.app.take_effects();
    typed(&mut person, "!git st");
    person.press(Code::Tab);
    let asked = |person: &mut Person| {
        let effects = person.app.take_effects().into_iter();
        effects
            .filter_map(|effect| match effect {
                Effect::FindPaths { asked, word, .. } => Some((asked, word)),
                _ => None,
            })
            .next_back()
            .unwrap()
    };
    let (at, word) = asked(&mut person);
    assert_eq!(word, "st");
    person.app.found_paths(at, vec!["store/".into()]);
    let screen = person.screen();
    let place = |text: &str| screen.find(text).unwrap_or_else(|| panic!("{text}\n{screen}"));
    assert!(place("git stash list") < place("git status") && place("git status") < place("store/"));
    typed(&mut person, "o");
    let screen = person.screen();
    assert!(screen.contains("store/") && !screen.contains("git stash list"), "{screen}");
    person.press(Code::Enter);
    assert!(person.screen().contains("!   git store/"), "{}", person.screen());
    assert!(started(&mut person).is_empty(), "taken, and not run");

    // An answer that comes after more was typed is about something else.
    person.press(Code::Tab);
    let (at, _) = asked(&mut person);
    typed(&mut person, "x");
    person.app.found_paths(at, vec!["store/a".into()]);
    assert!(person.screen().contains("!   git store/x"));
}

/// It is the main conversation that runs them, and an agent doesn't get one as a message.
#[test]
fn in_the_view_of_an_agent_it_says_where_to_go() {
    let mut person = Person::with_agents(1);
    person.press(ctrl('t'));
    person.press(Code::Enter);
    let screen = typed(&mut person, "!");
    assert!(screen.contains("Run commands in the main conversation"), "{screen}");
}

#[test]
fn a_program_for_a_whole_terminal_needs_a_second_enter() {
    let mut person = Person::new();
    typed(&mut person, "!less log");
    person.press(Code::Enter);
    assert!(person.screen().contains("less needs an interactive terminal"));
    assert!(started(&mut person).is_empty());
    person.press(Code::Enter);
    assert_eq!(started(&mut person).len(), 1);
}

/// What a command printed is there to be read: under the command of the person at every width, and under that of
/// the agent where the window is narrow. In a wide one the agent's column stays free.
#[test]
fn what_was_printed_begins_where_the_command_does() {
    for (cols, agents_too) in [(80, true), (99, true), (100, false), (130, false)] {
        let mut person = Person::with_agents(0);
        person.size = (cols, 30);
        let call = json!({"id": "c1", "name": "Bash", "arguments": "{\"command\":\"make\"}"});
        let access = json!({"kind": "execute", "command": "make", "cwd": "/"});
        person.sees(None, json!({"type": "tool_started", "title": "make", "access": access, "call": call}));
        let printed = json!([{"type": "text", "text": "no such target"}]);
        let result = json!({"call_id": "c1", "content": printed, "is_error": true});
        person.sees(
            None,
            json!({"type": "tool_finished", "call_id": "c1", "result": result, "duration_ms": 5}),
        );
        runs(&mut person, "own1", "git log");
        person.sees(
            None,
            json!({"type": "tool_output_delta", "call_id": "own1", "text": "fcf95e5 Fixed it\n"}),
        );
        let live = person.screen();
        ends(&mut person, "own1", "ended", Some(0), "fcf95e5 Fixed it\n");
        let done = person.screen();
        let at = |screen: &str, words: &str| {
            screen.lines().find_map(|row| Some(row[..row.find(words)?].chars().count())).unwrap_or(usize::MAX)
        };
        for screen in [&live, &done] {
            assert_eq!(at(screen, "fcf95e5"), at(screen, "git log"), "{cols}: {screen}");
        }
        let begins = at(&done, "no such target");
        assert_eq!(begins == at(&done, "Run "), agents_too, "{cols}: {done}");
        assert_eq!(begins == at(&done, "make"), !agents_too, "{cols}: {done}");
    }
}
