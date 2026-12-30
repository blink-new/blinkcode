//! The three screens that set the look, as text.

#![allow(clippy::unwrap_used, reason = "a test that can't read its session should fail")]

use std::fs;

use blinkcode_protocol::Event;
use blinkcode_tui::{App, Screen};

fn screen(session: &str, cols: usize, rows: usize) -> String {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");
    let options = fs::read_to_string(format!("{folder}/options.json")).unwrap();
    let mut app = App::new(serde_json::from_str(&options).unwrap());
    for line in fs::read_to_string(format!("{folder}/{session}.jsonl")).unwrap().lines() {
        app.event(serde_json::from_str::<Event>(line).unwrap());
    }
    let mut screen = Screen::new(cols, rows);
    app.settle_for_picture(&mut screen);
    screen.text()
}

#[test]
fn first_start() {
    insta::assert_snapshot!(screen("first-start", 110, 30));
}

#[test]
fn working_turn_with_a_diff() {
    insta::assert_snapshot!(screen("working-turn", 110, 44));
}

#[test]
fn permission_question() {
    insta::assert_snapshot!(screen("permission", 110, 44));
}

#[test]
fn takeover_offer() {
    insta::assert_snapshot!(screen("takeover", 80, 24));
}

#[test]
fn undo_plan() {
    insta::assert_snapshot!(screen("undo", 80, 32));
}

#[test]
fn receipt_of_a_turn() {
    insta::assert_snapshot!(screen("receipt", 80, 34));
}

/// TUI-105
#[test]
fn everything_fits_a_small_terminal() {
    for session in ["first-start", "working-turn", "permission", "takeover", "undo", "receipt"] {
        for (cols, rows) in [(80, 24), (60, 16), (40, 12), (20, 10), (5, 3), (1, 1), (200, 1), (1, 200)] {
            let text = screen(session, cols, rows);
            assert!(text.lines().count() <= rows, "{session} at {cols}x{rows}\n{text}");
        }
    }
    insta::assert_snapshot!(screen("permission", 40, 20));
}

mod answering {
    use blinkcode_protocol::{Command, Decision, Event, EventBody};
    use blinkcode_tui::{App, Code, Input, Key, Options, Screen};

    /// An app with a permission question that arrived at `at`, drawn once.
    fn asked(app: &mut App, id: &str, at: u64) {
        let line = r#"{"seq":1,"at":0,"type":"permission_requested","request_id":"","call":{"id":"c","name":"Bash","arguments":"{}"},"access":{"kind":"execute","command":"make","cwd":"/w"},"reason":"no rule","suggested_rule":"Bash(make:*)"}"#;
        let mut event: Event = serde_json::from_str(line).unwrap();
        event.at = at;
        if let EventBody::PermissionRequested { request_id, .. } = &mut event.body {
            *request_id = id.into();
        }
        app.event(event);
        draw(app);
    }

    fn draw(app: &mut App) -> String {
        let mut screen = Screen::new(80, 24);
        app.draw(&mut screen);
        app.shown();
        screen.text()
    }

    fn press(app: &mut App, code: Code, at: u64) {
        app.set_time(at);
        app.input(Input::Key(code.into()));
        draw(app);
    }

    fn answer(id: &str) -> Vec<Command> {
        vec![Command::Permission { request_id: id.into(), decision: Decision::Allow }]
    }

    /// TUI-259: `yes please do 1 and 2`, ten keys a second, then Enter.
    #[test]
    fn typing_goes_to_the_draft_and_answers_nothing() {
        let mut app = App::new(Options::default());
        asked(&mut app, "a", 1_000);
        let text = "yes please do 1 and 2";
        for (index, letter) in text.chars().enumerate() {
            press(&mut app, Code::Char(letter), 1_010 + index as u64 * 100);
        }
        press(&mut app, Code::Enter, 1_010 + text.len() as u64 * 100);
        assert_eq!(app.take_commands(), []);
        assert!(draw(&mut app).contains(&format!("Draft    {text}")));
        press(&mut app, Code::Enter, 9_000);
        assert_eq!(app.take_commands(), answer("a"));
    }

    /// TUI-260, TUI-261
    #[test]
    fn a_double_enter_answers_only_the_question_that_was_read() {
        let mut app = App::new(Options::default());
        asked(&mut app, "a", 1_000);
        asked(&mut app, "b", 1_950);
        asked(&mut app, "c", 1_960);
        press(&mut app, Code::Enter, 2_000);
        press(&mut app, Code::Enter, 2_030);
        let held = Key { repeat: true, ..Key::new(Code::Enter) };
        for at in 0..40 {
            app.set_time(2_100 + at * 30);
            app.input(Input::Key(held));
            draw(&mut app);
        }
        assert_eq!(app.take_commands(), answer("a"));
        assert!(draw(&mut app).contains("1 more waiting"));
    }

    /// TUI-177, TUI-191, TUI-151
    #[test]
    fn bursts_pastes_and_focus_do_not_answer() {
        let mut app = App::new(Options::default());
        asked(&mut app, "a", 1_000);
        app.set_time(5_000);
        for code in [Code::Char('y'), Code::Char('1'), Code::Enter] {
            app.input(Input::Key(Key { burst: true, ..Key::new(code) }));
        }
        app.set_time(9_000);
        app.input(Input::Paste("y\n1\n".into()));
        app.input(Input::Focus(true));
        press(&mut app, Code::Enter, 9_200);
        assert_eq!(app.take_commands(), []);
        assert!(draw(&mut app).contains("Draft    y1y 1"));
    }
}
