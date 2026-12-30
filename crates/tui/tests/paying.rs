//! The panel for who pays, as values: no terminal, and a clock of the test's own.

#![allow(clippy::unwrap_used, reason = "only tests use this")]

use blinkcode_protocol::{Command, Event};
use blinkcode_tui::{App, Code, Effect, Help, Input, Key, Options, Screen, SignedIn};

const MINUTE: u64 = 60_000;

/// A turn that ends for this reason.
fn stopped(kind: &str) -> App {
    let mut app = App::new(Options::default());
    app.set_time(1_000);
    let bodies = [
        r#""type":"turn_started","turn":1"#.to_owned(),
        format!(r#""type":"error","kind":"{kind}","message":"No.""#),
        r#""type":"turn_finished","turn":1,"outcome":"failed","duration_ms":5"#.to_owned(),
    ];
    for (seq, body) in bodies.iter().enumerate() {
        app.event(serde_json::from_str::<Event>(&format!(r#"{{"seq":{seq},"at":1000,{body}}}"#)).unwrap());
    }
    app
}

fn draw(app: &mut App) -> String {
    let mut screen = Screen::new(90, 24);
    app.draw(&mut screen);
    app.shown();
    screen.text()
}

fn press(app: &mut App, code: Code) {
    app.input(Input::Key(Key::new(code)));
}

/// Draws the panel and lets the time pass after which a key counts.
fn ready(app: &mut App, now: u64) -> String {
    draw(app);
    app.set_time(now);
    draw(app)
}

fn goes_on() -> Command {
    Command::Prompt { parts: Vec::new() }
}

/// F-0012 needs this: somebody wrote the next prompt when the panel came.
#[test]
fn the_draft_waits_behind_the_panel() {
    let mut app = stopped("sign_in");
    assert!(app.take_effects().iter().any(|effect| matches!(effect, Effect::FindHelp { .. })));
    app.input(Input::Paste("half a thought".into()));
    app.help(Some(Help::SignIn));
    let screen = ready(&mut app, 3_000);
    assert!(screen.contains("Your sign-in has ended") && !screen.contains("half a thought"), "{screen}");
    press(&mut app, Code::Enter);
    assert_eq!(app.take_effects(), [Effect::SignIn]);
    app.signed_in(Ok(Some(SignedIn::Same)));
    assert_eq!(app.take_commands(), [goes_on()]);
    assert!(draw(&mut app).contains("› half a thought"));
}

/// A key that was on its way to the prompt decides nothing.
#[test]
fn a_key_that_comes_with_the_panel_does_not_count() {
    let mut app = stopped("payment");
    app.take_effects();
    app.help(Some(Help::AddMoney { page: "https://example.com/add".into() }));
    draw(&mut app);
    press(&mut app, Code::Enter);
    assert_eq!(app.take_effects(), [], "no browser opens");
    press(&mut app, Code::Char('a'));
    assert!(draw(&mut app).contains("› a"), "the word goes where it was meant to go");
}

#[test]
fn the_wait_says_how_long_and_ends_with_the_next_turn() {
    let mut app = stopped("payment");
    app.take_effects();
    app.help(Some(Help::AddMoney { page: "https://example.com/add".into() }));
    ready(&mut app, 3_000);
    press(&mut app, Code::Enter);
    let opened = Effect::Open("https://example.com/add".into());
    assert_eq!(app.take_effects(), [opened, Effect::AwaitMoney]);
    let screen = draw(&mut app);
    assert!(screen.contains("10 min left") && screen.contains("https://example.com/add"), "{screen}");
    let next = app.wakes_at().unwrap();
    assert!(next <= 3_000 + MINUTE, "the screen draws again within a minute");
    app.set_time(3_000 + 5 * MINUTE + 1);
    assert!(draw(&mut app).contains("5 min left"));
    // The person goes on in another way, and the money of later starts nothing.
    let turn = r#"{"seq":9,"at":400000,"type":"turn_started","turn":2}"#;
    app.event(serde_json::from_str::<Event>(turn).unwrap());
    assert_eq!(app.take_effects(), [Effect::StopWaiting]);
    app.money(Ok(()));
    assert_eq!(app.take_commands(), []);
}

/// The marked row, Enter and Esc all leave somebody else's money alone.
#[test]
fn another_payer_needs_a_choice() {
    for code in [Code::Enter, Code::Escape] {
        let mut app = stopped("sign_in");
        app.take_effects();
        app.signed_in(Ok(Some(SignedIn::Other("Acme".into()))));
        let screen = ready(&mut app, 3_000);
        assert!(screen.contains("“Acme” would pay"), "{screen}");
        press(&mut app, code);
        assert_eq!((app.take_effects().len(), app.take_commands().len()), (0, 0));
    }
}
