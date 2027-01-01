//! What a person can answer to a question of permission, and what the screen says after it.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Decision};
use blinkcode_tui::{Code, Input, Key};
use serde_json::{Value, json};
use support::*;

fn wants(person: &mut Person, rule: Option<&str>) {
    wants_to_run(person, rule, "make test");
}

fn wants_to_run(person: &mut Person, rule: Option<&str>, command: &str) {
    let call = json!({"id": "c1", "name": "Bash", "arguments": json!({"command": command}).to_string()});
    let part = json!({"type": "tool_call", "id": "c1", "name": "Bash", "arguments": call["arguments"]});
    person.sees(None, json!({"type": "turn_started", "turn": 1}));
    person.sees(None, json!({"type": "message_added", "message": {"role": "assistant", "parts": [part]}}));
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r1", "reason": "no rule", "call": call,
            "access": {"kind": "execute", "command": command, "cwd": "/work/shop"}, "suggested_rule": rule}),
    );
}

fn ends(person: &mut Person, by: &str, told: &str) -> String {
    person.sees(None, json!({"type": "permission_resolved", "request_id": "r1", "allowed": false, "by": by}));
    let result: Value =
        json!({"call_id": "c1", "is_error": true, "content": [{"type": "text", "text": told}]});
    person.sees(None, json!({"type": "tool_finished", "call_id": "c1", "result": result, "duration_ms": 0}));
    person.screen()
}

const TOLD: &str = "The person said no to this call, so it was not run.";

/// A no is an answer and no failure. What the model hears about it isn't for the person, what they wrote is.
#[test]
fn a_no_is_quiet() {
    let mut person = Person::new();
    wants(&mut person, None);
    let screen = ends(&mut person, "person", &format!("{TOLD} Don't try the same thing in another way."));
    assert!(screen.contains("declined") && !screen.contains("failed"), "{screen}");
    assert!(!screen.contains("said no") && !screen.contains("another way"), "{screen}");

    let mut person = Person::new();
    wants(&mut person, None);
    let screen = ends(&mut person, "person", &format!("{TOLD} They said: use pnpm for that"));
    assert!(screen.contains("declined") && screen.contains("use pnpm for that"), "{screen}");
    assert!(!screen.contains("said"), "{screen}");

    // A long command stands there once, also with words under it.
    let mut person = Person::new();
    let command = format!("npm install {}", "a-package-with-a-name ".repeat(9));
    wants_to_run(&mut person, None, &command);
    let screen = ends(&mut person, "person", &format!("{TOLD} They said: use pnpm for that"));
    assert!(screen.contains("use pnpm for that"), "{screen}");
    assert_eq!(screen.matches("npm install").count(), 1, "{screen}");

    // Whatever else ends it stays as it was.
    let mut person = Person::new();
    wants(&mut person, None);
    let screen = ends(&mut person, "interrupt", "Interrupted by the user before it ran.");
    assert!(!screen.contains("declined"), "{screen}");
}

/// The answers stand together, and one that lasts says for how long.
#[test]
fn the_answers_stand_together_and_say_how_long_they_last() {
    let mut person = Person::new();
    person.size = (110, 40);
    wants(&mut person, Some("Bash(make test:*)"));
    person.screen();
    person.waits(2_000);
    let screen = person.screen();
    let rows: Vec<&str> = screen.lines().collect();
    let first = rows.iter().position(|row| row.contains("Yes, run it once")).unwrap();
    let lasting = "Yes, and don't ask again for commands that start with make test in this project";
    assert!(rows[first + 1].contains(lasting), "{screen}");
    assert!(rows[first + 2].contains("No") && rows[first + 3].contains("No, and say what"), "{screen}");
    person.press(Code::Escape);
}

/// Somebody who has read the question that is on the screen.
fn has_read(person: &mut Person) -> String {
    person.screen();
    person.waits(2_000);
    person.screen()
}

fn plan(person: &mut Person) {
    person.sees(None, json!({"type": "plan_proposed", "request_id": "r1", "plan": "1. Rename it."}));
    has_read(person);
}

