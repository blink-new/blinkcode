//! A tip on the screen: where it stands, what brings it, and that nothing moves for it.
#![allow(clippy::unwrap_used, reason = "a test that can't go on should fail")]

mod support;

use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{
    App, Code, Effect, Input, Look, Mouse, MouseKind, Options,
    tips::{Known, Moment, News, OwnTip},
};
use serde_json::json;
use support::*;

/// Somebody who has been here before, with a turn that runs.
fn at_work() -> Person {
    let mut person = Person::with_agents(0);
    person.size = (80, 24);
    person.app.set_look(Look { tips: true, ..Look::default() });
    person.app.set_tips(Known { sessions: 5, ..Known::default() });
    person.sent();
    person
}

fn runs(person: &mut Person, id: &str, command: &str) {
    person.sees(
        None,
        json!({"type": "tool_started", "title": command,
            "call": {"id": id, "name": "Bash", "arguments": "{}"},
            "access": {"kind": "execute", "command": command, "cwd": "/work/shop"}}),
    );
}

fn ends(person: &mut Person, id: &str, text: &str, is_error: bool) {
    person.sees(
        None,
        json!({"type": "tool_finished", "call_id": id, "duration_ms": 5,
            "result": {"call_id": id, "content": [{"type": "text", "text": text}], "is_error": is_error}}),
    );
}

fn news(person: &mut Person) -> Vec<News> {
    person.sent();
    let effects = person.app.take_effects();
    effects
        .into_iter()
        .filter_map(|effect| if let Effect::Tip(news) = effect { Some(news) } else { None })
        .collect()
}

/// The next turn has run for five seconds.
fn next_turn(person: &mut Person) -> String {
    person.turn_ends();
    person.sees(None, json!({"type": "turn_started", "turn": 2}));
    person.waits(5_000);
    person.screen()
}

fn asks(person: &mut Person, id: &str, command: &str) {
    person.asks(None, id, command);
    person.sees(
        None,
        json!({"type": "permission_resolved", "request_id": id, "allowed": true, "by": "person"}),
    );
}

