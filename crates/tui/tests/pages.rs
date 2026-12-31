//! Commands that only show something open a page over the conversation, and nothing of it stays.

mod support;

use blinkcode_protocol::{Command, Effort};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{App, Code, Input, Options};
use serde_json::json;
use support::*;

fn run(person: &mut Person, command: &str) -> String {
    person.types(command);
    person.press(Code::Enter)
}

/// Esc goes back to exactly where one was: the place in the conversation, and what is written.
#[test]
fn a_page_leaves_nothing_behind() {
    let mut person = Person::with_agents(0);
    for n in 0..60 {
        person.sees(None, message("assistant", &format!("line {n} of the answer")));
    }
    person.turn_ends();
    person.screen();
    person.press(Code::PageUp);
    let before = person.press(Code::PageUp);
    let help = run(&mut person, "/help");
    assert!(help.contains("Help") && help.contains("esc back") && !help.contains("of the answer"), "{help}");
    // It is higher than the window, and its end can be read.
    assert!(help.contains("more ↓"), "{help}");
    let end = person.press(Code::End);
    assert!(end.contains("/exit") && !end.contains("more ↓"), "{end}");
    let after = person.press(Code::Escape);
    assert_eq!(after, before);
    assert_eq!(person.sent(), []);
}

/// While the agent works Esc closes the page and stops nothing. What the agent says meanwhile is there then.
#[test]
fn esc_on_a_page_does_not_stop_the_work() {
    let mut person = Person::with_agents(0);
    let page = run(&mut person, "/usage");
    assert!(page.contains("This session"), "{page}");
    person.sees(None, json!({"type": "text_delta", "text": "Meanwhile I found it."}));
    assert!(!person.screen().contains("Meanwhile"));
    let back = person.press(Code::Escape);
    assert!(back.contains("Meanwhile I found it.") && back.contains("esc to stop"), "{back}");
    assert_eq!(person.sent(), []);
    person.press(Code::Escape);
    assert_eq!(person.sent(), [Command::Interrupt]);
}

/// A question of the agent goes before the page, and afterwards the page is there again.
#[test]
fn a_question_goes_before_a_page() {
    let mut person = Person::with_agents(0);
    run(&mut person, "/usage");
    person.asks(None, "p", "make");
    let screen = person.screen();
    assert!(screen.contains("Run this command?") && !screen.contains("This session"), "{screen}");
    person.waits(2_000);
    person.press(Code::Enter);
    assert_eq!(person.sent(), allowed("p"));
    assert!(person.screen().contains("This session"));
}

/// A paste closes the page, so that everybody sees where it goes.
#[test]
fn a_paste_goes_on_in_the_prompt() {
    let mut person = Person::with_agents(0);
    run(&mut person, "/help");
    person.app.input(Input::Paste("a line".into()));
    assert!(person.screen().marks("a line"));
}

#[test]
fn it_can_be_read_in_every_window() {
    for size in [(200, 60), (80, 24), (60, 24), (40, 12), (20, 6), (10, 3), (3, 2), (1, 1)] {
        let mut person = Person::with_agents(0);
        person.size = size;
        let mut seen = run(&mut person, "/help");
        for _ in 0..400 {
            seen.push_str(&person.press(Code::Down));
        }
        assert!(size.0 < 20 || size.1 < 3 || seen.contains("/exit"), "{size:?}");
        assert!(!person.press(Code::Escape).contains("esc back"));
    }
}

/// Changed files: Enter opens one and closes it again, after it could be read.
#[test]
fn a_file_on_the_page_of_changes_opens_and_closes() {
    let mut person = Person::with_agents(0);
    let line = |n: usize| format!("-old {n}\n+new {n}\n");
    let file = |name: &str| {
        let lines: String = (0..40).map(line).collect();
        format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -1,40 +1,40 @@\n{lines}")
    };
    person.app.show_changes(&blinkcode_tui::Since::Commit, Ok(file("a.txt") + &file("b.txt")));
    let page = person.screen();
    assert!(page.marks("Edit        a.txt") && page.contains("b.txt") && !page.contains("new 3"), "{page}");
    person.press(Code::Down);
    person.waits(1_000);
    person.screen();
    let open = person.press(Code::Enter);
    assert!(open.contains("new 3") && open.marks("Edit        b.txt"), "{open}");
    person.waits(1_000);
    person.screen();
    assert!(!person.press(Code::Enter).contains("new 3"));
    assert!(!person.press(Code::Escape).contains("a.txt"));
}

/// A name can have letters of two cells and signs of three bytes, and is cut between two of them at any width.
#[test]
fn the_page_of_models_takes_any_name_at_any_width() {
    use blinkcode_tui::{Choice, Model, Price};
    let model = Model {
        name: "模型 “Größe” · 三".into(),
        id: "a/big".into(),
        window: Some(1_000_000),
        price: Some(Price { read: 1.0, cached: 0.1, written: 4.0 }),
        about: "“sieht Bilder” · 看图片".into(),
        host: "模型.example".into(),
        efforts: vec![Effort::Off, Effort::Low, Effort::High],
        ..Model::default()
    };
    let mut person = Person::new();
    person
        .app
        .set_models(vec![Choice { value: "a/big".into(), model: Some(model), ..Choice::default() }], false);
    person.types("/model ");
    for cols in 1..130 {
        person.size = (cols, 40);
        person.screen();
    }
}