fn question(person: &mut Person) {
    let option = |label: &str| json!({"label": label, "description": ""});
    person.sees(
        None,
        json!({"type": "question_asked", "request_id": "r1", "questions": [
            {"question": "Which one?", "header": "One", "options": [option("Red"), option("Blue")]}]}),
    );
    has_read(person);
}

/// What the person said to the question, whatever kind of question it is.
fn answers(person: &mut Person) -> Vec<Command> {
    let sent = person.sent().into_iter();
    sent.filter(|command| !matches!(command, Command::Prompt { .. } | Command::Interrupt)).collect()
}

/// S3: a yes is a key by itself. With Ctrl it means something else, and Esc with a quick letter behind it is Alt on
/// an old terminal.
#[test]
fn a_key_with_a_modifier_answers_nothing() {
    let with = |code, ctrl, alt| Key { ctrl, alt, ..Key::new(code) };
    for (ctrl, alt) in [(true, false), (false, true), (true, true)] {
        for code in [Code::Char('y'), Code::Char('1'), Code::Char('2'), Code::Enter] {
            for destructive in [true, false] {
                let mut person = Person::new();
                person.types("typed before");
                person.ctrl('u');
                person.sees(
                    None,
                    json!({"type": "permission_requested", "request_id": "r1", "reason": "", "destructive": destructive,
                        "call": {"id": "c1", "name": "Bash", "arguments": "{}"},
                        "access": {"kind": "execute", "command": "rm -r build", "cwd": "/work/shop"}}),
                );
                has_read(&mut person);
                person.press(with(code, ctrl, alt));
                assert_eq!(answers(&mut person), [], "ctrl {ctrl} alt {alt} {code:?} {destructive}");
            }
            for ask in [plan, question] {
                let mut person = Person::new();
                ask(&mut person);
                person.press(with(code, ctrl, alt));
                assert_eq!(answers(&mut person), [], "ctrl {ctrl} alt {alt} {code:?}");
            }
        }
    }
    let mut person = Person::new();
    wants(&mut person, None);
    has_read(&mut person);
    person.press(Key { shift: true, ..Key::new(Code::Enter) });
    assert_eq!(answers(&mut person), [], "shift and enter is a new line everywhere else");
    // On a French keyboard the numbers stand above Shift.
    person.waits(2_000);
    person.screen();
    person.press(Key { shift: true, ..Key::new(Code::Char('1')) });
    assert_eq!(answers(&mut person), allowed("r1"));
}

/// S4: what is allowed for ever is read before it is allowed. A key from before that says nothing about it.
#[test]
fn a_lasting_yes_is_read_first() {
    let mut person = Person::new();
    wants(&mut person, Some("Bash(make test:*)"));
    has_read(&mut person);
    let press = |person: &mut Person, code: Code| person.app.input(Input::Key(Key::new(code)));
    press(&mut person, Code::Down);
    press(&mut person, Code::Enter);
    press(&mut person, Code::Char('1'));
    assert_eq!(answers(&mut person), [], "nobody has seen what it allows");
    let screen = person.screen();
    assert!(screen.contains("Yes, always allow Bash(make test:*)"), "{screen}");
    press(&mut person, Code::Char('1'));
    assert_eq!(answers(&mut person), [], "nor read it");
    has_read(&mut person);
    // Back at the first question, that one is new again.
    press(&mut person, Code::Escape);
    press(&mut person, Code::Char('1'));
    assert_eq!(answers(&mut person), [], "{}", person.screen());
    has_read(&mut person);
    press(&mut person, Code::Char('2'));
    has_read(&mut person);
    press(&mut person, Code::Char('1'));
    let sent = answers(&mut person);
    assert!(
        matches!(sent.as_slice(), [Command::Permission { decision: Decision::AllowAlways { .. }, .. }]),
        "{sent:?}"
    );
}

/// Letters that come in one piece, as a terminal sends a paste that it doesn't mark.
fn in_one_piece(person: &mut Person, text: &str) {
    person.waits(100);
    for letter in text.chars() {
        let code = if letter == '\r' { Code::Enter } else { Code::Char(letter) };
        person.app.input(Input::Key(Key { burst: true, ..Key::new(code) }));
    }
    person.screen();
}