/// Each moment as it happens, and the words that come of it in this turn or the next.
#[test]
fn what_happens_brings_its_tip() {
    type Happens = fn(&mut Person);
    let moments: [(&str, Happens); 17] = [
        ("sends it now, and the command goes on", |person| {
            runs(person, "c1", "npm test");
            person.waits(11_000);
            person.types("use tabs");
            person.press(Code::Enter);
            person.waits(100);
        }),
        ("tab keeps a message for after this turn", |person| {
            person.types("use tabs");
            person.press(Code::Enter);
            person.waits(5_000);
        }),
        ("ctrl+b lets the command go on in the background", |person| {
            runs(person, "c1", "npm test");
            person.waits(31_000);
        }),
        ("/permissions shows what runs without a question", |person| {
            (0..3).for_each(|at| asks(person, &format!("r{at}"), "npm publish"));
            person.waits(5_000);
        }),
        ("shift+tab changes how much it asks", |person| {
            (0..5).for_each(|at| asks(person, &format!("r{at}"), &format!("npm run {at}")));
            person.waits(5_000);
        }),
        ("/compact makes room and keeps what matters", |person| {
            person.sees(
                None,
                json!({"type": "usage_updated", "model": "a/big", "context_window": 100_000,
                "usage": {"input": 71_000, "output": 10, "cache_read": 0, "cache_write": 0, "reasoning": 0}}),
            );
            person.waits(5_000);
        }),
        ("/goal goes on until the checks pass", |person| {
            for at in 0..3 {
                runs(person, &format!("c{at}"), "npm test");
                ends(person, &format!("c{at}"), "1 failed", true);
            }
            person.waits(5_000);
        }),
        ("@ finds files while you type", |person| {
            person.turn_ends();
            person.types("look at src/cart.ts, please");
            person.press(Code::Enter);
            person.sees(None, json!({"type": "turn_started", "turn": 2}));
            person.waits(5_000);
        }),
        ("ctrl+v takes a picture from the clipboard", |person| {
            person.turn_ends();
            person.types("what is wrong in shot.png");
            person.press(Code::Enter);
            person.sees(None, json!({"type": "turn_started", "turn": 2}));
            person.waits(5_000);
        }),
        ("/help has all keys and how things work here", |person| {
            person.turn_ends();
            person.types("can blink code use my theme");
            person.press(Code::Enter);
            person.sees(None, json!({"type": "turn_started", "turn": 2}));
            person.waits(5_000);
        }),
        ("a file in .blinkcode/commands makes this a command", |person| {
            for turn in 2..5 {
                person.turn_ends();
                person.types("run all the tests again");
                person.press(Code::Enter);
                person.sees(None, json!({"type": "turn_started", "turn": turn}));
            }
            person.waits(5_000);
        }),
        ("ctrl+f in /model keeps a favorite on top", |person| {
            (0..4).for_each(|at| {
                person.sees(None, json!({"type": "model_changed", "model": format!("a/{at}")}))
            });
            person.waits(5_000);
        }),
        ("/btw asks something while the work goes on", |person| person.waits(61_000)),
        ("/diff shows what this session has changed", |person| {
            person.turn_ends();
            let files = blinkcode_tui::read_diff(
                "diff --git a/one.rs b/one.rs\n--- a/one.rs\n+++ b/one.rs\n@@ -1 +1 @@\n-a\n+b\n",
            );
            person.app.set_work(files, 0);
            person.types("!git diff");
            person.press(Code::Enter);
            person.types("good");
            person.sees(None, json!({"type": "turn_started", "turn": 2}));
            person.waits(5_000);
        }),
        ("esc twice in an empty prompt goes back, files too", |person| {
            let options =
                Options { model: "a/big".into(), still: true, can_undo: true, ..Options::default() };
            person.app = App::new(options);
            person.app.set_look(Look { tips: true, ..Look::default() });
            person.app.set_tips(Known { sessions: 5, ..Known::default() });
            person.types("no, go back to the version before");
            person.press(Code::Enter);
            person.sees(None, json!({"type": "turn_started", "turn": 2}));
            person.sees(None, message("user", "no, go back to the version before"));
            person.waits(5_000);
        }),
        ("blinkcode agents lists all sessions that are open", |person| {
            let moments = vec![Moment::OthersOpen];
            person.app.set_tips(Known { sessions: 5, moments, ..Known::default() });
            person.waits(5_000);
        }),
        ("/init writes down how this project works", |person| {
            let moments = vec![Moment::NoInstructions];
            person.app.set_tips(Known { sessions: 5, moments, ..Known::default() });
            person.waits(5_000);
        }),
    ];
    for (words, happens) in moments {
        let mut person = at_work();
        happens(&mut person);
        let screen = person.screen();
        assert!(screen.contains(words), "{words}: {screen}");
        assert_eq!(screen.matches("Tip ").count(), 1, "{screen}");
    }
}

/// Esc for somebody who only wanted to be heard. It helps the next time.
#[test]
fn whoever_stops_to_be_heard_learns_how_not_to() {
    let mut person = at_work();
    person.types("use tabs");
    person.press(Code::Enter);
    person.press(Code::Escape);
    let screen = next_turn(&mut person);
    assert!(screen.contains("sends a message without stopping"), "{screen}");
}

/// The row is there anyway, so nothing moves when it comes and when it goes.
#[test]
fn nothing_moves_for_it() {
    for size in [(80, 24), (120, 40), (60, 20)] {
        let mut person = at_work();
        person.size = size;
        person.waits(3_000);
        let before = person.screen();
        person.sees(None, json!({"type": "model_changed", "model": "a/big"}));
        person.app.set_tips(Known { sessions: 5, moments: vec![Moment::NoInstructions], ..Known::default() });
        person.waits(1_500);
        let with = person.screen();
        let row =
            with.lines().position(|row| row.contains("Tip ")).unwrap_or_else(|| panic!("{size:?}: {with}"));
        for (at, (was, is)) in before.lines().zip(with.lines()).enumerate() {
            assert!(at == row || was == is || was.contains("esc"), "row {at} moved\n{before}\n{with}");
        }
        assert!(before.lines().nth(row).unwrap().trim().is_empty(), "{before}");
    }
    // In a very low window there is no such row, and then no tip.
    let mut person = at_work();
    person.size = (80, 16);
    person.app.set_tips(Known { sessions: 5, moments: vec![Moment::NoInstructions], ..Known::default() });
    person.waits(5_000);
    assert!(!person.screen().contains("Tip "));
    assert!(news(&mut person).is_empty(), "what nobody saw doesn't count");
}

