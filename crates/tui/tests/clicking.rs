//! What a click does, and what it doesn't.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, SwarmOrder};
use blinkcode_tui::{Code, Effect, Input, Mouse, MouseKind};
use serde_json::json;
use support::*;

fn place(person: &mut Person, words: &str) -> (usize, usize) {
    let screen = person.screen();
    let found = screen
        .lines()
        .enumerate()
        .find_map(|(row, line)| Some((line[..line.find(words)?].chars().count(), row)));
    found.unwrap_or_else(|| panic!("{words:?} is not on\n{screen}"))
}

fn event(person: &mut Person, kind: MouseKind, (col, row): (usize, usize)) {
    person.app.input(Input::Mouse(Mouse { kind, col, row }));
    person.screen();
}

fn click(person: &mut Person, words: &str) {
    let at = place(person, words);
    event(person, MouseKind::Press, at);
    event(person, MouseKind::Release, at);
}

/// AGENT-264: the click that brings the window to the front chooses nothing.
#[test]
fn a_click_into_the_window_only_brings_it_to_the_front() {
    let mut person = Person::with_agents(0);
    person.asks(None, "p", "rm -rf dist");
    person.screen();
    person.waits(5_000);
    person.app.input(Input::Focus(false));
    person.app.input(Input::Focus(true));
    click(&mut person, "Yes, this once");
    person.waits(50);
    click(&mut person, "Yes, this once");
    person.waits(5_000);
    assert_eq!(person.sent(), []);
}

/// Neither a double click nor a question that has just come is a yes.
#[test]
fn a_yes_needs_a_second_thought() {
    let mut person = Person::with_agents(0);
    person.asks(None, "p", "make");
    click(&mut person, "Yes, this once");
    assert_eq!(person.sent(), [], "nobody has read it yet");
    person.waits(2_000);
    for _ in 0..5 {
        click(&mut person, "Yes, this once");
        person.waits(60);
    }
    assert_eq!(person.sent(), [], "one gesture");
    person.waits(2_000);
    click(&mut person, "No");
    person.waits(2_000);
    click(&mut person, "Yes, this once");
    assert_eq!(person.sent(), [], "a click on something else in between");
    person.waits(2_000);
    click(&mut person, "Yes, this once");
    assert_eq!(person.sent(), allowed("p"));
}

/// What a click would act on is seen before it, and a key takes that away.
#[test]
fn what_can_be_clicked_is_seen_under_the_pointer() {
    let mut person = Person::with_agents(2);
    let colored = |person: &mut Person| {
        let mut screen = blinkcode_tui::Screen::new(90, 24);
        person.app.draw(&mut screen);
        let theme = blinkcode_tui::Theme::new(blinkcode_tui::Depth::True, None);
        blinkcode_tui::picture::svg(&screen, &theme)
    };
    let before = colored(&mut person);
    let at = place(&mut person, "2 agents");
    event(&mut person, MouseKind::Move, at);
    assert_ne!(colored(&mut person), before);
    event(&mut person, MouseKind::Move, (at.0, 0));
    assert_eq!(colored(&mut person), before, "nothing is under it there");
    event(&mut person, MouseKind::Move, at);
    person.press(Code::Left);
    assert_eq!(colored(&mut person), before);
}

/// The list and the question that lie on top get the click, and not what is under them.
#[test]
fn a_click_goes_to_what_is_on_top() {
    let mut person = Person::with_agents(3);
    person.ctrl('t');
    click(&mut person, "agent 2");
    assert!(person.screen().contains("Tell agent 2 something"));
    person.sees(Some("a2"), json!({"type": "text_delta", "text": "looking looking"}));
    click(&mut person, "esc goes back");
    assert!(!person.screen().contains("Tell agent 2 something"), "{}", person.screen());
    person.types("/");
    click(&mut person, "/usage");
    assert!(person.screen().contains("in this session"));
    assert_eq!(person.sent(), []);
}