/// S2: a number in a paste is text, for a plan, a question of the model and one of permission.
#[test]
fn a_number_in_a_paste_answers_nothing() {
    for pasted in ["2abc", "1\r", "1", "2 1 2 1"] {
        for ask in [plan, question, |person: &mut Person| {
            wants(person, Some("Bash(make test:*)"));
            has_read(person);
        }] {
            let mut person = Person::new();
            ask(&mut person);
            in_one_piece(&mut person, pasted);
            assert_eq!(answers(&mut person), [], "{pasted:?}\n{}", person.screen());
        }
    }
    // It isn't lost: it stands where one writes an answer in one's own words.
    let mut person = Person::new();
    question(&mut person);
    in_one_piece(&mut person, "2abc");
    assert!(person.screen().contains("2abc"), "{}", person.screen());
}

fn wants_to_write(person: &mut Person, path: &str) {
    let arguments = json!({"file_path": path, "old_string": "a = 1", "new_string": "a = 2"}).to_string();
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r1", "reason": "it is outside the project",
            "call": {"id": "c1", "name": "Edit", "arguments": arguments},
            "access": {"kind": "write", "paths": [path]}}),
    );
}

/// The words of a screen without the breaks between its rows.
fn joined(screen: &str) -> String {
    screen.lines().map(|line| line.trim().trim_start_matches('?').trim()).collect()
}

/// S5: two files of one name in two folders are two questions, also where the path has no room in the title.
#[test]
fn a_question_about_a_file_has_all_of_its_path() {
    let deep = |last: &str| format!("/srv/{}{last}/settings/production/.env", "a-long-name/".repeat(9));
    for width in [40, 60, 90, 140] {
        let screens = ["shop", "bank"].map(|last| {
            let mut person = Person::new();
            person.size = (width, 40);
            wants_to_write(&mut person, &deep(last));
            let screen = has_read(&mut person);
            assert!(joined(&screen).contains(&deep(last)), "{width}\n{screen}");
            screen
        });
        assert_ne!(screens[0], screens[1], "{width}");
    }
    // Letters that nobody sees are named, and a short path stands in the title alone.
    let mut person = Person::new();
    wants_to_write(&mut person, "/etc/ho\u{202e}sts");
    let screen = has_read(&mut person);
    assert_eq!(screen.matches("/etc/ho<U+202E>sts").count(), 1, "{screen}");
}

const TOO_SMALL: &str = "Make the window";

/// S6: in a window of any size either everything about a command can be read, or it can't be allowed.
#[test]
fn what_can_be_allowed_can_be_read() {
    let parts: Vec<String> = (100..160).map(|n| format!("echo {n};")).collect();
    let command = parts.join(" ");
    let mut sizes = Vec::new();
    for width in [20, 24, 33, 48, 90] {
        sizes.extend((3..30).map(|height| (width, height)));
    }
    let mut readable = 0;
    for size in sizes {
        let mut person = Person::new();
        person.size = size;
        person.asks(None, "p", &command);
        let mut seen = has_read(&mut person);
        for _ in 0..80 {
            person.app.input(Input::Key(Key::new(Code::PageDown)));
            seen += &person.screen();
        }
        // The first answer is yes.
        has_read(&mut person);
        person.press(Code::Enter);
        let sent = answers(&mut person);
        if sent.is_empty() {
            assert!(joined(&seen).contains(TOO_SMALL), "{size:?}\n{}", person.screen());
            // A no can be said to anything.
            person.press(Code::Escape);
            assert_eq!(answers(&mut person).len(), 1, "{size:?}");
            continue;
        }
        readable += 1;
        assert!(seen.contains("Yes, run it once"), "{size:?}\n{seen}");
        for n in 100..160 {
            assert!(seen.contains(&n.to_string()), "{n} was never there in {size:?}");
        }
    }
    assert!(readable > 60, "it works in {readable} of 135 sizes");
}

/// S6: a window that got smaller hides what was read, and one that got larger again has to be read again.
#[test]
fn a_window_that_changes_asks_again() {
    let mut person = Person::new();
    person.asks(None, "p", "make");
    has_read(&mut person);
    person.size = (20, 4);
    let screen = person.screen();
    assert!(joined(&screen).contains(TOO_SMALL), "{screen}");
    person.waits(2_000);
    person.screen();
    person.press(Code::Enter);
    person.press(Code::Char('1'));
    assert_eq!(answers(&mut person), []);
    person.ctrl('u');
    person.size = (90, 24);
    person.screen();
    person.app.input(Input::Key(Key::new(Code::Enter)));
    assert_eq!(answers(&mut person), [], "nobody has read it yet");
    has_read(&mut person);
    person.press(Code::Enter);
    assert_eq!(answers(&mut person), allowed("p"));
}

