//! What a click does, and what it doesn't.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_testkit::look::Marks as _;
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
    click(&mut person, "Yes, run it once");
    person.waits(50);
    click(&mut person, "Yes, run it once");
    person.waits(5_000);
    assert_eq!(person.sent(), []);
}

/// Neither a double click nor a question that has just come is a yes.
#[test]
fn a_yes_needs_a_second_thought() {
    let mut person = Person::with_agents(0);
    person.asks(None, "p", "make");
    click(&mut person, "Yes, run it once");
    assert_eq!(person.sent(), [], "nobody has read it yet");
    person.waits(2_000);
    for _ in 0..5 {
        click(&mut person, "Yes, run it once");
        person.waits(60);
    }
    assert_eq!(person.sent(), [], "one gesture");
    person.waits(2_000);
    click(&mut person, "No");
    person.waits(2_000);
    click(&mut person, "Yes, run it once");
    assert_eq!(person.sent(), [], "a click on something else in between");
    person.waits(2_000);
    click(&mut person, "Yes, run it once");
    assert_eq!(person.sent(), allowed("p"));
}

/// "Click it once more" is true only when the answer is still under the pointer, in every window.
#[test]
fn an_answer_stays_where_it_was_clicked() {
    for size in [(90, 40), (90, 24), (60, 14), (40, 12)] {
        let mut person = Person::with_agents(0);
        person.size = size;
        person.asks(None, "p", "make");
        person.screen();
        person.waits(2_000);
        let at = place(&mut person, "Yes, run it once");
        for _ in 0..2 {
            event(&mut person, MouseKind::Press, at);
            event(&mut person, MouseKind::Release, at);
            person.waits(1_000);
        }
        assert_eq!(person.sent(), allowed("p"), "{size:?}");
    }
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
    assert!(person.screen().contains("Message agent 2"));
    person.sees(Some("a2"), json!({"type": "text_delta", "text": "looking looking"}));
    click(&mut person, "esc back");
    assert!(!person.screen().contains("Message agent 2"), "{}", person.screen());
    person.types("/us");
    click(&mut person, "/usage");
    assert!(person.screen().contains("This session"));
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
    assert!(!person.screen().contains("Step 25"));
    click(&mut person, "enter reads on");
    click(&mut person, "enter reads on");
    assert!(person.screen().contains("Step 25"), "{}", person.screen());
    click(&mut person, "ctrl+g opens it");
    assert!(person.app.take_effects().iter().any(|effect| matches!(effect, Effect::Edit(_))));
}

/// 2A10: what the session changed is counted also when no turn is left that says so, as after an undo.
#[test]
fn the_head_counts_without_a_receipt() {
    let mut person = Person::with_agents(0);
    person.size = (90, 30);
    person.turn_ends();
    assert!(person.app.set_work(one_line("a.txt"), 0));
    assert!(person.screen().contains("1 file changed  +1   /diff"), "{}", person.screen());
    assert!(!person.app.set_work(one_line("a.txt"), 0), "nothing to draw anew");
    // 4P36: what the person asks or runs meanwhile takes nothing from it.
    person.sees(None, message("user", "what is it?"));
    person.sees(None, message("assistant", "A file."));
    person.turn_ends();
    assert!(person.screen().contains("1 file changed  +1   /diff"), "{}", person.screen());
    person.sees(None, json!({"type": "own_started", "id": "own1", "command": "ls"}));
    person.sees(
        None,
        json!({"type": "own_finished", "id": "own1", "how": "ended", "exit_code": 0, "output": "",
        "duration_ms": 5}),
    );
    assert!(person.screen().contains("1 file changed  +1   /diff"), "{}", person.screen());
    person.app.set_work(one_line("a.txt"), 2);
    assert!(person.screen().contains("3 files changed  +1"), "two had no room\n{}", person.screen());
    person.app.set_work(Vec::new(), 0);
    assert!(!person.screen().contains("changed"), "{}", person.screen());
}

/// A file in which a line is new.
fn one_line(name: &str) -> Vec<blinkcode_tui::Changed> {
    let head = format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n");
    blinkcode_tui::read_diff(&format!("{head}@@ -1 +1,2 @@\n one\n+two\n"))
}

/// What is being written has nothing to do with a command that is clicked. It stays, and none of it
/// gets among the earlier prompts.
#[test]
fn a_clicked_command_leaves_the_draft_alone() {
    let mut person = Person::with_agents(0);
    person.size = (90, 30);
    let files = json!({"changed": 1, "created": 0, "deleted": 0, "lines_added": 1, "lines_removed": 0});
    let usage = json!({"input": 1, "cache_read": 0, "cache_write": 0, "output": 1, "reasoning": 0});
    let receipt = json!({"checks": [], "unproved": [], "files": files, "usage": usage});
    person.sees(None, json!({"type": "turn_receipt", "turn": 1, "receipt": receipt}));
    person.turn_ends();
    person.app.set_work(one_line("a.txt"), 0);
    person.app.take_effects();
    person.types("not yet sent");
    click(&mut person, "/diff");
    let effects = person.app.take_effects();
    assert!(matches!(effects[..], [Effect::Others(_)]), "{effects:?}");
    assert!(person.screen().contains("Changed in this session: 1 file, +1 −0"), "{}", person.screen());
    assert!(person.press(Code::Escape).marks("not yet sent"), "{}", person.screen());
}

/// What the main agent says stands above the agents and grows while somebody aims at one of them. They keep their rows, or
/// the click goes to where the agent was a moment ago, and nothing happens.
#[test]
fn an_agent_stays_where_it_is_clicked_while_the_answer_above_grows() {
    for size in [(110, 40), (80, 36)] {
        let mut person = Person::with_agents(1);
        person.size = size;
        person.ctrl('t');
        let at = place(&mut person, "agent 1");
        for _ in 0..40 {
            person.sees(None, json!({"type": "text_delta", "text": "waiting "}));
            assert_eq!(place(&mut person, "agent 1"), at, "{}", person.screen());
        }
        event(&mut person, MouseKind::Press, at);
        event(&mut person, MouseKind::Release, at);
        assert!(person.screen().contains("Message agent 1"), "{}", person.screen());
    }
}

/// A list is about the word that the cursor stands behind. A click somewhere else in the line closes it, as the arrow
/// keys do, and Enter is for the line again. What is looked for behind a command stays, wherever in it somebody clicks.
#[test]
fn a_click_into_the_line_leaves_the_list_of_a_word() {
    let mut person = Person::new();
    person.types("read @mai");
    let asked = person.app.take_effects().into_iter().rev().find_map(|effect| match effect {
        Effect::FindFiles { asked, .. } => Some(asked),
        _ => None,
    });
    person.app.found(asked.unwrap(), vec!["main.rs".into()], true);
    assert!(person.screen().contains("main.rs"), "{}", person.screen());
    click(&mut person, "read @mai");
    assert!(!person.screen().contains("main.rs"), "{}", person.screen());
    person.press(Code::Enter);
    let sent = format!("{:?}", person.sent());
    assert!(sent.contains("read @mai"), "{sent}");

    let mut person = Person::new();
    person.types("/mod");
    click(&mut person, "/mod");
    person.press(Code::Enter);
    assert!(person.screen().contains("/mod"), "{}", person.screen());

    let mut person = Person::new();
    person.types("/theme da");
    click(&mut person, "/theme da");
    assert!(person.screen().contains("dark"), "{}", person.screen());
}