/// The prompt is covered, so no key goes there. `q` closes as in a pager, `j` and `k` go down and up, and `?`
/// closes what it has opened.
#[test]
fn a_key_on_a_page_never_lands_in_the_prompt() {
    let mut person = Person::with_agents(0);
    person.turn_ends();
    // Small enough that the keys need a second screen.
    person.size = (60, 20);
    let before = person.screen();
    let keys = person.press(Code::Char('?'));
    assert!(keys.contains("esc back") && keys.contains("more ↓"), "{keys}");
    let below = person.press(Code::Char('j'));
    assert_ne!(below, keys, "one row further");
    assert_eq!(person.press(Code::Char('k')), keys);
    for code in [Code::Char('x'), Code::Char('/'), Code::Char('u'), Code::Backspace, Code::Tab, Code::Enter] {
        assert_eq!(person.press(code), keys, "{code:?} means nothing here");
    }
    assert_eq!(person.ctrl('w'), keys);
    assert_eq!(person.press(Code::Char('?')), before);
    let usage = run(&mut person, "/usage");
    assert_eq!(person.press(Code::Char('?')), usage, "another page isn't closed by it");
    assert_eq!(person.press(Code::Char('q')), before);
    assert_eq!(person.sent(), []);
}

fn filling() -> serde_json::Value {
    let part = |kind: &str, name: &str, tokens: u64| json!({"kind": kind, "name": name, "tokens": tokens});
    let parts = [
        part("result", "Read ~/code/orders/src/checkout/discounts.rs", 24_100),
        part("result", "Bash cargo test --workspace --no-fail-fast -- --nocapture", 17_300),
        part("instructions", "~/code/orders/AGENTS.md", 12_000),
        part("answers", "", 8_200),
        part("server", "mcp|github", 6_400),
        part("result", "git log --oneline", 2_100),
        part("program", "", 1_900),
        part("prompts", "", 1_300),
        part("result", "mcp__github__issues", 900),
        part("tool", "Read", 700),
        part("tool", "Bash", 600),
        part("skills", "", 500),
        part("pictures", "", 100),
    ];
    let used: u64 = parts.iter().map(|part| part["tokens"].as_u64().unwrap_or_default()).sum();
    json!({"type": "context", "report": {
    "model": "m", "window": 200_000, "summary_at": 180_000, "used": used, "parts": parts,
    "advice": [
        "`/compact` makes about 47k tokens of room and keeps a summary.",
        "Your own set-up adds about 19k tokens to every request.",
        "Keep in ~/code/orders/AGENTS.md what is always needed. The rest can be a skill, which is read when it is used.",
        "Switch off the MCP server mcp|github while you don't need it: `/mcp`",
    ]}})
}

/// F-0225, F-0208: how full it is, what fills it by its name, and what to do about it. Every part is one key
/// away.
#[test]
fn the_context_is_a_page_of_its_own() {
    let mut person = Person::new();
    // As in the real program: the session knows the whole path, and names from the home begin with `~`.
    person.app = App::new(Options { folder: "~/code/orders".into(), still: true, ..Options::default() });
    person.sees(
        None,
        json!({"type": "session_started", "session_id": "s", "cwd": "/home/me/code/orders", "model": "deepseek/deepseek-v4",
        "permission_mode": "default", "version": "1"}),
    );
    // The bar is there before the agent has looked.
    let page = run(&mut person, "/context");
    assert!(page.contains("In use") && page.contains("esc back"), "{page}");
    assert_eq!(person.sent(), [Command::Context]);
    person.sees(None, filling());
    insta::assert_snapshot!(person.screen());
    person.press(Code::Char('d'));
    insta::assert_snapshot!("every_part", person.screen());
    assert!(person.press(Code::Char('d')).contains("What fills it"));
    person.size = (60, 24);
    insta::assert_snapshot!("context_in_a_small_window", person.screen());
    assert_eq!(person.sent(), []);
}

/// The agent looks only between two steps. Whoever has gone on until then isn't interrupted.
#[test]
fn a_page_that_was_closed_stays_closed() {
    let mut person = Person::with_agents(0);
    let page = run(&mut person, "/context");
    assert!(page.contains("after this step"), "{page}");
    person.press(Code::Escape);
    person.types("and then");
    person.sees(None, filling());
    let screen = person.screen();
    assert!(screen.marks("and then") && !screen.contains("What fills it"), "{screen}");
}

/// Nothing stands beyond the edge, and a name is there whole or not at all.
#[test]
fn the_context_fits_every_window() {
    for cols in 40..130 {
        let mut person = Person::with_agents(0);
        person.size = (cols, 40);
        run(&mut person, "/context");
        person.sees(None, filling());
        let shown = person.screen();
        let rows = [
            ("of 200k", "summarized at 180k"),
            ("MCP servers", "mcp|github"),
            ("Skills", "names of your skills"),
        ];
        for (name, words) in rows {
            let row = shown.lines().find(|row| row.contains(name)).unwrap_or_default().trim_end();
            assert!([words, "200k", "%"].iter().any(|end| row.ends_with(end)), "{cols}: {shown}");
        }
    }
    // Letters of two cells and signs of three bytes, in windows where hardly anything fits.
    let mut odd = filling();
    odd["report"]["parts"][0]["name"] = "Read ~/code/orders/模型 “Größe”/三.rs".into();
    odd["report"]["advice"][0] = "Keep in 模型 “Größe” what `is` always needed.".into();
    for cols in 1..130 {
        let mut person = Person::with_agents(0);
        person.size = (cols, 40);
        run(&mut person, "/context");
        person.sees(None, odd.clone());
        person.screen();
        person.press(Code::Char('d'));
    }
}