/// The same for a plan and for a question of the model: no answer where the answers can't be seen.
#[test]
fn no_question_is_answered_in_a_window_too_small_for_it() {
    let mut readable = 0;
    for ask in [plan, question] {
        for height in 1..30 {
            let mut person = Person::new();
            person.size = (30, height);
            ask(&mut person);
            // A plan is read to its end with Enter first.
            for _ in 0..12 {
                let screen = has_read(&mut person);
                person.press(Code::Enter);
                if !answers(&mut person).is_empty() {
                    assert!(screen.contains("Yes") || screen.contains("Red"), "{height}\n{screen}");
                    readable += 1;
                    break;
                }
            }
        }
    }
    assert!(readable > 30, "it works in {readable} of 58 windows");
}

/// S4, S6: all of what is allowed for ever stands there, also where it needs three rows.
#[test]
fn a_lasting_yes_says_all_of_what_it_allows() {
    let command = "cargo run --package the-one-with-the-long-name --example another-long-name";
    for width in [30, 44, 60, 90] {
        let mut person = Person::new();
        person.size = (width, 30);
        person.sees(
            None,
            json!({"type": "permission_requested", "request_id": "r1", "reason": "no rule",
                "call": {"id": "c1", "name": "Bash", "arguments": "{}"}, "suggested_rule": format!("Bash({command}:*)"),
                "access": {"kind": "execute", "command": format!("{command} --release"), "cwd": "/work/shop"}}),
        );
        has_read(&mut person);
        person.press(Code::Char('2'));
        let screen = has_read(&mut person);
        let words = |text: &str| text.split_whitespace().collect::<String>();
        let allows = words(&format!("Yes, always allow Bash({command}:*) in this project"));
        assert!(words(&screen).contains(&allows), "{width}\n{screen}");
        person.press(Code::Char('1'));
        assert_eq!(answers(&mut person).len(), 1, "{width}");
    }
}

/// 2A6: the row that says how much is hidden counts down with every page, and the keys stand below the answers in every
/// window that isn't low.
#[test]
fn what_is_hidden_counts_down() {
    let mut person = Person::new();
    person.size = (80, 24);
    let lines: String = (1..=30).map(|n| format!("line {n}\n")).collect();
    let arguments = json!({"file_path": "/work/shop/a.txt", "content": lines}).to_string();
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r1", "reason": "",
            "call": {"id": "c1", "name": "Write", "arguments": arguments},
            "access": {"kind": "write", "paths": ["/work/shop/a.txt"]}}),
    );
    let mut screen = has_read(&mut person);
    let hidden = |screen: &str| {
        let row = screen.lines().find(|row| row.contains('⋯')).unwrap_or_else(|| panic!("{screen}"));
        let words: Vec<&str> = row.split_whitespace().collect();
        (words[1].parse::<usize>().unwrap(), row.contains("hidden"))
    };
    let mut before = hidden(&screen);
    assert!(before.1 && screen.contains("ctrl+o shows all") && screen.contains("enter choose"), "{screen}");
    for _ in 0..40 {
        person.press(Code::PageDown);
        screen = has_read(&mut person);
        let now = hidden(&screen);
        if !now.1 {
            break;
        }
        assert!(now.0 < before.0, "{} and then {}\n{screen}", before.0, now.0);
        before = now;
    }
    assert!(!hidden(&screen).1 && screen.contains("PgUp to go back"), "{screen}");
    assert!(screen.contains("line 27") && screen.contains("line 30"), "{screen}");
}

fn goes_to_agent(person: &mut Person) {
    person.ctrl('t');
    person.press(Code::Enter);
}

