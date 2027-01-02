//! The panel for who pays, as values: no terminal, and a clock of the test's own.

#![allow(clippy::unwrap_used, reason = "only tests use this")]

use blinkcode_protocol::{Command, Event};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Answer, App, Code, Effect, Help, Input, Key, Options, Screen, SignedIn};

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

fn help(words: &str, first: Answer) -> Help {
    let page = (first == Answer::OpenAndWait).then(|| "https://example.com/add".into());
    Help { words: words.into(), page, ways: vec![first, Answer::OwnKey, Answer::Local] }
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
    app.help(Some(help("The sign-in no longer works.", Answer::SignIn)));
    let screen = ready(&mut app, 3_000);
    assert!(
        screen.contains("The sign-in no longer works.") && !screen.contains("half a thought"),
        "{screen}"
    );
    // Nobody knows whether that Enter was for the words, and they can't be seen now. An arrow goes to the panel.
    assert!(screen.contains("↑↓ answer") && !screen.contains("enter choose"), "{screen}");
    press(&mut app, Code::Enter);
    assert_eq!((app.take_effects().len(), app.take_commands().len()), (0, 0));
    press(&mut app, Code::Up);
    assert!(ready(&mut app, 4_000).contains("enter choose"));
    press(&mut app, Code::Enter);
    assert_eq!(app.take_effects(), [Effect::SignIn]);
    app.signed_in(Ok(Some(SignedIn::Done("Acme".into()))));
    assert_eq!(app.take_commands(), [goes_on()]);
    assert!(draw(&mut app).marks("half a thought"));
}

/// 4P13: without a network the last row opens the session all the same, so it says that. Nothing was begun that one
/// could cancel.
#[test]
fn without_a_network_the_last_row_says_what_comes() {
    let offline = || {
        let ways = vec![Answer::TryAgain, Answer::Local, Answer::Offline];
        let mut app = App::new(Options::default());
        app.trouble(Help { words: "This computer is offline.".into(), page: None, ways });
        let screen = ready(&mut app, 3_000);
        assert!(screen.contains("3   Continue without internet"), "{screen}");
        assert!(!screen.contains("Cancel"), "{screen}");
        app
    };
    // 5P7: with empty rows above it the page has its row of keys in a small window, too.
    let mut screen = Screen::new(60, 20);
    let mut app = offline();
    app.draw(&mut screen);
    assert!(screen.text().contains("enter choose"), "{}", screen.text());
    for key in [Code::Escape, Code::Char('3')] {
        let mut app = offline();
        press(&mut app, key);
        assert_eq!((app.take_effects(), app.take_commands()), (vec![], vec![]));
        assert!(!draw(&mut app).contains("This computer is offline."), "{key:?}");
    }
}

/// A key that was on its way to the prompt decides nothing.
#[test]
fn a_key_that_comes_with_the_panel_does_not_count() {
    let mut app = stopped("payment");
    app.take_effects();
    app.help(Some(help("Your balance is used up.", Answer::OpenAndWait)));
    draw(&mut app);
    press(&mut app, Code::Enter);
    assert_eq!(app.take_effects(), [], "no browser opens");
    press(&mut app, Code::Char('a'));
    assert!(draw(&mut app).marks("a"), "the word goes where it was meant to go");
}

#[test]
fn the_wait_says_how_long_and_ends_with_the_next_turn() {
    let mut app = stopped("payment");
    app.take_effects();
    app.help(Some(help("Your balance is used up.", Answer::OpenAndWait)));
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

/// Found at the start, before anybody asked: what is written stays, a key that was on its way
/// decides nothing, and nothing is sent afterwards that nobody sent.
#[test]
fn a_trouble_at_the_start_keeps_what_is_written() {
    let mut app = App::new(Options::default());
    app.set_time(1_000);
    app.input(Input::Paste("half a thought".into()));
    app.trouble(help("The sign-in no longer works.", Answer::SignIn));
    draw(&mut app);
    press(&mut app, Code::Enter);
    assert_eq!((app.take_effects().len(), app.take_commands().len()), (0, 0));
    app.trouble(help("The sign-in no longer works.", Answer::SignIn));
    let screen = ready(&mut app, 3_000);
    assert!(screen.contains("Use my own API key") && screen.contains("on this computer"), "{screen}");
    press(&mut app, Code::Up);
    ready(&mut app, 4_000);
    press(&mut app, Code::Enter);
    assert_eq!(app.take_effects(), [Effect::SignIn]);
    app.signed_in(Ok(Some(SignedIn::Done("Acme".into()))));
    assert_eq!(app.take_commands(), []);
    assert!(draw(&mut app).marks("half a thought"));
}

/// The name on the start page lights up for a moment. A panel that came meanwhile is open for hours, and the screen sleeps.
#[test]
fn nothing_moves_behind_a_panel() {
    let mut app = App::new(Options::default());
    app.let_name_move(true);
    app.set_time(1_000);
    draw(&mut app);
    assert!(app.wakes_at().is_some_and(|at| at < 1_100), "the name moves");
    app.trouble(help("The sign-in no longer works.", Answer::SignIn));
    for now in (1_040..6_000).step_by(40) {
        app.set_time(now);
        draw(&mut app);
    }
    assert_eq!(app.wakes_at(), None);
}

/// The service was away for a moment. When it answers again, the prompt goes out by itself.
#[test]
fn trying_again_goes_on_or_says_what_is_wrong_now() {
    let mut app = stopped("unavailable");
    app.take_effects();
    app.help(Some(help("Blink can't be reached.", Answer::TryAgain)));
    ready(&mut app, 3_000);
    press(&mut app, Code::Enter);
    assert_eq!(app.take_effects(), [Effect::LookAgain]);
    app.looked_again(Some(help("Still away.", Answer::TryAgain)));
    assert!(ready(&mut app, 5_000).contains("Still away."));
    press(&mut app, Code::Enter);
    app.looked_again(None);
    assert_eq!(app.take_commands(), [goes_on()]);
}
