//! Commands that only show something open a page over the conversation, and nothing of it stays.

#![allow(clippy::unwrap_used, reason = "a test that can't read its own servers should fail")]

mod support;

use blinkcode_protocol::{Command, Effort};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect, Input, Mouse, MouseKind};
use serde_json::json;
use support::*;

fn run(person: &mut Person, command: &str) -> String {
    person.types(command);
    person.press(Code::Enter)
}

/// 3N4: setup messages use inline code, and session titles are literal. 4P16: the messages stand on `/doctor`, and
/// `/status` only says how many there are.
#[test]
fn status_and_doctor_share_nothing_twice() {
    let more = || {
        vec![
            ("Session".into(), "try `echo`".into()),
            ("Problem".into(), "Run `ollama serve`.".into()),
            ("Note".into(), "Set `baseUrl` under `providers`.".into()),
        ]
    };
    let mut person = Person::new();
    run(&mut person, "/status");
    person.app.show_status(more());
    let page = person.screen();
    for words in ["try `echo`", "2 things to check · /doctor"] {
        assert!(page.contains(words), "{words}: {page}");
    }
    assert!(!page.contains("ollama"), "{page}");

    let mut person = Person::new();
    assert!(!run(&mut person, "/doctor").contains("works"), "nobody knows yet");
    person.app.show_status(more());
    let page = person.screen();
    for words in ["What doesn't work", "• Run ollama serve.", "• Set baseUrl under providers."] {
        assert!(page.contains(words), "{words}: {page}");
    }
    assert!(!page.contains("try `echo`"), "{page}");
    person.app.show_status(Vec::new());
    assert!(person.screen().contains("Everything in your setup works"), "{}", person.screen());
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
    assert!(back.contains("Meanwhile I found it.") && back.contains("esc stop"), "{back}");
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
        // To the end, however long the list is, where it can be read. Empty rows look alike in a small window.
        let most = if size.0 < 20 { 400 } else { 4_000 };
        let mut alike = 0;
        for _ in 0..most {
            let before = person.screen();
            let now = person.press(Code::Down);
            alike = if now == before { alike + 1 } else { 0 };
            if alike == 10 {
                break;
            }
            seen.push_str(&now);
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
    person.app.show_changes(&blinkcode_tui::Since::Commit, Ok(Some(file("a.txt") + &file("b.txt"))));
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

/// 2A9, 2F23: a key for each of the other moments. What isn't there is said on the page, where the keys lead on.
#[test]
fn from_one_kind_of_changes_a_key_leads_to_the_others() {
    let mut person = Person::with_agents(0);
    person.app.set_branch(Some("main".into()));
    let since = blinkcode_tui::Since::Commit;
    let picture = "diff --git a/a.png b/a.png\nindex 1..2 100644\nBinary files a/a.png and b/a.png differ\n";
    let text = "diff --git a/b.txt b/b.txt\n--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n-old\n+new\n";
    person.app.show_changes(&since, Ok(Some(format!("{picture}{text}"))));
    // 2A17: there is nothing in it to be shown, so nothing is offered.
    let page = person.screen();
    assert!(page.contains("s this session    b branch    t last turn    esc back"), "{page}");
    assert!(!page.contains("enter ") && !page.contains("c last commit"), "{page}");
    assert!(
        person.press(Code::Down).contains("enter fold    s this session    b branch"),
        "{}",
        person.screen()
    );

    let asked = |person: &mut Person| {
        let effects = person.app.take_effects();
        effects.into_iter().rev().find_map(|effect| match effect {
            Effect::Changes(since) => Some(since),
            _ => None,
        })
    };
    assert!(person.press(Code::Char('b')).contains("b.txt"), "it stays until the other is there");
    let branch = asked(&mut person).unwrap();
    assert_eq!(branch, blinkcode_tui::Since::Branch);
    person.app.show_changes(&branch, Err("No main branch to compare against".into()));
    let page = person.screen();
    assert!(page.contains("Changed on this branch") && page.contains("No main branch to compare"), "{page}");
    assert!(page.contains("c last commit    t last turn    esc back"), "{page}");
    let page = person.press(Code::Char('t'));
    assert!(page.contains("Nothing changed in the last turn") && page.contains("b branch"), "{page}");

    // Git can take a while. What was asked for last is what is shown.
    person.press(Code::Char('b'));
    person.press(Code::Char('c'));
    person.app.show_changes(&branch, Ok(Some(text.into())));
    assert!(person.screen().contains("Nothing changed in the last turn"), "{}", person.screen());
    person.app.show_changes(&since, Ok(Some(picture.into())));
    assert!(person.screen().contains("a.png"), "{}", person.screen());

    // Whoever has left meanwhile isn't brought back.
    person.press(Code::Char('b'));
    person.press(Code::Escape);
    person.app.show_changes(&branch, Ok(Some(text.into())));
    assert!(!person.screen().contains("b.txt"), "{}", person.screen());
    person.types("/diff commit");
    person.press(Code::Enter);
    assert_eq!(asked(&mut person), Some(since.clone()));
    person.app.show_changes(&since, Ok(Some(text.into())));
    assert!(person.screen().contains("b.txt"), "{}", person.screen());
}

/// A file with more changes than the window has rows can be read to its end, and so can the files behind it. The
/// mark follows, so Enter closes the one that is seen.
#[test]
fn a_long_file_on_the_page_of_changes_is_read_to_its_end() {
    let file = |name: &str, lines: usize| {
        let added: String = (1..=lines).map(|n| format!("+{name} line {n}\n")).collect();
        format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -0,0 +1,{lines} @@\n{added}")
    };
    let mut person = Person::with_agents(0);
    person.size = (90, 26);
    let files: String = (1..=40).map(|n| file(&format!("f{n}.txt"), 2)).collect();
    person.app.show_changes(&blinkcode_tui::Since::Commit, Ok(Some(file("long.txt", 80) + &files)));
    person.screen();
    person.waits(1_000);
    person.screen();
    let mut seen = person.press(Code::Enter);
    (0..7).for_each(|_| seen.push_str(&person.press(Code::PageDown)));
    for n in 1..=80 {
        assert!(seen.contains(&format!("long.txt line {n}\n")), "{n}: {seen}");
    }
    // Whoever closes it from its middle still has it before them, and not another one.
    (0..4).for_each(|_| drop(person.press(Code::PageUp)));
    person.waits(1_000);
    assert!(!person.screen().contains("Edit "), "{}", person.screen());
    let closed = person.press(Code::Enter);
    assert!(closed.marks("Edit        long.txt") && !closed.contains("line 3"), "{closed}");
    person.waits(1_000);
    person.screen();
    let open = person.press(Code::Enter);
    assert!(open.marks("Edit        long.txt") && open.contains("long.txt line 3"), "{open}");

    let end = person.press(Code::End);
    assert!(end.contains("f40.txt") && !end.contains("long.txt"), "{end}");
    person.press(Code::PageUp);
    let above = person.press(Code::Up);
    assert!(
        !above.contains("f40.txt") && !above.contains("long.txt"),
        "an arrow goes on from there: {above}"
    );
    let wheel = Mouse { kind: MouseKind::WheelUp, col: 5, row: 9 };
    (0..40).for_each(|_| person.app.input(Input::Mouse(wheel)));
    assert!(person.screen().marks("Edit        long.txt"), "{}", person.screen());
}

/// What other tools have, with the whole of every command, before anything of it runs here.
fn other(name: &str, target: &str, is_ticked: bool, problem: Option<&str>) -> serde_json::Value {
    json!({"name": name, "from": ["Claude Code", "Codex"], "target": target, "is_ticked": is_ticked,
        "problem": problem})
}

fn more(found: &[serde_json::Value]) -> blinkcode_tui::MoreServers {
    serde_json::from_value(json!({ "found": found })).unwrap()
}

fn here(names: &[&str]) -> Vec<blinkcode_tui::Server> {
    let one = |name: &&str| json!({"name": name, "scope": "yours", "target": "run it", "state": "ready"});
    serde_json::from_value(names.iter().map(one).collect()).unwrap()
}

fn added(person: &mut Person) -> Vec<String> {
    let orders = person.app.take_effects().into_iter().filter_map(|effect| match effect {
        blinkcode_tui::Effect::AddServers(which) => Some(which),
        _ => None,
    });
    orders.flatten().map(|server| server.name).collect()
}

/// `/mcp` opens at once, also without a server. Those of other tools come a moment later: one key ticks them
/// all, Enter adds the ticked ones, and one with a problem is never among them.
#[test]
fn the_servers_of_other_tools_are_added_with_two_keys() {
    let mut person = Person::new();
    let page = run(&mut person, "/mcp");
    assert!(page.contains("Servers") && page.contains("esc back"), "{page}");
    let command = "npx -y @example/files --root /srv/a/long/folder --and /another/one --read-only";
    person.app.set_more_servers(more(&[
        other("web", "https://a.example/mcp", true, None),
        other("files", command, false, None),
        other("broken", "", false, Some("It names no program")),
    ]));
    let page = person.screen();
    assert!(page.contains("Found in Claude Code and Codex"), "{page}");
    assert!(page.contains("a select all") && !page.contains("enter add"), "it was not read yet: {page}");
    person.waits(1_000);
    assert!(person.screen().contains("enter add"), "{}", person.screen());
    let page = person.press(Code::Char('a'));
    let whole: String = page.split_whitespace().collect();
    assert!(
        page.contains("enter add")
            && page.contains("2 selected")
            && page.contains("a clear all")
            && whole.contains(&command.replace(' ', "")),
        "to be read: {page}"
    );
    person.waits(1_000);
    person.press(Code::Enter);
    assert_eq!(added(&mut person), ["web", "files"]);
    // A second Enter adds nothing twice.
    person.waits(1_000);
    person.press(Code::Enter);
    assert_eq!(added(&mut person), [""; 0]);
    person.app.servers_said(Ok("Added web, files. Keys are in the system keychain.".into()));
    person.app.set_servers(here(&["files", "web"]));
    person.app.set_more_servers(more(&[other("broken", "", false, Some("It names no program"))]));
    let page = person.screen();
    assert!(page.contains("Keys are in the system keychain.") && page.contains("starts when used"));
    assert!(page.marks("files"), "the first one: {page}");
    assert_eq!(person.press(Code::Escape).lines().filter(|row| row.contains("keychain")).count(), 0);
    assert_eq!(person.sent(), []);
}

/// With servers here the mark stands on the first of them, where Enter opens it. After `a` it adds.
#[test]
fn a_and_enter_add_them_from_anywhere() {
    let mut person = Person::new();
    person.app.set_servers(here(&["one", "two"]));
    run(&mut person, "/mcp");
    person.app.set_more_servers(more(&[
        other("broken", "", false, Some("It names no program")),
        other("files", "npx files", false, None),
    ]));
    assert!(person.screen().contains("1 more to add"), "{}", person.screen());
    person.waits(1_000);
    assert!(person.press(Code::Char('a')).contains("enter add"), "{}", person.screen());
    person.waits(1_000);
    let page = person.press(Code::Enter);
    assert!(page.contains("Adding 1…"), "{page}");
    assert_eq!(added(&mut person), ["files"]);
}

/// Servers come and go while somebody looks: the mark stays on the same one. When that one is gone, an Enter
/// that was meant for it does nothing.
#[test]
fn the_mark_stays_on_the_same_server() {
    let mut person = Person::new();
    person.app.set_servers(here(&["one", "two"]));
    run(&mut person, "/mcp");
    person.app.set_more_servers(more(&[other("web", "https://a.example/mcp", false, None)]));
    person.press(Code::Down);
    assert!(person.press(Code::Down).marks("○ web"), "{}", person.screen());
    person.app.set_servers(here(&["one", "two", "three"]));
    assert!(person.screen().marks("○ web"), "{}", person.screen());
    person.press(Code::Up);
    assert!(person.screen().marks("three"), "{}", person.screen());
    person.waits(1_000);
    person.app.set_servers(here(&["one", "two"]));
    person.press(Code::Enter);
    assert!(!person.screen().contains("Restart server"), "{}", person.screen());
}

/// A server opens over the page, and Esc goes back to it.
#[test]
fn a_server_opens_over_the_page() {
    let mut person = Person::new();
    person.app.set_servers(here(&["one", "two"]));
    run(&mut person, "/mcp");
    person.press(Code::Down);
    person.waits(1_000);
    person.press(Code::Enter);
    assert!(person.screen().contains("Restart server"), "{}", person.screen());
    person.waits(1_000);
    let page = person.press(Code::Escape);
    assert!(page.marks("two") && page.contains("esc back"), "{page}");
    let after = person.press(Code::Escape);
    assert!(!after.contains("starts when used"), "{after}");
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

/// Where no browser opens, the address is what somebody needs. It stands on the page, on both sides of it.
#[test]
fn the_address_for_money_can_be_read() {
    use blinkcode_tui::usage::{Account, News};
    let page = "https://cloud.example/ai/balance?workspace=wrk_1";
    let mut person = Person::new();
    person.types("/usage");
    person.press(Code::Enter);
    let account = Account { credits_left: Some(74.0), page: Some(page.into()), ..Account::default() };
    person.app.learn_usage(News::Account(Some(account)));
    assert!(!person.screen().contains(page), "it was not asked for: {}", person.screen());
    assert!(person.press(Code::Char('a')).contains(page), "{}", person.screen());
    assert!(person.press(Code::Char('d')).contains(page), "{}", person.screen());
    let opened = person.app.take_effects().into_iter().any(|effect| effect == Effect::Open(page.into()));
    assert!(opened, "a browser is asked for all the same");
}

/// 2K15: a page says in every window that there is more below, as long as there is, also where its keys fill their row.
#[test]
fn a_page_says_that_there_is_more_below() {
    for command in ["/usage", "/status", "/help"] {
        for width in [44, 60, 80, 120] {
            let mut person = Person::with_agents(0);
            person.turn_ends();
            person.size = (width, 24);
            person.types(command);
            let mut before = person.press(Code::Enter);
            loop {
                let now = person.press(Code::Down);
                if now == before {
                    break;
                }
                // Something came into view at the foot, so there was more before.
                assert!(before.contains("more ↓"), "{command} at {width}\n{before}");
                before = now;
            }
            assert!(!before.contains("more ↓"), "{command} at {width}: it is the end\n{before}");
        }
    }
}

/// 4P12: in a narrow window the keys say what Enter does and how one leaves, and something else goes.
#[test]
fn narrow_windows_keep_what_enter_does() {
    let mut person = Person::new();
    run(&mut person, "/mcp");
    person.app.set_more_servers(more(&[other("web", "https://a.example/mcp", true, None)]));
    for width in [100, 80, 60, 50, 44] {
        person.size = (width, 20);
        person.screen();
        person.waits(1_000);
        let screen = person.screen();
        assert!(screen.contains("enter add") && screen.contains("esc back"), "{width}: {screen}");
    }
}