/// 4S3: words in the prompt take no answer away. Somebody was writing when the question came, so their keys belong to
/// the sentence for a while. Then every key that stands there counts, whatever the question came upon.
#[test]
fn a_number_answers_with_words_in_the_prompt() {
    type Before = fn(&mut Person);
    let before: [(&str, Before); 5] = [
        ("a sentence", |person| drop(person.types("and a line in"))),
        ("a list", |person| drop(person.types("look at /he"))),
        ("a page", |person| {
            person.types("half a sentence");
            person.press(Key { alt: true, ..Key::new(Code::Char('p')) });
        }),
        ("another agent", |person| {
            person.types("for the main one");
            goes_to_agent(person);
            person.types("for the agent");
        }),
        ("a question", |person| {
            person.types("half a sentence");
            person.asks(None, "r0", "ls");
            person.screen();
            person.waits(3_000);
            person.press(Code::Char('1'));
            assert_eq!(person.sent(), allowed("r0"));
        }),
    ];
    for (what, before) in before {
        let mut person = Person::with_agents(1);
        before(&mut person);
        let written = person.screen();
        person.asks(None, "r1", "make test");
        person.screen();
        person.waits(600);
        let is_ready = person.screen().contains("enter choose");
        assert!(!is_ready, "{what}: the keys stand there once they count\n{written}");
        person.waits(2_000);
        let screen = person.screen();
        assert!(screen.contains("enter choose") && screen.contains("make test"), "{what}: {screen}");
        person.press(Code::Char('1'));
        assert_eq!(person.sent(), allowed("r1"), "{what}: {}", person.screen());
    }
}

/// 4S3: a pause in the middle of a sentence is longer than the one between two words. What is typed then is no yes.
#[test]
fn a_number_in_a_sentence_answers_nothing() {
    for pause in [100, 600, 1_500] {
        let mut person = Person::new();
        person.types("please do ");
        person.asks(None, "r1", "make test");
        person.screen();
        person.waits(pause);
        person.screen();
        let screen = person.types("2 and 3");
        assert_eq!(person.sent(), [], "{pause}");
        assert!(screen.contains("please do 2 and 3"), "{pause}: {screen}");
    }
    // Somebody stopped to think, and the question came just before they went on. Nobody has read it yet.
    for (before, after) in [(1_900, 500), (1_900, 1_500), (60_000, 500), (60_000, 1_500)] {
        for (goes_on, written) in [(&[Code::Char('1')][..], "please do 1"), (&[Code::Enter], "please do")] {
            let mut person = Person::new();
            person.types("please do ");
            person.waits(before);
            person.asks(None, "r1", "make test");
            person.screen();
            person.waits(after);
            person.screen();
            goes_on.iter().for_each(|key| drop(person.press(*key)));
            let screen = person.types(" more thing");
            assert_eq!(person.sent(), [], "{before} {after} {goes_on:?}");
            assert!(screen.contains(written) && screen.contains("more thing"), "{before} {after}: {screen}");
        }
    }
}

/// 4S11: what has no room is one key away, in the whole window. Reading it is no answer, and after it the question has
/// to be seen again.
#[test]
fn ctrl_o_shows_all_that_a_question_hides() {
    let mut person = Person::new();
    person.size = (90, 30);
    let command: String = (1..=60).map(|n| format!("echo step {n:02}\n")).collect();
    wants_to_run(&mut person, None, &command);
    let screen = has_read(&mut person);
    assert!(screen.contains("rows hidden") && screen.contains("ctrl+o shows all"), "{screen}");
    let mut seen = person.ctrl('o');
    assert!(seen.contains("step 01") && !seen.contains("Yes, run it once"), "{seen}");
    for key in [Code::Char('1'), Code::Char('y'), Code::Enter] {
        person.waits(3_000);
        person.press(key);
        assert_eq!(answers(&mut person), [], "{key:?}");
    }
    person.press(Code::Home);
    (0..6).for_each(|_| seen.push_str(&person.press(Code::PageDown)));
    for n in 1..=60 {
        assert!(seen.contains(&format!("step {n:02}")), "{n}");
    }
    let screen = person.press(Code::Escape);
    assert!(screen.contains("Yes, run it once"), "{screen}");
    person.press(Code::Char('1'));
    assert_eq!(answers(&mut person), [], "nobody has seen the answers again yet");
    person.press(Code::Backspace);
    has_read(&mut person);
    person.press(Code::Char('1'));
    assert_eq!(answers(&mut person), allowed("r1"));
}