/// A question, a page, a list: then it is gone, and comes back with the work.
#[test]
fn it_makes_room_for_what_matters_more() {
    let mut person = at_work();
    person.app.set_tips(Known { sessions: 5, moments: vec![Moment::NoInstructions], ..Known::default() });
    person.waits(5_000);
    assert!(person.screen().contains("/init"));
    for key in ['?', '/'] {
        assert!(!person.press(Code::Char(key)).contains("Tip "), "{key}");
        person.press(Code::Escape);
        person.ctrl('u');
    }
    assert!(person.screen().contains("/init"));
    person.asks(None, "r1", "npm publish");
    assert!(!person.screen().contains("Tip "));
}

/// Two seconds on the screen count, a key that it names ends it for good, and off is off.
#[test]
fn what_is_kept_about_it() {
    let mut person = at_work();
    runs(&mut person, "c1", "npm test");
    person.waits(31_000);
    person.screen();
    assert!(news(&mut person).is_empty());
    person.waits(2_000);
    person.screen();
    assert_eq!(news(&mut person), [News::Shown("background".into())]);
    person.ctrl('b');
    assert_eq!(news(&mut person), [News::Used("background".into())]);

    let mut person = at_work();
    person.app.set_look(Look::default());
    person.app.set_tips(Known { sessions: 5, moments: vec![Moment::NoInstructions], ..Known::default() });
    person.waits(9_000);
    assert!(!person.screen().contains("Tip "));
}

fn went_well(person: &mut Person, files: u64, exit_code: i32) {
    let files = json!({"changed": files, "created": 0, "deleted": 0, "lines_added": 1, "lines_removed": 0});
    let usage = json!({"input": 1, "cache_read": 0, "cache_write": 0, "output": 1, "reasoning": 0});
    let checks = json!([{"command": "npm test", "exit_code": exit_code}]);
    let receipt = json!({"checks": checks, "unproved": [], "files": files, "usage": usage});
    person.sees(None, json!({"type": "turn_receipt", "turn": 1, "receipt": receipt}));
}

/// The one thing we ask for: in the turn after one that changed files and passed its check, and never again.
#[test]
fn a_star_is_asked_for_when_things_went_well() {
    for (files, exit_code, asks) in [(2, 0, true), (0, 0, false), (2, 1, false)] {
        let mut person = at_work();
        person.waits(50_000);
        went_well(&mut person, files, exit_code);
        next_turn(&mut person);
        person.waits(6_000);
        assert_eq!(news(&mut person).contains(&News::Asks), asks, "{files} {exit_code}");
        person.app.may_ask_for_star(true);
        let screen = person.screen();
        assert_eq!(screen.contains("Star us: github.com/blink-new/blinkcode"), asks, "{screen}");
        if asks {
            let mut frame = blinkcode_tui::Screen::new(80, 24);
            person.app.draw(&mut frame);
            let row = screen.lines().position(|row| row.contains("Star us")).unwrap();
            let col = screen.lines().nth(row).unwrap().find("github.com").unwrap();
            for kind in [MouseKind::Press, MouseKind::Release] {
                person.app.input(Input::Mouse(Mouse { kind, row, col }));
            }
            let opened = person.app.take_effects();
            assert!(format!("{opened:?}").contains("https://github.com/blink-new/blinkcode"), "{opened:?}");
            went_well(&mut person, files, exit_code);
            next_turn(&mut person);
            assert!(!news(&mut person).contains(&News::Asks) && !person.screen().contains("Star us"));
        }
    }
}

/// A tip that somebody has written is only words, also with an address in it.
#[test]
fn only_our_own_tip_is_a_link() {
    let mut person = at_work();
    let own = OwnTip { id: "own:a".into(), text: "see github.com/a/b for more".into(), ..OwnTip::default() };
    person.app.set_tips(Known { sessions: 5, own: vec![own], ..Known::default() });
    person.waits(5_000);
    let screen = person.screen();
    let (row, line) = screen.lines().enumerate().find(|(_, row)| row.contains("for more")).unwrap();
    let col = line.find("github.com").unwrap();
    person.app.take_effects();
    for kind in [MouseKind::Press, MouseKind::Release] {
        person.app.input(Input::Mouse(Mouse { kind, row, col }));
    }
    let opened = format!("{:?}", person.app.take_effects());
    assert!(!opened.contains("github.com"), "{opened}");
}

/// A word in the prompt stays where it was: the tip stands above it, in gray.
#[test]
fn it_leaves_the_prompt_alone() {
    let mut person = at_work();
    person.app.set_tips(Known { sessions: 5, moments: vec![Moment::NoInstructions], ..Known::default() });
    person.types("and then");
    person.waits(5_000);
    let screen = person.screen();
    assert!(screen.marks("and then") && screen.contains("Tip "), "{screen}");
}