/// One click opens one page, and a mark over a link opens none.
#[test]
fn a_link_opens_once() {
    let mut person = Person::new();
    person.sees(None, message("assistant", "Read [the page](https://example.com/a) first."));
    let opened = |person: &mut Person| -> Vec<String> {
        let effects = person.app.take_effects().into_iter();
        effects.filter_map(|effect| if let Effect::Open(url) = effect { Some(url) } else { None }).collect()
    };
    click(&mut person, "the page");
    assert_eq!(opened(&mut person), ["https://example.com/a"]);
    let (col, row) = place(&mut person, "the page");
    event(&mut person, MouseKind::Press, (col, row));
    event(&mut person, MouseKind::Drag, (col + 4, row));
    event(&mut person, MouseKind::Release, (col + 4, row));
    assert_eq!(opened(&mut person), Vec::<String>::new());
}

/// Every key that a hint names can be clicked instead.
#[test]
fn hints_can_be_clicked() {
    let mut person = Person::with_agents(0);
    let plan: String = (1..=60).map(|n| format!("{n}. Step {n}\n")).collect();
    person.sees(None, json!({"type": "plan_proposed", "request_id": "p", "plan": plan}));
    person.screen();
    person.waits(1_000);
    assert!(!person.screen().contains("Step 20"));
    click(&mut person, "enter reads on");
    click(&mut person, "enter reads on");
    assert!(person.screen().contains("Step 20"), "{}", person.screen());
    click(&mut person, "ctrl+g opens it");
    assert!(person.app.take_effects().iter().any(|effect| matches!(effect, Effect::Edit(_))));
}

fn plays(person: &mut Person, session: &str) {
    session.lines().for_each(|line| person.sees(None, serde_json::from_str(line).unwrap()));
}

/// The plan of a swarm holds commands that the program will run. Neither a key nor a click starts it
/// before the last of them was on the screen, and everything but the start counts at once.
#[test]
fn a_swarm_starts_only_after_its_plan_was_read() {
    let mut person = Person::new();
    plays(&mut person, include_str!("sessions/swarm-plan.jsonl"));
    person.screen();
    person.waits(5_000);
    assert!(person.screen().contains("enter reads on") && !person.screen().contains("npm run docs:check"));
    // A click, a second one, and the number of the row read on. The hint does too.
    for _ in 0..2 {
        click(&mut person, "Start 7 agents");
        person.waits(500);
    }
    assert!(person.screen().contains("more rows above"), "{}", person.screen());
    person.press(Code::PageUp);
    assert!(!person.screen().contains("above"));
    click(&mut person, "enter reads on");
    assert!(person.screen().contains("more rows above") && person.sent().is_empty());
    let mut seen = person.screen();
    for _ in 0..20 {
        if !seen.contains("npm run docs:check") || !seen.contains("nobody has measured it yet") {
            seen += &person.press(Code::Char('1'));
            assert_eq!(person.sent(), [], "{}", person.screen());
        }
    }
    assert!(["users", "invoices", "npm run docs:check", "Workers"].iter().all(|words| seen.contains(words)));
    person.press(Code::Enter);
    let sent = person.sent();
    assert!(
        matches!(&sent[..], [Command::Swarm(SwarmOrder::Start { plan })] if plan.tasks.len() == 7),
        "{sent:?}"
    );

    let mut person = Person::new();
    plays(&mut person, include_str!("sessions/swarm-plan.jsonl"));
    person.screen();
    person.waits(5_000);
    person.press(Code::Escape);
    assert_eq!(person.sent(), [Command::Swarm(SwarmOrder::Dismiss)]);
}

/// A part of a swarm that nobody works on yet has a row too, and a click on it says so.
#[test]
fn a_click_on_a_part_without_an_agent_opens_nothing() {
    let mut person = Person::new();
    person.size = (100, 40);
    plays(&mut person, include_str!("sessions/swarm.jsonl"));
    let answered = json!({"type": "permission_resolved", "request_id": "1", "allowed": true, "by": "person"});
    person.sees(Some("a6"), answered);
    person.ctrl('t');
    click(&mut person, "waits for 4 parts");
    assert!(person.screen().contains("Nobody works on docs yet"), "{}", person.screen());
    click(&mut person, "Move src/api/products.ts");
    assert!(person.screen().contains("Tell products something"), "{}", person.screen());
    assert_eq!(person.sent(), []);
}