/// 4S11: a change that fits into the window stands there whole. Our own words about the mode, and what was said
/// before, take no row from it.
#[test]
fn a_change_goes_before_our_words() {
    let mut person = Person::with_agents(0);
    person.size = (120, 36);
    person.sees(None, message("assistant", &"- said before\n".repeat(30)));
    let added: String = (1..=18).map(|n| format!("+line {n:02}\n")).collect();
    person.app.preview("r1".into(), "/work/shop/a.js", &format!("@@ -1,0 +1,18 @@\n{added}"), false);
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r1", "reason": "This mode asks before changing files", "by_mode": true,
            "call": {"id": "c1", "name": "Edit", "arguments": "{}"}, "access": {"kind": "write", "paths": ["/work/shop/a.js"]}}),
    );
    let screen = has_read(&mut person);
    for n in 1..=18 {
        assert!(screen.contains(&format!("line {n:02}")), "{n}\n{screen}");
    }
    assert!(!screen.contains("hidden") && !screen.contains("This mode asks"), "{screen}");
}

/// Somebody wants to change 40 lines of a file, for this reason.
fn wants_to_change(person: &mut Person, reason: &str, by_mode: bool) -> String {
    let added: String = (1..=40).map(|n| format!("+line {n:02}\n")).collect();
    person.app.preview("r1".into(), "/work/shop/a.js", &format!("@@ -1,0 +1,40 @@\n{added}"), false);
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r1", "reason": reason, "by_mode": by_mode,
            "call": {"id": "c1", "name": "Edit", "arguments": "{}"},
            "access": {"kind": "write", "paths": ["/work/shop/a.js"]}}),
    );
    has_read(person)
}

/// 4S11: what a rule or a hook says was written to be read now, so a row of it stays beside the largest change. Only
/// that the mode asks gives way. All of both is behind ctrl+o, below the change.
#[test]
fn a_reason_stays_unless_only_the_mode_asks() {
    let rule = "The rule Edit(*.js) in .claude/settings.json of this project asks, because the files there are \
        generated and a change by hand is lost with the next build";
    let mode = "This mode asks before changing files";
    for (reason, by_mode, stays) in [(rule, false, true), (mode, true, false), (mode, false, true)] {
        let mut person = Person::with_agents(0);
        person.size = (100, 24);
        let screen = wants_to_change(&mut person, reason, by_mode);
        let rows = screen.lines().filter(|row| row.contains("Why ") || row.contains("generated")).count();
        assert_eq!(rows, usize::from(stays), "{by_mode}\n{screen}");
        assert!(screen.contains("rows hidden") && screen.contains("ctrl+o shows all"), "{screen}");
        person.ctrl('o');
        let end = person.press(Code::End);
        let words: Vec<&str> = end.split_whitespace().collect();
        assert!(words.join(" ").contains(reason), "{end}");
        let place = |words: &str| end.lines().position(|row| row.contains(words)).unwrap();
        assert!(place("line 40") < place("Why "), "{end}");
    }
}

/// 4S11: also in the view of everything the keys that end something do what they do everywhere.
#[test]
fn what_ends_something_does_so_while_all_is_read() {
    let opened = || {
        let mut person = Person::with_agents(0);
        person.size = (100, 24);
        wants_to_change(&mut person, "a rule asks", false);
        let screen = person.ctrl('o');
        assert!(screen.contains("back to the answers"), "{screen}");
        person.sent();
        person
    };
    let mut person = opened();
    person.ctrl('c');
    assert_eq!(person.sent(), [Command::Interrupt], "ctrl+c stops the work");

    let mut person = opened();
    let screen = person.ctrl('d');
    assert!(screen.contains("ctrl+d again stops the work and leaves"), "{screen}");
    assert_eq!(person.sent(), []);
    person.ctrl('d');
    assert_eq!(person.sent(), [Command::Shutdown], "ctrl+d twice leaves");

    // With Esc it is the other way round: here it goes back, and only there it is a no.
    let mut person = opened();
    let screen = person.press(Code::Escape);
    assert!(screen.contains("Yes, this once"), "{screen}");
    assert_eq!(person.sent(), []);
}
